//! Values as XML and XML as values: `order.to_xml("order")`, and
//! `Order.from_xml(text)` (SPEC §4, *XML*). A body of a request and an answer
//! of a service go the same way.
//!
//! A value has no attributes and XML has no lists, so two things are said by
//! names: `@id` is an attribute, `#text` the words of an element that has
//! attributes too; a list is its element once for each item.
//!
//! A document is held to being one: its elements close in their order, there
//! is one around all the others, and nothing it declares is known. It is
//! written by somebody else, so it goes no deeper than [`DEEP`].

use crate::ast::{File, Type, TypeDecl};
use crate::money::Money;
use quick_xml::events::Event;
use serde_json::{Map, Value};
use std::collections::HashSet;

/// How deep elements go, in what is read and in what is written: a value
/// that is read here is kept as JSON, which goes no deeper than 128.
const DEEP: usize = 100;

/// The words of an element beside its attributes, in a `Json`.
const WORDS: &str = "#text";

/// A name as XML has them, `soap:Envelope` with it.
pub fn a_name(name: &str) -> bool {
    let first = |c: char| c.is_alphabetic() || c == '_' || c == ':';
    let more = |c: char| first(c) || c.is_numeric() || c == '-' || c == '.' || c == '\u{b7}';
    name.len() <= 1000 && name.starts_with(first) && name.chars().all(more)
}

/// Characters that no XML holds, written as they are or by their number.
fn no_character(c: char) -> bool {
    (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || matches!(c, '\u{fffe}' | '\u{ffff}')
}

fn escaped(text: &str, quoted: bool, out: &mut String) -> Result<(), String> {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quoted => out.push_str("&quot;"),
            // Read as a space, or as another end of a line, where it stands
            // as it is.
            '\r' => out.push_str("&#13;"),
            '\n' if quoted => out.push_str("&#10;"),
            '\t' if quoted => out.push_str("&#9;"),
            c if no_character(c) => {
                return Err(format!(
                    "XML holds no character U+{:04X}, and a text has one",
                    c as u32
                ))
            }
            c => out.push(c),
        }
    }
    Ok(())
}

/// A value that is one piece of text there. An amount is: `18.50 EUR`.
fn is_plain(v: &Value) -> bool {
    match v {
        Value::Array(_) => false,
        Value::Object(_) => Money::read(v).is_ok(),
        _ => true,
    }
}

/// Why a list alone is no document.
pub fn one_element(root: &str) -> String {
    format!("a list is written as one element for each item, and a document is one element: give the list a name inside it, as in `Map {{ \"item\": items }}.to_xml(\"{root}\")`")
}

/// A value as the element of a name, with all it holds inside.
pub fn written(root: &str, v: &Value) -> Result<String, String> {
    let mut out = String::new();
    match v {
        Value::Array(_) => return Err(one_element(root)),
        Value::Null => {
            named(root)?;
            out = format!("<{root}/>");
        }
        v => element(root, v, 1, &mut out)?,
    }
    Ok(out)
}

/// The same with the line that a document begins with.
pub fn document(root: &str, v: &Value) -> Result<String, String> {
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}",
        written(root, v)?
    ))
}

fn named(name: &str) -> Result<(), String> {
    match a_name(name) {
        true => Ok(()),
        false => Err(format!(
            "{} is no name of an element: a letter first, then letters, digits, `-`, `_`, `.` and `:`",
            crate::expr::short(&Value::from(name), 80)
        )),
    }
}

