//! A value held to a JSON Schema, the whole of it.
//!
//! A type read from a schema (`type Order from "order.json"`) is written out
//! as fields and conditions, which is what a program, a person and a model
//! read. A schema may say more than those do. Here it is asked itself, of the
//! value as JSON, by the rules of its drafts 4 to 2020-12 and of OpenAPI.

pub mod slips;

use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// How many schemas are asked of one value at most, and how deep.
const STEPS: usize = 2_000_000;
const DEEP: usize = 200;

/// What only holds an example of a value, or the value itself, and no schema.
pub const DATA: [&str; 5] = ["const", "enum", "default", "example", "examples"];

/// The keywords of a schema under which each key is a name somebody gave.
pub const NAMES: [&str; 8] = [
    "properties",
    "patternProperties",
    "dependentSchemas",
    "dependencies",
    "$defs",
    "definitions",
    "schemas",
    "responses",
];

/// Said of a schema with an `$id` of its own that stands within another:
/// where it is.
pub const HOME: &str = "$leash:home";

/// One schema in the documents that were read for it.
#[derive(Debug, Clone)]
pub struct Schema {
    /// The documents as one, in which every `$ref` is a path.
    doc: Arc<Value>,
    /// Where it is in there, `#/files/order/$defs/Line`.
    at: String,
    forms: Arc<HashMap<String, fancy_regex::Regex>>,
    /// What it says that is not asked of a value.
    pub unread: Vec<String>,
    /// Whether some part of it asks what the others have seen.
    traced: bool,
}

/// What does not hold, and where in the value.
type Wrong = (String, String);

/// What the parts of a schema have said something of, for one that speaks of
/// the rest (`unevaluatedProperties`, `unevaluatedItems`).
#[derive(Default)]
struct Seen {
    all_fields: bool,
    fields: HashSet<String>,
    all_items: bool,
    first: usize,
    items: HashSet<usize>,
}

impl Seen {
    fn and(&mut self, more: Seen) {
        self.all_fields |= more.all_fields;
        self.fields.extend(more.fields);
        self.all_items |= more.all_items;
        self.first = self.first.max(more.first);
        self.items.extend(more.items);
    }
}

/// A pattern of ECMAScript, as it is written here: its `\d` and `\w` are of
/// ASCII, and a bracket within brackets is a character.
pub fn pattern(p: &str) -> String {
    let mut out = String::with_capacity(p.len() + 8);
    let mut within = false;
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('d') => out.push_str(if within { "0-9" } else { "[0-9]" }),
                Some('D') => out.push_str("[^0-9]"),
                Some('w') => out.push_str(if within { "0-9A-Za-z_" } else { "[0-9A-Za-z_]" }),
                Some('W') => out.push_str("[^0-9A-Za-z_]"),
                Some('s') => out.push_str(if within {
                    r"\s\x{feff}"
                } else {
                    r"[\s\x{feff}]"
                }),
                Some('S') => out.push_str(r"[^\s\x{feff}]"),
                Some('c') if chars.peek().is_some_and(char::is_ascii_alphabetic) => {
                    let letter = chars.next().unwrap_or('A').to_ascii_uppercase();
                    out.push_str(&format!("\\x{:02x}", letter as u32 - 64));
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '[' if within => out.push_str("\\["),
            '&' | '~' if within => {
                out.push('\\');
                out.push(c);
            }
            '[' => {
                within = true;
                out.push('[');
                if chars.peek() == Some(&'^') {
                    out.push('^');
                    chars.next();
                }
            }
            ']' if within => {
                within = false;
                out.push(']');
            }
            '$' if !within => out.push_str(r"\z"),
            c => out.push(c),
        }
    }
    out
}

fn compiled(p: &str) -> Option<fancy_regex::Regex> {
    fancy_regex::Regex::new(&pattern(p)).ok()
}

