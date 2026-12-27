//! A file sent to a service: what an `api` tool sends when one of its inputs
//! is an `Image`, a `Document`, a `File`...
//!
//! Its path means nothing to another machine, so the file itself goes: alone,
//! as the body (`body photo`), or beside the other inputs, each a part of a
//! `multipart/form-data`. A file that is known by its address (`https://...`)
//! is sent as that address: the service can fetch it.

use crate::ast::{File, Repeats, Type};
use serde_json::{Map, Value};

/// The fields of a form sent in parts, in order: a text as it is, a file as
/// `{"name": ..., "data": <base64>}`, the way a caller sends one in JSON. None:
/// the body is no such form.
pub fn read(kind: &str, raw: &[u8]) -> Result<Option<Vec<(String, String)>>, String> {
    let mut said = kind.split(';').map(str::trim);
    if !said
        .next()
        .is_some_and(|k| k.eq_ignore_ascii_case("multipart/form-data"))
    {
        return Ok(None);
    }
    let of = |s: &str, name: &str| -> Option<String> {
        let (k, v) = s.split_once('=')?;
        let v = v.trim();
        let v = v
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(v);
        k.trim().eq_ignore_ascii_case(name).then(|| v.to_string())
    };
    let boundary = said
        .find_map(|s| of(s, "boundary"))
        .filter(|b| !b.is_empty());
    let bad = || "the body is not the form in parts it says it is".to_string();
    let mark = format!("--{}", boundary.ok_or_else(bad)?).into_bytes();
    let find = |from: usize, what: &[u8]| -> Option<usize> {
        let hay = raw.get(from..)?;
        hay.windows(what.len())
            .position(|w| w == what)
            .map(|i| from + i)
    };
    let mut out = vec![];
    let mut at = find(0, &mark).ok_or_else(bad)? + mark.len();
    // Each mark but the first follows a line's end, which is not the part's.
    let next = [b"\r\n", &mark[..]].concat();
    while !raw[at..].starts_with(b"--") {
        let head = find(at, b"\r\n").ok_or_else(bad)? + 2;
        // A part with no header at all begins with the empty line.
        let (end, body) = match raw[head..].starts_with(b"\r\n") {
            true => (head, head + 2),
            false => {
                let end = find(head, b"\r\n\r\n").ok_or_else(bad)?;
                (end, end + 4)
            }
        };
        let last = find(body.saturating_sub(2), &next).ok_or_else(bad)?;
        let bytes = raw.get(body..last).unwrap_or_default();
        at = last + next.len();
        let head = String::from_utf8_lossy(&raw[head..end]).into_owned();
        let place = head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-disposition")
                .then_some(v)
        });
        let of_part = |name: &str| place?.split(';').find_map(|s| of(s.trim(), name));
        let name = of_part("name").ok_or_else(bad)?;
        let text = match of_part("filename") {
            // A box for a file with none chosen.
            Some(f) if f.is_empty() && bytes.is_empty() => continue,
            Some(f) => {
                let data = crate::endpoint::base64(bytes);
                serde_json::json!({"name": f, "data": data}).to_string()
            }
            None => String::from_utf8(bytes.to_vec())
                .map_err(|_| format!("`{name}` is not text in UTF-8"))?,
        };
        out.push((name, text));
    }
    Ok(Some(out))
}