fn element(name: &str, v: &Value, deep: usize, out: &mut String) -> Result<(), String> {
    if deep > DEEP {
        return Err(format!("it goes more than {DEEP} elements deep"));
    }
    if out.len() as u64 > crate::shared::ROOM {
        return Err(format!(
            "it is longer than {} MB",
            crate::shared::ROOM >> 20
        ));
    }
    named(name)?;
    out.push('<');
    out.push_str(name);
    let fields = match v {
        v if is_plain(v) => {
            return match crate::expr::text(v) {
                t if v.is_null() || t.is_empty() => {
                    out.push_str("/>");
                    Ok(())
                }
                t => {
                    out.push('>');
                    escaped(&t, false, out)?;
                    closes(name, out);
                    Ok(())
                }
            }
        }
        Value::Object(fields) => fields,
        _ => {
            return Err(format!(
                "`{name}` holds a list right inside a list, which has no name to be written under"
            ))
        }
    };
    for (k, v) in fields {
        let Some(k) = k.strip_prefix('@') else {
            continue;
        };
        named(k).map_err(|e| format!("in `{name}`: {e}"))?;
        if !is_plain(v) {
            return Err(format!(
                "`@{k}` of `{name}` is an attribute, which is one text, and this is {}",
                crate::expr::short(v, 60)
            ));
        }
        if !v.is_null() {
            out.push_str(&format!(" {k}=\""));
            escaped(&crate::expr::text(v), true, out)?;
            out.push('"');
        }
    }
    let inside = |(k, v): &(&String, &Value)| !k.starts_with('@') && !v.is_null();
    if !fields.iter().any(|f| inside(&f)) {
        out.push_str("/>");
        return Ok(());
    }
    out.push('>');
    for (k, v) in fields.iter().filter(inside) {
        match v {
            v if k == WORDS && is_plain(v) => escaped(&crate::expr::text(v), false, out)?,
            v if k == WORDS => {
                return Err(format!(
                    "`{WORDS}` of `{name}` is its words, one text, and this is {}",
                    crate::expr::short(v, 60)
                ))
            }
            Value::Array(all) => {
                for v in all.iter().filter(|v| !v.is_null()) {
                    element(k, v, deep + 1, out)?;
                }
            }
            v => element(k, v, deep + 1, out)?,
        }
    }
    closes(name, out);
    Ok(())
}

fn closes(name: &str, out: &mut String) {
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

/// One element of a document, with what it says and holds.
#[derive(Debug, Default)]
struct Element {
    name: String,
    /// Its attributes, in their order.
    said: Vec<(String, String)>,
    inside: Vec<Element>,
    words: String,
}

/// The document a text holds: the element around all others.
fn read(text: &str) -> Result<Element, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut xml = quick_xml::Reader::from_str(text);
    let line = |at: u64| {
        let at = (at as usize).min(text.len());
        1 + text.as_bytes()[..at]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
    };
    let mut open: Vec<Element> = vec![];
    let mut whole: Option<Element> = None;
    loop {
        let at = xml.buffer_position();
        let no = |why: &str| Err(format!("the text is not XML, line {}: {why}", line(at)));
        let e = match xml.read_event() {
            Ok(e) => e,
            Err(e) => {
                let at = line(xml.error_position());
                return Err(format!("the text is not XML, line {at}: {e}"));
            }
        };
        let words = |t: &str| t.replace("\r\n", "\n").replace('\r', "\n");
        let said = match e {
            Event::Start(ref s) | Event::Empty(ref s) => {
                if whole.is_some() {
                    return no("a document is one element, and here a second begins");
                }
                if open.len() >= DEEP {
                    return no(&format!("it goes more than {DEEP} elements deep"));
                }
                let mut one = Element {
                    name: s.name().as_ref().to_string(),
                    ..Default::default()
                };
                if !a_name(&one.name) {
                    return no(&format!(
                        "`<{}>` is no element",
                        crate::expr::short(&Value::from(one.name.as_str()), 60)
                    ));
                }
                let mut had = HashSet::new();
                for a in s.attributes().with_checks(false) {
                    let a = match a {
                        Ok(a) => a,
                        Err(e) => return no(&format!("an attribute of `<{}>`: {e}", one.name)),
                    };
                    let name = a.key.as_ref().to_string();
                    let mut value = String::new();
                    if let Err(why) = known(&a.value, &mut value) {
                        return no(&why);
                    }
                    if !had.insert(name.clone()) {
                        return no(&format!("`<{}>` says `{name}` twice", one.name));
                    }
                    one.said.push((name, value));
                }
                match e {
                    Event::Start(_) => {
                        open.push(one);
                        continue;
                    }
                    _ => {
                        match open.last_mut() {
                            Some(o) => o.inside.push(one),
                            None => whole = Some(one),
                        }
                        continue;
                    }
                }
            }
            Event::End(_) => {
                // The reader holds each end to its beginning.
                let Some(one) = open.pop() else {
                    return no("an element ends that never began");
                };
                match open.last_mut() {
                    Some(o) => o.inside.push(one),
                    None => whole = Some(one),
                }
                continue;
            }
            Event::Text(t) => words(&t.into_inner()),
            Event::CData(t) => words(&t.into_inner()),
            Event::GeneralRef(r) => {
                let mut out = String::new();
                if let Err(why) = known(&format!("&{};", r.into_inner()), &mut out) {
                    return no(&why);
                }
                out
            }
            Event::Eof => break,
            // What it declares is not known here, nor fetched.
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => continue,
        };
        match open.last_mut() {
            Some(o) => o.words.push_str(&said),
            None if said.trim().is_empty() => {}
            None => return no("there are words outside its elements"),
        }
    }
    if let Some(o) = open.last() {
        return Err(format!(
            "the text is not XML: `<{}>` is not closed (the text may be cut off)",
            o.name
        ));
    }
    whole.ok_or_else(|| "the text is not XML: it holds no element".to_string())
}