impl Schema {
    pub fn new(doc: Arc<Value>, at: &str) -> Schema {
        let mut out = Schema {
            doc,
            at: at.to_string(),
            forms: Default::default(),
            unread: vec![],
            traced: false,
        };
        let mut forms = HashMap::new();
        let mut met = HashSet::new();
        let mut unread = vec![];
        let mut traced = false;
        let doc = Arc::clone(&out.doc);
        let mut left: Vec<(&Value, bool)> =
            place(&doc, at).map(|v| (v, false)).into_iter().collect();
        let mut formats: Vec<String> = vec![];
        while let Some((v, named)) = left.pop() {
            let Some(all) = v.as_object() else {
                let parts = v.as_array().into_iter().flatten();
                left.extend(parts.map(|v| (v, false)));
                continue;
            };
            if named {
                left.extend(all.values().map(|v| (v, false)));
                continue;
            }
            let mut to = vec![];
            to.extend(all.get("$ref").and_then(Value::as_str));
            if let Some(d) = all.get("$dynamicRef").filter(|d| d.is_object()) {
                to.extend(d["else"].as_str());
                let others = out.doc["dynamic"][d["name"].as_str().unwrap_or("")].as_object();
                for place in others.into_iter().flatten().filter_map(|(_, v)| v.as_str()) {
                    if met.insert(place.to_string()) {
                        left.extend(crate::schema::place(&doc, place).map(|v| (v, false)));
                    }
                }
            }
            for r in to {
                if met.insert(r.to_string()) {
                    left.extend(place(&doc, r).map(|v| (v, false)));
                }
            }
            traced |=
                all.contains_key("unevaluatedProperties") || all.contains_key("unevaluatedItems");
            let own = all.get("pattern").and_then(Value::as_str);
            let of_names = all.get("patternProperties").and_then(Value::as_object);
            for p in own.into_iter().chain(
                of_names
                    .into_iter()
                    .flat_map(|m| m.keys().map(String::as_str)),
            ) {
                if !forms.contains_key(p) {
                    match compiled(p) {
                        Some(r) => drop(forms.insert(p.to_string(), r)),
                        None => {
                            unread.push(format!("the pattern {p} is not one that can be read here"))
                        }
                    }
                }
            }
            if let Some(of) = all.get("format").and_then(Value::as_str) {
                // What says only how to show a value, or keep it.
                let shown = [
                    "binary", "byte", "password", "int32", "int64", "float", "double", "text",
                    "textarea", "decimal", "",
                ];
                let known = shown.contains(&of) || is_of(of, "").is_some();
                if !known && !formats.iter().any(|f| f == of) {
                    formats.push(of.to_string());
                }
            }
            for (k, v) in all {
                if !DATA.contains(&k.as_str()) {
                    left.push((v, NAMES.contains(&k.as_str())));
                }
            }
        }
        unread.sort();
        unread.dedup();
        if !formats.is_empty() {
            formats.sort();
            let them: Vec<String> = formats.iter().map(|f| format!("`{f}`")).collect();
            unread.push(format!(
                "the `format` {}: any text is taken there",
                them.join(", ")
            ));
        }
        out.forms = Arc::new(forms);
        out.unread = unread;
        out.traced = traced;
        out
    }

    /// The first thing it says that does not hold for a value, and where.
    pub fn wrong(&self, v: &Value) -> Option<String> {
        let Some(top) = place(&self.doc, &self.at) else {
            return Some("its schema is not there".into());
        };
        let look = Look {
            of: self,
            steps: Cell::new(0),
            scope: RefCell::new(vec![self.at.clone()]),
        };
        let (at, why) = look.held(top, v, "", 0).err()?;
        Some(match at.is_empty() {
            true => format!("it {why}"),
            false => format!("`{at}` {why}"),
        })
    }
}

/// What stands at a path of a document, `#/files/order/$defs/Line`.
fn place<'d>(doc: &'d Value, at: &str) -> Option<&'d Value> {
    crate::openapi::held::meant(doc, &serde_json::json!({ "$ref": at }))
}

/// The value again, as short as it is told.
fn short(v: &Value) -> String {
    crate::expr::short(v, 60)
}

fn under(at: &str, field: &str) -> String {
    let plain = field.chars().all(|c| c.is_alphanumeric() || c == '_') && !field.is_empty();
    match (at.is_empty(), plain) {
        (true, true) => field.to_string(),
        (false, true) => format!("{at}.{field}"),
        (true, false) => format!("{field:?}"),
        (false, false) => format!("{at}.{field:?}"),
    }
}