/// A file to send: its name, its media type and its bytes.
pub struct Sent {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// The largest file sent in one request.
const MOST: u64 = 512 * 1024 * 1024;

pub enum Part {
    Text(String),
    File(Sent),
}

/// The file a value names, read from this machine.
pub fn file(path: &str, ty: &Type, f: &File) -> Result<Sent, String> {
    let at = crate::sent::found(path, f);
    let shown = crate::expr::short(&Value::from(path), 200);
    if crate::sent::is_private(at.file_name().unwrap_or_default().as_ref()) {
        return Err(format!("{shown} is never sent: it holds keys, or a run"));
    }
    let size = (std::fs::metadata(&at).ok().filter(|m| m.is_file()))
        .ok_or_else(|| format!("{shown} is not there: a file that is sent is a file here"))?
        .len();
    if size > MOST {
        return Err(format!("{shown} is more than the 512 MB sent at once"));
    }
    let bytes = std::fs::read(&at).map_err(|e| format!("{shown}: {e}"))?;
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    let (kind, mime) = crate::seen::what(&name, &bytes);
    use crate::seen::Kind;
    let fits = match ty {
        Type::Image => kind == Kind::Image,
        Type::Audio => matches!(kind, Kind::Audio | Kind::Video),
        Type::Video => kind == Kind::Video,
        _ => true,
    };
    if !fits {
        let is = crate::expr::type_name(ty);
        return Err(format!(
            "{shown} is {}, not the `{is}` that is sent",
            kind.word()
        ));
    }
    // A name in a header is one line, without the quotes that end it.
    let plain = |c: char| match c {
        '"' | '\\' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    Ok(Sent {
        name: name.chars().map(plain).collect(),
        mime,
        bytes,
    })
}

/// Whether this value is a file of this machine.
fn is_here(v: &Value, ty: &Type) -> bool {
    match (ty, v) {
        (Type::Optional(t), v) => is_here(v, t),
        (Type::List(t), Value::Array(all)) => all.iter().any(|v| is_here(v, t)),
        (t, Value::String(s)) => crate::sent::is_file(t) && !crate::sent::is_address(s),
        _ => false,
    }
}

/// The body of a request that carries a file: its media type and its bytes.
/// `None` where none of these inputs is one, and JSON is sent. `named` is
/// how the parts are called that are no file (`as form`); without it, each
/// input is one part, a list or a record as the JSON it is.
pub fn of(
    left: &Map<String, Value>,
    inputs: &[(String, Type)],
    named: Option<Repeats>,
    always: bool,
    f: &File,
) -> Result<Option<(String, Vec<u8>)>, String> {
    if !always && !(inputs.iter()).any(|(n, t)| left.get(n).is_some_and(|v| is_here(v, t))) {
        return Ok(None);
    }
    let mut parts = vec![];
    for (name, v) in left {
        let ty = inputs.iter().find(|(n, _)| n == name).map(|(_, t)| t);
        let ty = ty.unwrap_or(&Type::Json).solid();
        let (ty, all) = match (ty, v) {
            (_, Value::Null) => continue,
            // Several files are as many parts of one name.
            (Type::List(t), Value::Array(all)) if crate::sent::is_file(t) => {
                (&**t, all.iter().collect::<Vec<_>>())
            }
            (t, v) => (t, vec![v]),
        };
        for v in all {
            match (v, named) {
                (Value::String(s), _) if is_here(v, ty) => {
                    let several = matches!(named, Some(Repeats::Brackets)) && is_list(inputs, name);
                    let called = match several {
                        true => format!("{name}[]"),
                        false => name.clone(),
                    };
                    parts.push((called, Part::File(file(s, ty, f)?)))
                }
                (v, Some(lists)) => {
                    let mut out = vec![];
                    put(name.clone(), v, lists, &mut out);
                    parts.extend(out.into_iter().map(|(n, t)| (n, Part::Text(t))));
                }
                (v, None) => parts.push((name.clone(), Part::Text(crate::expr::text(v)))),
            }
        }
    }
    Ok(Some(multipart(&parts)))
}

/// Whether an input takes a list.
fn is_list(inputs: &[(String, Type)], name: &str) -> bool {
    inputs
        .iter()
        .any(|(n, t)| n == name && matches!(t.solid(), Type::List(_)))
}

/// A value as the fields of a form, each with the way to it in brackets.
fn put(name: String, v: &Value, lists: Repeats, out: &mut Vec<(String, String)>) {
    match v {
        Value::Null => {}
        // An amount is one value: `18.50 EUR`.
        v if crate::money::Money::read(v).is_ok() => out.push((name, crate::expr::text(v))),
        Value::Object(fields) => {
            for (k, v) in fields {
                put(format!("{name}[{k}]"), v, lists, out);
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                let of = match (v.is_object() || v.is_array(), lists) {
                    (true, _) => format!("{name}[{i}]"),
                    (false, Repeats::Brackets) => format!("{name}[]"),
                    (false, Repeats::Name) => name.clone(),
                };
                put(of, v, lists, out);
            }
        }
        v => out.push((name, crate::expr::text(v))),
    }
}

/// `application/x-www-form-urlencoded`: the fields of an object, each under
/// its name. What is inside another value has the names on the way to it, in
/// brackets: `card[number]=…`, `items[0][price]=…`. None is no field.
pub fn fields(all: &serde_json::Map<String, Value>, lists: Repeats) -> String {
    let mut out = vec![];
    for (k, v) in all {
        put(k.clone(), v, lists, &mut out);
    }
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(out)
        .finish()
}

/// `multipart/form-data`: its media type and its bytes.
pub fn multipart<'a, N: AsRef<str>>(parts: &'a [(N, Part)]) -> (String, Vec<u8>) {
    let bytes = |p: &'a Part| -> &'a [u8] {
        match p {
            Part::Text(t) => t.as_bytes(),
            Part::File(s) => &s.bytes,
        }
    };
    // A boundary no part holds: they are looked through for it.
    let size: usize = parts.iter().map(|(_, p)| bytes(p).len()).sum();
    let mut boundary = format!("leash-{:016x}", size as u64 ^ 0x9e37_79b9_7f4a_7c15);
    let holds = |p: &Part, b: &str| match p {
        Part::Text(t) => t.contains(b),
        Part::File(s) => s.bytes.windows(b.len()).any(|w| w == b.as_bytes()),
    };
    while parts.iter().any(|(_, p)| holds(p, &boundary)) {
        boundary.push('x');
    }
    let mut body = vec![];
    for (name, part) in parts {
        // As a browser writes a name (a key of a map may be any text).
        let name = (name.as_ref().replace('"', "%22"))
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        let more = match part {
            Part::Text(_) => String::new(),
            Part::File(s) => format!("; filename=\"{}\"\r\ncontent-type: {}", s.name, s.mime),
        };
        body.extend_from_slice(
            format!(
                "--{boundary}\r\ncontent-disposition: form-data; name=\"{name}\"{more}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes(part));
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}