/// Characters with their entities read, those of XML and those by a number.
fn known(text: &str, out: &mut String) -> Result<(), String> {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(80).position(|b| b == b';');
        let Some(end) = end else {
            return Err("a `&` that begins no entity: it is written `&amp;`".into());
        };
        let before = out.len();
        super::read(&rest[..=end], out);
        if out[before..].len() == end + 1 && out[before..].starts_with('&') {
            return Err(format!(
                "`{}` is an entity that is not known here: those of XML are (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`), and characters by their number",
                &rest[..=end]
            ));
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(())
}

/// A name without what stands before its `:`.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Whether a field is meant by a name of the document: as it is written,
/// else without its prefix, else with `_` for the signs that no name of a
/// field holds (`order-id`). The first of the three that any has counts.
fn of_field<'e, T>(field: &str, all: &'e [T], name: impl Fn(&T) -> &str) -> Vec<&'e T> {
    let plain = |n: &str| local(n).replace(['-', '.'], "_");
    let ways: [&dyn Fn(&str) -> bool; 3] = [&|n| n == field, &|n| local(n) == field, &|n| {
        plain(n) == field
    }];
    for way in ways {
        let its: Vec<&T> = all.iter().filter(|x| way(name(x))).collect();
        if !its.is_empty() {
            return its;
        }
    }
    vec![]
}

impl Element {
    /// What it says of itself, without the names it declares.
    fn attributes(&self) -> impl Iterator<Item = &(String, String)> {
        self.said
            .iter()
            .filter(|(n, _)| n != "xmlns" && !n.starts_with("xmlns:"))
    }

    /// `<note xsi:nil="true"/>`: there is none.
    fn is_none(&self) -> bool {
        self.said
            .iter()
            .any(|(n, v)| n.ends_with(":nil") && matches!(v.trim(), "true" | "1"))
    }

    fn is_empty(&self) -> bool {
        self.inside.is_empty() && self.words.trim().is_empty() && self.attributes().next().is_none()
    }

    /// Itself as a value that no type describes.
    fn json(&self) -> Value {
        if self.is_none() {
            return Value::Null;
        }
        let words = self.words.trim();
        if self.inside.is_empty() && self.said.is_empty() {
            return Value::from(words);
        }
        let mut out = Map::new();
        for (n, v) in &self.said {
            out.insert(format!("@{n}"), Value::from(v.as_str()));
        }
        let mut several = HashSet::new();
        for e in &self.inside {
            let v = e.json();
            match out.get_mut(&e.name) {
                None => {
                    out.insert(e.name.clone(), v);
                }
                Some(Value::Array(all)) if several.contains(&e.name) => all.push(v),
                Some(had) => {
                    *had = Value::Array(vec![had.take(), v]);
                    several.insert(&e.name);
                }
            }
        }
        if !words.is_empty() {
            out.insert(WORDS.into(), Value::from(words));
        }
        Value::Object(out)
    }

