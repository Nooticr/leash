//! A file sent to a service: what an `api` tool sends when one of its inputs
//! is an `Image`, a `Document`, a `File`...
//!
//! Its path means nothing to another machine, so the file itself goes: alone,
//! as the body (`body photo`), or beside the other inputs, each a part of a
//! `multipart/form-data`. A file that is known by its address (`https://...`)
//! is sent as that address: the service can fetch it.

use crate::ast::{File, Type};
use serde_json::{Map, Value};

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
/// `None` where none of these inputs is one, and JSON is sent.
pub fn of(
    left: &Map<String, Value>,
    inputs: &[(String, Type)],
    f: &File,
) -> Result<Option<(String, Vec<u8>)>, String> {
    if !(inputs.iter()).any(|(n, t)| left.get(n).is_some_and(|v| is_here(v, t))) {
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
            parts.push((
                name.as_str(),
                match v {
                    Value::String(s) if is_here(v, ty) => Part::File(file(s, ty, f)?),
                    v => Part::Text(crate::expr::text(v)),
                },
            ));
        }
    }
    Ok(Some(multipart(&parts)))
}

/// `multipart/form-data`: its media type and its bytes.
pub fn multipart<'a>(parts: &'a [(&str, Part)]) -> (String, Vec<u8>) {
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