fn s(n: u64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn float(v: &Value) -> Option<f64> {
    v.as_f64()
}

/// Two numbers, exactly where they are whole.
fn order(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    let whole = |v: &Value| v.as_i64().map(i128::from).or(v.as_u64().map(i128::from));
    match (whole(a), whole(b)) {
        (Some(x), Some(y)) => Some(x.cmp(&y)),
        _ => float(a)?.partial_cmp(&float(b)?),
    }
}

/// Whether two values are one: `1` is `1.0`, and fields have no order.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => order(a, b) == Some(std::cmp::Ordering::Equal),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, a)| y.get(k).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// One text for the values that are the same.
fn told(v: &Value, out: &mut String) {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => out.push_str(&format!("{}", f as i64)),
            _ => out.push_str(&n.to_string()),
        },
        Value::Array(all) => {
            out.push('[');
            for v in all {
                told(v, out);
                out.push(',');
            }
            out.push(']');
        }
        Value::Object(all) => {
            let mut keys: Vec<&String> = all.keys().collect();
            keys.sort();
            out.push('{');
            for k in keys {
                out.push_str(&format!("{k:?}:"));
                told(&all[k], out);
                out.push(',');
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// What kind of value it is, in the words of a schema.
fn is_kind(v: &Value, kind: &str) -> bool {
    match kind {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        // (A kind there is not holds a value to nothing.)
        _ => true,
    }
}

fn a_kind(kind: &str) -> &str {
    match kind {
        "null" => "null",
        "boolean" => "true or false",
        "object" => "an object",
        "array" => "a list",
        "string" => "a text",
        "number" => "a number",
        "integer" => "a whole number",
        other => other,
    }
}

fn multiple(n: &Value, of: &Value) -> bool {
    use crate::number::Num;
    let (Some(x), Some(y)) = (float(n), float(of)) else {
        return true;
    };
    if y <= 0.0 {
        return true;
    }
    if let (Ok(a), Ok(b)) = (Num::read(n), Num::read(of)) {
        if let Ok(left) = a.left_by(&b) {
            return left.parts().0 == 0;
        }
    }
    let times = x / y;
    x % y == 0.0 || (times.abs() < 1e15 && (times - times.round()).abs() < 1e-9)
}

/// Whether a text has a `format`; `None` for one that is not known.
pub fn is_of(format: &str, t: &str) -> Option<bool> {
    use std::net::{Ipv4Addr, Ipv6Addr};
    let label = |l: &str, ascii: bool| {
        (1..=63).contains(&l.chars().count())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && (l.chars()).all(|c| {
                c == '-'
                    || if ascii {
                        c.is_ascii_alphanumeric()
                    } else {
                        c.is_alphanumeric() || !c.is_ascii()
                    }
            })
    };
    let pointer = |t: &str| {
        (t.is_empty() || t.starts_with('/')) && !t.replace("~0", "").replace("~1", "").contains('~')
    };
    Some(match format {
        "date" => t.is_ascii() && t.len() == 10 && crate::math::day_number(t).is_some(),
        "date-time" => t.is_ascii() && moment(t),
        "time" => time(t),
        "duration" => duration(t),
        "email" | "idn-email" => {
            t.split_once('@').is_some_and(|(who, at)| {
                let quoted = who.len() > 2 && who.starts_with('"') && who.ends_with('"');
                let plain = !who.is_empty()
                    && !who.starts_with('.')
                    && !who.ends_with('.')
                    && !who.contains("..")
                    && !who.contains(|c: char| c.is_whitespace() || c.is_control());
                (quoted || plain) && !at.contains('@') && a_host(at)
            }) || t.rsplit_once('@').is_some_and(|(who, at)| {
                who.len() > 2 && who.starts_with('"') && who.ends_with('"') && a_host(at)
            })
        }
        "hostname" => t.len() <= 253 && t.split('.').all(|l| label(l, true)),
        "idn-hostname" => {
            t.chars().count() <= 253 && t.split(['.', '。', '．', '｡']).all(|l| label(l, false))
        }
        "ipv4" => t.parse::<Ipv4Addr>().is_ok(),
        "ipv6" => t.parse::<Ipv6Addr>().is_ok(),
        "uri" | "url" => address(t, true, true),
        "iri" => address(t, true, false),
        "uri-reference" => address(t, false, true),
        "iri-reference" => address(t, false, false),
        "uuid" => {
            let parts: Vec<&str> = t.split('-').collect();
            let long: Vec<usize> = parts.iter().map(|p| p.len()).collect();
            long == [8, 4, 4, 4, 12] && t.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
        }
        "json-pointer" => pointer(t),
        "relative-json-pointer" => {
            let digits = t.chars().take_while(char::is_ascii_digit).count();
            let rest = &t[digits..];
            digits > 0 && (digits == 1 || !t.starts_with('0')) && (rest == "#" || pointer(rest))
        }
        "regex" => compiled(t).is_some(),
        "uri-template" => template(t),
        _ => return None,
    })
}

fn a_host(at: &str) -> bool {
    match at.strip_prefix('[').and_then(|a| a.strip_suffix(']')) {
        Some(ip) => match ip.strip_prefix("IPv6:") {
            Some(six) => is_of("ipv6", six) == Some(true),
            None => is_of("ipv4", ip) == Some(true),
        },
        None => is_of("idn-hostname", at) == Some(true),
    }
}

fn two(t: &str, most: u32) -> Option<u32> {
    let fits = t.len() == 2 && t.bytes().all(|b| b.is_ascii_digit());
    t.parse().ok().filter(|n| fits && *n <= most)
}

fn time(t: &str) -> bool {
    let of = || -> Option<bool> {
        let (h, m, sec) = (
            two(t.get(0..2)?, 23)?,
            two(t.get(3..5)?, 59)?,
            two(t.get(6..8)?, 60)?,
        );
        if t.get(2..3)? != ":" || t.get(5..6)? != ":" {
            return None;
        }
        let mut rest = t.get(8..)?;
        if let Some(part) = rest.strip_prefix('.') {
            let digits = part.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return None;
            }
            rest = &part[digits..];
        }
        let off = match rest.as_bytes().first()? {
            b'Z' | b'z' if rest.len() == 1 => 0,
            sign @ (b'+' | b'-') if rest.len() == 6 && rest.get(3..4)? == ":" => {
                let n = (two(rest.get(1..3)?, 23)? * 60 + two(rest.get(4..6)?, 59)?) as i64;
                if *sign == b'+' {
                    n
                } else {
                    -n
                }
            }
            _ => return None,
        };
        // A second too many there is only at the end of a day.
        let at = (i64::from(h * 60 + m) - off).rem_euclid(1440);
        Some(sec < 60 || at == 1439)
    };
    t.is_ascii() && of() == Some(true)
}

fn moment(t: &str) -> bool {
    let parts = || Some((t.get(..10)?, t.get(10..11)?, t.get(11..)?));
    parts().is_some_and(|(day, mark, at)| {
        matches!(mark, "T" | "t" | " ") && is_of("date", day) == Some(true) && time(at)
    })
}

/// `P1Y2M`, `PT1H30M`, `P4W`: the parts in their order, each once.
fn duration(t: &str) -> bool {
    let Some(rest) = t.strip_prefix('P').filter(|r| r.is_ascii()) else {
        return false;
    };
    let read = |t: &str, units: &str, last: Option<char>| -> bool {
        let (mut left, mut units) = (t, units);
        while !left.is_empty() {
            let digits = left.bytes().take_while(u8::is_ascii_digit).count();
            let mut end = digits;
            if last.is_some() && left[digits..].starts_with('.') {
                end += 1 + left[digits + 1..]
                    .bytes()
                    .take_while(u8::is_ascii_digit)
                    .count();
                if end == digits + 1 || left[end..].chars().next() != last {
                    return false;
                }
            }
            let unit = left[end..].chars().next();
            let Some(i) = unit.and_then(|u| units.find(u)).filter(|_| digits > 0) else {
                return false;
            };
            units = &units[i + 1..];
            left = &left[end + 1..];
        }
        true
    };
    if let Some(weeks) = rest.strip_suffix('W') {
        return !weeks.is_empty() && weeks.bytes().all(|b| b.is_ascii_digit());
    }
    match rest.split_once('T') {
        Some((day, at)) => !at.is_empty() && read(day, "YMD", None) && read(at, "HMS", Some('S')),
        None => !rest.is_empty() && read(rest, "YMD", None),
    }
}

/// An address by its characters: `whole` is one with its scheme, and `ascii`
/// one that has every other letter as `%C3%A9`.
fn address(t: &str, whole: bool, ascii: bool) -> bool {
    let scheme = t.split_once(':').map(|(s, _)| s).filter(|s| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && (s.chars()).all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if whole && (scheme.is_none() || t.split_once(':').is_some_and(|(_, r)| r.is_empty())) {
        return false;
    }
    let rest = scheme.map_or(t, |s| &t[s.len() + 1..]);
    if scheme.is_none()
        && rest
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|f| f.contains(':'))
    {
        return false;
    }
    let mut parts = rest.splitn(2, '#');
    let (rest, after) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if after.contains('#') {
        return false;
    }
    let (host, path) = match rest.strip_prefix("//") {
        Some(r) => r.split_at(r.find(['/', '?']).unwrap_or(r.len())),
        None => ("", rest),
    };
    let bare = host.rsplit_once('@').map_or(
        host,
        |(who, at)| {
            if who.contains(['[', ']']) {
                "["
            } else {
                at
            }
        },
    );
    if bare.contains(['[', ']']) {
        let Some((ip, port)) = bare.strip_prefix('[').and_then(|b| b.split_once(']')) else {
            return false;
        };
        let six = ip.parse::<std::net::Ipv6Addr>().is_ok() || ip.starts_with(['v', 'V']);
        if !six || !(port.is_empty() || port.starts_with(':')) {
            return false;
        }
    } else if let Some((_, port)) = bare.rsplit_once(':') {
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    let said = |t: &str| {
        let b = t.as_bytes();
        (t.char_indices()).all(|(i, c)| match c {
            '%' => (b.get(i + 1).zip(b.get(i + 2)))
                .is_some_and(|(a, b)| a.is_ascii_hexdigit() && b.is_ascii_hexdigit()),
            c if c.is_ascii_alphanumeric() => true,
            c if c.is_ascii() => "-._~!$&'()*+,;=:@/?".contains(c),
            c => !ascii && !c.is_whitespace() && !c.is_control(),
        })
    };
    said(&host.replace(['[', ']'], "")) && said(path) && said(after)
}

fn template(t: &str) -> bool {
    let mut left = t;
    loop {
        let Some(open) = left.find(['{', '}']) else {
            return !left.contains(|c: char| c.is_whitespace() || "\"<>\\^`|".contains(c));
        };
        if left[open..].starts_with('}') {
            return false;
        }
        let Some(end) = left[open..].find('}') else {
            return false;
        };
        let inner = &left[open + 1..open + end];
        let names = inner.trim_start_matches(['+', '#', '.', '/', ';', '?', '&']);
        let fine = !names.is_empty()
            && names.split(',').all(|n| {
                let n = n.trim_end_matches('*');
                let n = n.split_once(':').map_or(n, |(n, _)| n);
                !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || "_.%".contains(c))
            });
        if !fine {
            return false;
        }
        left = &left[open + end + 1..];
    }
}

struct Look<'s> {
    of: &'s Schema,
    steps: Cell<usize>,
    /// The places gone through by references, the first one first.
    scope: RefCell<Vec<String>>,
}

impl<'s> Look<'s> {
    fn doc(&self) -> &'s Value {
        &self.of.doc
    }

    fn matches(&self, p: &str, t: &str) -> bool {
        // (One that cannot be read, or that has no end, holds to nothing.)
        let form = self.of.forms.get(p);
        form.is_none_or(|r| r.is_match(t).unwrap_or(true))
    }

    /// The document, or the part of one with a name of its own, that a place
    /// is in: what a dynamic reference is looked up by.
    fn home(&self, at: &str) -> String {
        let all = self.doc()["resources"].as_array().into_iter().flatten();
        let of = all.filter_map(Value::as_str).filter(|r| {
            at.strip_prefix(r)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        of.max_by_key(|r| r.len()).unwrap_or("").to_string()
    }

    fn follow(&self, at: &str, v: &Value, here: &str, deep: usize) -> Result<Seen, Wrong> {
        let Some(to) = place(self.doc(), at) else {
            return Err((
                here.into(),
                format!("is held to `{at}`, which is not there"),
            ));
        };
        self.scope.borrow_mut().push(at.to_string());
        let made = self.held(to, v, here, deep + 1);
        self.scope.borrow_mut().pop();
        made
    }

    /// Where `$dynamicRef` leads: the outermost of the documents gone through
    /// that has an anchor of the name, or where it leads by itself.
    fn dynamic(&self, d: &Value) -> String {
        let by_itself = d["else"].as_str().unwrap_or("").to_string();
        let Some(all) = self.doc()["dynamic"][d["name"].as_str().unwrap_or("")].as_object() else {
            return by_itself;
        };
        let scope = self.scope.borrow();
        let found = scope.iter().find_map(|at| all.get(&self.home(at)));
        found
            .and_then(Value::as_str)
            .map_or(by_itself, String::from)
    }

    /// What a value was found to have by a schema, or what does not hold.
    fn held(&self, of: &'s Value, v: &Value, at: &str, deep: usize) -> Result<Seen, Wrong> {
        let Some(home) = of.get(HOME).and_then(Value::as_str) else {
            return self.asked(of, v, at, deep);
        };
        self.scope.borrow_mut().push(home.to_string());
        let made = self.asked(of, v, at, deep);
        self.scope.borrow_mut().pop();
        made
    }

    fn asked(&self, of: &'s Value, v: &Value, at: &str, deep: usize) -> Result<Seen, Wrong> {
        let mut seen = Seen::default();
        self.steps.set(self.steps.get() + 1);
        if deep > DEEP || self.steps.get() > STEPS {
            return Err((
                at.into(),
                "cannot be held to its schema: that leads to itself, or on for too long".into(),
            ));
        }
        let no = |why: String| Err((at.to_string(), why));
        let all = match of {
            Value::Bool(false) => return no("may not be there, or not have a value".into()),
            Value::Object(all) => all,
            _ => return Ok(seen),
        };
        // (What stands beside it, where that holds too, was put in `allOf`.)
        if let Some(r) = all.get("$ref").and_then(Value::as_str) {
            if v.is_null() && of["nullable"] == Value::Bool(true) {
                return Ok(seen);
            }
            return self.follow(r, v, at, deep);
        }
        if v.is_null() && of["nullable"] == Value::Bool(true) {
            return Ok(seen);
        }
        if let Some(d) = all.get("$dynamicRef").filter(|d| d.is_object()) {
            seen.and(self.follow(&self.dynamic(d), v, at, deep)?);
        }
        let kinds: Vec<&str> = match &of["type"] {
            Value::String(k) => vec![k],
            Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        if !kinds.is_empty() && !kinds.iter().any(|k| is_kind(v, k)) {
            let them: Vec<&str> = kinds.iter().map(|k| a_kind(k)).collect();
            return no(format!(
                "must be {}, and is {}",
                them.join(" or "),
                short(v)
            ));
        }
        if let Some(only) = all.get("const") {
            if !same(only, v) {
                return no(format!("must be {}, and is {}", short(only), short(v)));
            }
        }
        if let Some(few) = of["enum"].as_array() {
            if !few.iter().any(|x| same(x, v)) {
                let mut them: Vec<String> = few.iter().take(8).map(short).collect();
                if few.len() > 8 {
                    them.push(format!("another of {}", few.len()));
                }
                return no(format!(
                    "must be {}, and is {}",
                    them.join(" or "),
                    short(v)
                ));
            }
        }
        match v {
            Value::Number(_) => {
                if let Some(why) = self.number(of, v) {
                    return no(why);
                }
            }
            Value::String(t) => {
                if let Some(why) = self.text(of, t) {
                    return no(why);
                }
            }
            Value::Array(items) => self.items(of, items, at, deep, &mut seen)?,
            Value::Object(fields) => self.fields(of, fields, at, deep, &mut seen)?,
            _ => {}
        }
        for part in of["allOf"].as_array().into_iter().flatten() {
            seen.and(self.held(part, v, at, deep + 1)?);
        }
        for k in ["anyOf", "oneOf"] {
            if let Some(forms) = of[k].as_array().filter(|f| !f.is_empty()) {
                seen.and(self.one_of(forms, k == "oneOf", v, at, deep)?);
            }
        }
        if let Some(not) = all.get("not") {
            if self.held(not, v, at, deep + 1).is_ok() {
                let what = crate::expr::short(not, 90);
                return no(format!(
                    "must not be what its schema says it is not: {what}"
                ));
            }
        }
        if let Some(cond) = all.get("if") {
            let then = match self.held(cond, v, at, deep + 1) {
                Ok(more) => {
                    seen.and(more);
                    all.get("then")
                }
                Err(_) => all.get("else"),
            };
            if let Some(then) = then {
                seen.and(self.held(then, v, at, deep + 1)?);
            }
        }
        // What is said of the rest, once the others have been asked.
        if let (Some(rest), Value::Object(fields)) = (all.get("unevaluatedProperties"), v) {
            for (k, x) in fields.iter().filter(|_| !seen.all_fields) {
                if !seen.fields.contains(k) {
                    self.rest(rest, x, k, at, deep)?;
                }
            }
            seen.all_fields = true;
        }
        if let (Some(rest), Value::Array(items)) = (all.get("unevaluatedItems"), v) {
            for (i, x) in items.iter().enumerate().filter(|_| !seen.all_items) {
                if i >= seen.first && !seen.items.contains(&i) {
                    let here = format!("{at}[{}]", i + 1);
                    if *rest == Value::Bool(false) {
                        return Err((here, "is an item more than there may be".into()));
                    }
                    self.held(rest, x, &here, deep + 1)?;
                }
            }
            seen.all_items = true;
        }
        Ok(seen)
    }

    /// A field that no other part of a schema speaks of.
    fn rest(&self, of: &'s Value, v: &Value, k: &str, at: &str, deep: usize) -> Result<(), Wrong> {
        if *of == Value::Bool(false) {
            let near = "is a field its schema does not have";
            return Err((under(at, k), near.into()));
        }
        self.held(of, v, &under(at, k), deep + 1).map(|_| ())
    }

    fn one_of(
        &self,
        forms: &'s [Value],
        only: bool,
        v: &Value,
        at: &str,
        deep: usize,
    ) -> Result<Seen, Wrong> {
        let mut seen = Seen::default();
        let mut fits = vec![];
        let mut whys = vec![];
        for (i, form) in forms.iter().enumerate() {
            match self.held(form, v, at, deep + 1) {
                Ok(more) => {
                    seen.and(more);
                    fits.push(i + 1);
                    if !only && !self.of.traced {
                        return Ok(seen);
                    }
                }
                Err(why) => whys.push(why),
            }
        }
        match fits[..] {
            [_] => Ok(seen),
            [_, _, ..] if !only => Ok(seen),
            [a, b, ..] => Err((
                at.into(),
                format!(
                    "must have one of its {} forms alone, and has form {a} and form {b}",
                    forms.len()
                ),
            )),
            [] => {
                if let [one] = &whys[..] {
                    return Err(one.clone());
                }
                let told: Vec<String> = (whys.iter().enumerate().take(4))
                    .map(|(i, (w, why))| {
                        let of = if w == at || w.is_empty() {
                            "it".into()
                        } else {
                            format!("`{w}`")
                        };
                        format!("form {}: {of} {why}", i + 1)
                    })
                    .collect();
                let more = if whys.len() > 4 { "; ..." } else { "" };
                Err((
                    at.into(),
                    format!(
                        "has none of its {} forms ({}{more})",
                        forms.len(),
                        told.join("; ")
                    ),
                ))
            }
        }
    }

    fn number(&self, of: &Value, v: &Value) -> Option<String> {
        use std::cmp::Ordering::*;
        for (k, only, out, word, than) in [
            ("minimum", "exclusiveMinimum", Less, "at least", "more than"),
            (
                "maximum",
                "exclusiveMaximum",
                Greater,
                "at most",
                "less than",
            ),
        ] {
            // (In older schemas `exclusiveMinimum: true` is said of `minimum`.)
            if of[k].is_number() {
                let strict = of[only] == Value::Bool(true);
                let is = order(v, &of[k]);
                if is == Some(out) || (strict && is == Some(Equal)) {
                    let word = if strict { than } else { word };
                    return Some(format!("must be {word} {}, and is {}", of[k], short(v)));
                }
            }
            if of[only].is_number()
                && matches!(order(v, &of[only]), Some(o) if o == out || o == Equal)
            {
                return Some(format!("must be {than} {}, and is {}", of[only], short(v)));
            }
        }
        let by = &of["multipleOf"];
        (by.is_number() && !multiple(v, by))
            .then(|| format!("must be a multiple of {by}, and is {}", short(v)))
    }

    fn text(&self, of: &Value, t: &str) -> Option<String> {
        let long = || t.chars().count() as u64;
        let got = || short(&Value::String(t.to_string()));
        if let Some(n) = count(&of["minLength"]).filter(|n| long() < *n) {
            return Some(format!(
                "must have at least {n} character{}, and is {}",
                s(n),
                got()
            ));
        }
        if let Some(n) = count(&of["maxLength"]).filter(|n| long() > *n) {
            return Some(format!(
                "must have at most {n} character{}, and is {}",
                s(n),
                got()
            ));
        }
        if let Some(p) = of["pattern"].as_str().filter(|p| !self.matches(p, t)) {
            return Some(format!("must have the form {p}, and is {}", got()));
        }
        let format = of["format"].as_str()?;
        (is_of(format, t) == Some(false))
            .then(|| format!("must have the format `{format}`, and is {}", got()))
    }

    fn items(
        &self,
        of: &'s Value,
        items: &[Value],
        at: &str,
        deep: usize,
        seen: &mut Seen,
    ) -> Result<(), Wrong> {
        let no = |why: String| Err((at.to_string(), why));
        let long = items.len() as u64;
        if let Some(n) = count(&of["minItems"]).filter(|n| long < *n) {
            return no(format!(
                "must have at least {n} item{}, and has {long}",
                s(n)
            ));
        }
        if let Some(n) = count(&of["maxItems"]).filter(|n| long > *n) {
            return no(format!(
                "must have at most {n} item{}, and has {long}",
                s(n)
            ));
        }
        if of["uniqueItems"] == Value::Bool(true) {
            let mut had: HashMap<String, usize> = HashMap::new();
            for (i, x) in items.iter().enumerate() {
                let mut one = String::new();
                told(x, &mut one);
                if let Some(before) = had.insert(one, i + 1) {
                    return no(format!(
                        "must have no item twice, and items {before} and {} are the same",
                        i + 1
                    ));
                }
            }
        }
        // `items: [a, b]` of older schemas is `prefixItems`, and what is said
        // of the others is `additionalItems`.
        let older = of["items"].as_array();
        let first = of["prefixItems"].as_array().or(older);
        let others = match older {
            Some(_) => of.get("additionalItems"),
            None => of.get("items"),
        };
        let first = first.map(|f| &f[..]).unwrap_or(&[]);
        for (i, (form, x)) in first.iter().zip(items).enumerate() {
            self.held(form, x, &format!("{at}[{}]", i + 1), deep + 1)?;
        }
        seen.first = seen.first.max(first.len());
        if let Some(others) = others {
            for (i, x) in items.iter().enumerate().skip(first.len()) {
                let here = format!("{at}[{}]", i + 1);
                if *others == Value::Bool(false) {
                    return Err((
                        here,
                        format!("is an item more than the {} there may be", first.len()),
                    ));
                }
                self.held(others, x, &here, deep + 1)?;
            }
            seen.all_items = true;
        }
        if let Some(one) = of.get("contains") {
            let mut n = 0;
            let mut why = None;
            for (i, x) in items.iter().enumerate() {
                match self.held(one, x, &format!("{at}[{}]", i + 1), deep + 1) {
                    Ok(_) => {
                        n += 1;
                        seen.items.insert(i);
                    }
                    Err(w) => why = why.or(Some(w)),
                }
            }
            let least = count(&of["minContains"]).unwrap_or(1);
            if n < least {
                let (w, why) = why.unwrap_or((at.to_string(), "has no item".into()));
                let what = format!("({w} {why})");
                return no(match least {
                    1 => format!("must have an item of a certain form, and has none {what}"),
                    _ => format!(
                        "must have at least {least} items of a certain form, and has {n} {what}"
                    ),
                });
            }
            if let Some(most) = count(&of["maxContains"]).filter(|m| n > *m) {
                return no(format!(
                    "must have at most {most} item{} of a certain form, and has {n}",
                    s(most)
                ));
            }
        }
        Ok(())
    }

    fn fields(
        &self,
        of: &'s Value,
        fields: &Map<String, Value>,
        at: &str,
        deep: usize,
        seen: &mut Seen,
    ) -> Result<(), Wrong> {
        let no = |why: String| Err((at.to_string(), why));
        let long = fields.len() as u64;
        for k in of["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !fields.contains_key(k) {
                return no(format!("must have the field {k:?}, and has none"));
            }
        }
        if let Some(n) = count(&of["minProperties"]).filter(|n| long < *n) {
            return no(format!(
                "must have at least {n} field{}, and has {long}",
                s(n)
            ));
        }
        if let Some(n) = count(&of["maxProperties"]).filter(|n| long > *n) {
            return no(format!(
                "must have at most {n} field{}, and has {long}",
                s(n)
            ));
        }
        if let Some(names) = of.get("propertyNames") {
            for k in fields.keys() {
                let name = Value::String(k.clone());
                if let Err((_, why)) = self.held(names, &name, at, deep + 1) {
                    return Err((under(at, k), format!("has a name that {why}")));
                }
            }
        }
        for k in ["dependentRequired", "dependentSchemas", "dependencies"] {
            for (when, then) in of[k].as_object().into_iter().flatten() {
                if !fields.contains_key(when) {
                    continue;
                }
                if let Some(must) = then.as_array() {
                    let miss = must
                        .iter()
                        .filter_map(Value::as_str)
                        .find(|m| !fields.contains_key(*m));
                    if let Some(m) = miss {
                        return no(format!(
                            "must have the field {m:?} where it has {when:?}, and has none"
                        ));
                    }
                } else {
                    let whole = Value::Object(fields.clone());
                    seen.and(self.held(then, &whole, at, deep + 1)?);
                }
            }
        }
        let own = of["properties"].as_object();
        let by_form = of["patternProperties"].as_object();
        let others = of.get("additionalProperties");
        for (k, x) in fields {
            let mut known = false;
            if let Some(form) = own.and_then(|p| p.get(k)) {
                known = true;
                match form {
                    Value::Bool(false) => return Err((under(at, k), "may not be there".into())),
                    form => drop(self.held(form, x, &under(at, k), deep + 1)?),
                }
            }
            for (p, form) in by_form.into_iter().flatten() {
                if self.matches(p, k) {
                    known = true;
                    self.held(form, x, &under(at, k), deep + 1)?;
                }
            }
            if let (false, Some(others)) = (known, others) {
                known = true;
                self.rest(others, x, k, at, deep)?;
            }
            if known {
                seen.fields.insert(k.clone());
            }
        }
        Ok(())
    }
}

/// A count, that a schema may also write `2.0`.
fn count(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| {
        v.as_f64()
            .filter(|f| f.fract() == 0.0 && *f >= 0.0)
            .map(|f| f as u64)
    })
}