    /// What it holds, by name, for who asked for something it lacks.
    fn holds(&self) -> String {
        let mut all: Vec<String> = vec![];
        for e in &self.inside {
            let said = format!("`<{}>`", e.name);
            if !all.contains(&said) {
                all.push(said);
            }
            if all.len() > 8 {
                all[8] = "…".into();
                break;
            }
        }
        all.extend(self.attributes().take(8).map(|(n, _)| format!("`{n}=`")));
        match all.is_empty() {
            true => "it holds nothing".into(),
            false => format!("it holds {}", all.join(", ")),
        }
    }

    fn value(&self, ty: &Type, f: &File) -> Result<Value, String> {
        let name = &self.name;
        match f.under(ty) {
            Type::Optional(_) if self.is_none() || self.is_empty() => Ok(Value::Null),
            Type::Optional(t) => self.value(t, f),
            Type::Json => Ok(self.json()),
            Type::Map(t) => {
                let mut out = Map::new();
                for e in &self.inside {
                    if out.insert(e.name.clone(), e.value(t, f)?).is_some() {
                        return Err(format!(
                            "`<{name}>` holds `<{}>` more than once, and a map has each name once",
                            e.name
                        ));
                    }
                }
                Ok(Value::Object(out))
            }
            // Each element that stands in it.
            Type::List(t) => {
                let first = self.inside.first().map(|e| &e.name);
                if self.inside.iter().any(|e| Some(&e.name) != first) {
                    return Err(format!(
                        "`<{name}>` is asked for as a list, and its elements are of several names ({}): a type of its own, with a field for each, reads it",
                        self.holds()
                    ));
                }
                self.inside.iter().map(|e| e.value(t, f)).collect()
            }
            Type::Named(n) => match f.type_decl(n) {
                Some(d) if !d.variants.is_empty() => Err(format!(
                    "`<{name}>`: `{n}` is one of several shapes, and XML does not say which"
                )),
                Some(d) if d.choices.is_empty() => self.record(d, f),
                _ => self.plain(ty, f),
            },
            Type::Money => {
                // `<price currency="EUR">18.50</price>`, as bills write it.
                let of = |n: &str| {
                    matches!(
                        local(n).to_ascii_lowercase().as_str(),
                        "currency" | "currencyid" | "currencycode" | "ccy"
                    )
                };
                match self.said.iter().find(|(n, _)| of(n)) {
                    Some((_, c)) if self.inside.is_empty() => {
                        let said = format!("{} {}", self.words.trim(), c.trim());
                        crate::expr::from_cell(&Type::Text, &said, ty, f)
                            .unwrap_or(Ok(Value::Null))
                            .map_err(|e| format!("`<{name}>`: {e}"))
                    }
                    _ => self.plain(ty, f),
                }
            }
            _ => self.plain(ty, f),
        }
    }

    /// Its words, as a value of a type that is one text there.
    fn plain(&self, ty: &Type, f: &File) -> Result<Value, String> {
        if let Some(e) = self.inside.first() {
            return Err(format!(
                "`<{}>` holds elements (`<{}>`), and {} is asked for",
                self.name,
                e.name,
                crate::expr::a_type(ty)
            ));
        }
        cell(&self.words, ty, f).map_err(|e| format!("`<{}>`: {e}", self.name))
    }

    fn record(&self, d: &TypeDecl, f: &File) -> Result<Value, String> {
        let mut out = Map::new();
        for (field, ty) in &d.fields {
            let v = match d.held.usually(field) {
                Some(usual) if !self.says(field, ty, f) => usual.clone(),
                _ => self.field(field, ty, f)?,
            };
            out.insert(field.clone(), v);
        }
        Ok(Value::Object(out))
    }

    /// Whether it says anything of a field that has a default: `<qty/>` says
    /// no number.
    fn says(&self, field: &str, ty: &Type, f: &File) -> bool {
        let words = matches!(f.solid(ty), Type::Text);
        let empty = |e: &Element| {
            !words && e.inside.is_empty() && e.words.trim().is_empty() && e.said.is_empty()
        };
        let its = of_field(field, &self.inside, |e| &e.name);
        if !its.is_empty() {
            return !matches!(its[..], [one] if empty(one));
        }
        let said: Vec<_> = self.attributes().cloned().collect();
        let given = of_field(field, &said, |(n, _)| n);
        (given.first()).map_or(field == "text", |(_, v)| words || !v.trim().is_empty())
    }

    fn field(&self, field: &str, ty: &Type, f: &File) -> Result<Value, String> {
        let name = &self.name;
        let its = of_field(field, &self.inside, |e| &e.name);
        if let Type::List(t) = f.solid(ty) {
            if its.is_empty() {
                return Ok(match ty {
                    Type::Optional(_) => Value::Null,
                    _ => Value::Array(vec![]),
                });
            }
            return (its.iter().map(|e| e.value(t, f)))
                .collect::<Result<_, _>>()
                .map_err(|why| match its[..] {
                    // `<lines><line/><line/></lines>`.
                    [one] if !one.inside.is_empty() => format!(
                        "{why}. `{field}` is a list of each `<{0}>` in `<{name}>`; where `<{0}>` is one element around all of them, it is a type of its own: `type Its {{ {1}: List<…> }}`",
                        one.name, local(&one.inside[0].name)
                    ),
                    _ => why,
                });
        }
        if let [one] = its[..] {
            return one.value(ty, f);
        }
        if its.len() > 1 && ty.solid() == &Type::Json {
            return Ok(its.iter().map(|e| e.json()).collect());
        }
        if its.len() > 1 {
            return Err(format!(
                "`<{name}>` holds `<{}>` {} times, and `{field}` is one: a `List<…>` holds them all",
                its[0].name,
                its.len()
            ));
        }
        let said: Vec<_> = self.attributes().cloned().collect();
        if let Some((n, v)) = of_field(field, &said, |(n, _)| n).first() {
            return match ty.solid() {
                Type::Json => Ok(Value::from(v.as_str())),
                _ => cell(v, ty, f).map_err(|e| format!("`{n}` of `<{name}>`: {e}")),
            };
        }
        match ty {
            // The words of an element that has attributes, or parts.
            _ if field == "text" && !matches!(ty.solid(), Type::Map(_)) => match ty.solid() {
                Type::Json => Ok(Value::from(self.words.trim())),
                _ => cell(&self.words, ty, f).map_err(|e| format!("the words of `<{name}>`: {e}")),
            },
            Type::Optional(_) => Ok(Value::Null),
            _ => Err(format!(
                "`<{name}>` has no `{field}`, as an element or as an attribute: {}",
                self.holds()
            )),
        }
    }
}

/// One text of a document as a value.
fn cell(text: &str, ty: &Type, f: &File) -> Result<Value, String> {
    crate::expr::from_cell(&Type::Text, text.trim(), ty, f)
        .unwrap_or_else(|| Err(format!("a text is no {}", crate::expr::type_name(ty))))
}

/// `T.from_xml(text)`: the document as a value of a type, the name of the
/// element around it being its own affair. A `Json` holds it under that name.
pub fn of_type(text: &str, ty: &Type, f: &File) -> Result<Value, String> {
    let e = read(text)?;
    let v = match ty.solid() {
        Type::Json => Value::Object(Map::from_iter([(e.name.clone(), e.json())])),
        _ => e.value(ty, f)?,
    };
    crate::expr::conform(&v, ty, f)?;
    Ok(v)
}

/// Whether a media type is one of XML's: `text/xml`, `application/soap+xml`.
pub fn is_its_type(kind: &str) -> bool {
    let kind = kind.split(';').next().unwrap_or("").trim();
    let kind = kind.to_ascii_lowercase();
    matches!(kind.as_str(), "application/xml" | "text/xml") || kind.ends_with("+xml")
}

#[cfg(test)]
mod tests;
