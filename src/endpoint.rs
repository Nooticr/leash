//! A workflow reached from outside.
//!
//! `expose "/sdr" as visitor { ... }` in a workflow makes the server answer
//! at that path. What it answers is the same for every endpoint of every
//! Leash program: the endpoint contract, version 1. A caller that knows the
//! contract can use any of them, and so can another Leash program: an agent
//! whose provider is `remote` hands its tasks to one.
//!
//!   GET  /.well-known/leash.json   the endpoints this server has
//!   GET  /sdr                      the card: what it takes and answers
//!   GET  /sdr/openapi.json         the same, as an OpenAPI 3.1 document
//!   POST /sdr                      {inputs}  -> a run (201), or the run
//!                                  an `Idempotency-Key` already began (200)
//!   GET  /sdr/runs/{id}            where the run stands, as its caller
//!                                  sees it; `?wait=20` holds until it moves
//!   GET  /sdr/runs/{id}/events     the same, as it happens (server-sent
//!                                  events; `Last-Event-ID` picks up)
//!   POST /sdr/runs/{id}/answers    {ask, answer, value?, n?}: what the run
//!                                  asked of its caller
//!   GET  /sdr/socket               all of it over one WebSocket
//!
//! A caller sees its own runs and nothing of how they are played: what the
//! workflow says (`say`), which step it is at, what it asks of the caller,
//! and its result or the reason it failed.

use crate::ast::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

pub const CONTRACT: &str = "leash.endpoint/1";

/// What the server itself answers at: an endpoint does not take its place.
const RESERVED: [&str; 7] = [
    "runs",
    "workflows",
    "signals",
    "schedules",
    "team",
    ".well-known",
    "endpoints",
];

/// The other first words the server answers under: a route there would hide
/// what is the operator's (`POST /pause`), or be hidden by it.
const ANSWERED: [&str; 26] = [
    "a2a",
    "agents",
    "carried",
    "follows",
    "health",
    "listeners",
    "locks",
    "mcp",
    "members",
    "memory",
    "metrics",
    "notes",
    "once",
    "openapi.json",
    "org",
    "pause",
    "ready",
    "resume",
    "rules",
    "shifts",
    "tenants",
    "tokens",
    "transport",
    "versions",
    "view",
    "worklist",
];

/// What follows an endpoint's own path.
const OWN: [&str; 3] = ["runs", "socket", "openapi.json"];

/// `text/xml`, `text/plain; version=0.0.4; charset=utf-8`: the type of an
/// answer, with what it says of itself.
pub fn media_type(t: &str) -> bool {
    let word = |s: &str| {
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_');
        !s.is_empty() && s.len() < 100 && s.chars().all(ok)
    };
    // `profile="https://x.example/s"`: between quotes, any plain text.
    let quoted = |s: &str| {
        let inner = s.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
        inner.is_some_and(|s| {
            s.len() < 200
                && s.chars()
                    .all(|c| matches!(c, ' '..='~') && !matches!(c, '"' | '\\' | ';'))
        })
    };
    let two = |s: &str, at: char, ok: &dyn Fn(&str) -> bool| {
        s.split_once(at).is_some_and(|(a, b)| word(a) && ok(b))
    };
    let mut parts = t.split(';').map(str::trim);
    parts.next().is_some_and(|kind| two(kind, '/', &word))
        && parts.all(|p| two(p, '=', &|v| word(v) || quoted(v)))
}

/// Whether an `HttpReply` can be sent: its status, and the type it names.
pub fn may_be_sent(reply: &serde_json::Value) -> Result<(), String> {
    if let Some(s) = reply["status"]
        .as_i64()
        .filter(|s| !(200..=599).contains(s))
    {
        return Err(format!("{REPLY}.status: {s}, and it is from 200 to 599"));
    }
    if reply["file"].is_string() && reply["body"].as_str().is_some_and(|b| !b.is_empty()) {
        return Err(format!(
            "{REPLY}: it has a `body` and a `file`, and one of them is sent: leave the `body` empty"
        ));
    }
    match reply["type"].as_str().filter(|t| !media_type(t)) {
        Some(t) => Err(format!(
            "{REPLY}.type: {t:?}, and it is written as in \"text/xml\" or \"text/plain; version=0.0.4\""
        )),
        None => Ok(()),
    }
}

/// Whether a text would end the script it is put in, or hide what follows.
pub fn ends_a_script(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("</script") || low.contains("<!--")
}

/// A page with the program's scripts at its end, and what a browser is told
/// of them: these run, by what they hold, and may ask this server; nothing
/// else in the page runs.
pub fn with_scripts(page: &str, scripts: &[&str]) -> (String, String) {
    use sha2::{Digest, Sha256};
    let mut all = String::new();
    let mut sums = vec![];
    for s in scripts {
        all.push_str(&format!("<script>{s}</script>"));
        sums.push(format!(
            "'sha256-{}'",
            base64(&Sha256::digest(s.as_bytes()))
        ));
    }
    let end = page.to_ascii_lowercase().rfind("</body>");
    let at = end.unwrap_or(page.len());
    let whole = format!("{}{all}{}", &page[..at], &page[at..]);
    let rule = format!("; script-src {}; connect-src 'self'", sums.join(" "));
    (whole, rule)
}

/// `/sdr`, `/sales/sdr`: a path of plain words.
pub fn path_ok(path: &str) -> Result<(), String> {
    let Some(rest) = path.strip_prefix('/') else {
        return Err("a path begins with `/`: \"/sdr\"".into());
    };
    if rest.is_empty() {
        return Err("`/` is the server's own: give the endpoint a name, \"/sdr\"".into());
    }
    if rest.ends_with('/') {
        return Err("a path does not end with `/`".into());
    }
    let segments: Vec<&str> = rest.split('/').collect();
    for seg in &segments {
        let plain = !seg.is_empty()
            && seg
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !plain {
            return Err(format!(
                "each part of a path is made of small letters, digits, `-` and `_`: `{seg}` is not"
            ));
        }
    }
    if RESERVED.contains(&segments[0]) {
        return Err(format!(
            "`/{}` is the server's own (so are {})",
            segments[0],
            RESERVED
                .iter()
                .filter(|r| **r != segments[0])
                .map(|r| format!("`/{r}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(last) = segments.last().filter(|s| OWN.contains(s)) {
        return Err(format!(
            "a path does not end with `{last}`: that is what an endpoint answers under its own path"
        ));
    }
    Ok(())
}

/// `/orders/{id}/lines`: a path of plain words and of inputs, the first a
/// word: what begins with anything would take the server's own places.
pub fn route_path_ok(r: &Route) -> Result<(), String> {
    let Some(rest) = r.path.strip_prefix('/') else {
        return Err("a path begins with `/`: \"/orders/{id}\"".into());
    };
    // The front page: the server has none of its own.
    if rest.is_empty() {
        return Ok(());
    }
    if rest.starts_with('{') {
        return Err("a path begins with a word, not with an input: \"/orders/{id}\"".into());
    }
    let mut words = String::new();
    for seg in rest.split('/') {
        if let Some(name) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let named =
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !named {
                return Err(format!(
                    "`{seg}` is not the name of an input: a part of a path is a word, or one whole input, `{{id}}`"
                ));
            }
        } else if seg.contains(['{', '}']) {
            return Err(format!(
                "a part of a path is a word, or one whole input, `{{id}}`: `{seg}` is both"
            ));
        } else {
            words.push('/');
            words.push_str(seg);
        }
    }
    let first = words[1..].split('/').next().unwrap_or("");
    if ANSWERED.contains(&first) {
        return Err(format!(
            "`/{first}` is the server's own: give the route another path (`/app/{first}`)"
        ));
    }
    // A route may stand for a file: `/app.js`, `/robots.txt`.
    if let Some(seg) = words[1..]
        .split('/')
        .find(|s| s.starts_with('.') || s.ends_with('.') || s.contains(".."))
    {
        return Err(format!(
            "each part of a path is made of small letters, digits, `-`, `_` and, inside it, `.`: `{seg}` is not"
        ));
    }
    match path_ok(&words.replace('.', "-")) {
        // What an endpoint answers under its own path is free here.
        Err(m) if m.contains("does not end with `") && !m.contains("`/`") => Ok(()),
        other => other,
    }
}

/// `/oauth/callback`: where a person comes back to from a sign-in. Services
/// keep such a path letter by letter, so it may have capitals and dots.
pub fn back_ok(path: &str) -> Result<(), String> {
    if let Some((_, rest)) = path.split_once("://") {
        let own = rest.find('/').map_or("/oauth/callback", |at| &rest[at..]);
        return Err(format!(
            "people come back to the address of the server, which `LEASH_PUBLIC_URL` says where it has a name: write the path alone, `redirect: \"{own}\"`"
        ));
    }
    let Some(rest) = path.strip_prefix('/').filter(|r| !r.is_empty()) else {
        return Err("it is a path at the server's address: `redirect: \"/oauth/callback\"`".into());
    };
    let segs: Vec<&str> = rest.split('/').collect();
    let plain = |s: &&str| {
        let of = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        !s.is_empty() && !s.starts_with('.') && !s.ends_with('.') && s.chars().all(of)
    };
    if let Some(s) = segs.iter().find(|s| !plain(s)) {
        return Err(format!(
            "each part of a path is made of letters, digits, `-`, `_` and, inside it, `.`: `{s}` is not"
        ));
    }
    let first = segs[0].to_ascii_lowercase();
    let taken = [&RESERVED[..], &ANSWERED].concat();
    if taken.contains(&first.as_str()) || matches!(first.as_str(), "accounts" | "connect") {
        return Err(format!(
            "`/{first}` is the server's own: `redirect: \"/oauth/callback\"` is not"
        ));
    }
    match segs.last().filter(|s| OWN.contains(s)) {
        Some(last) => Err(format!(
            "a path does not end with `{last}`: that is what an endpoint answers under its own path"
        )),
        None => Ok(()),
    }
}

/// The path of every door of a program: endpoints, routes and webhooks.
pub fn doors(file: &File) -> impl Iterator<Item = &str> {
    let exposed = all(file).into_iter().map(|(_, e)| e.path.as_str());
    let routed = routes(file).into_iter().map(|(_, r)| r.path.as_str());
    let hooks = file.webhooks.iter().map(|h| h.path.as_str());
    exposed.chain(routed).chain(hooks)
}

/// Every route of a program, with the workflow it begins.
pub fn routes(file: &File) -> Vec<(&Workflow, &Route)> {
    file.workflows
        .iter()
        .flat_map(|w| w.body.routes.iter().map(move |r| (w, r)))
        .collect()
}

/// A route a path is one of, the workflow it begins, and what the path gives
/// its inputs.
pub type Routed<'f> = (&'f Workflow, &'f Route, Vec<(&'f str, String)>);

/// The routes a path is one of, the most precise first, each with what the
/// path gives its inputs.
pub fn routed<'f>(file: &'f File, path: &str) -> Vec<Routed<'f>> {
    let asked: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut found: Vec<_> = routes(file)
        .into_iter()
        .filter_map(|(w, r)| {
            let parts: Vec<(&str, bool)> = r.parts().collect();
            if parts.len() != asked.len() {
                return None;
            }
            let mut given = vec![];
            for ((part, input), seg) in parts.iter().zip(&asked) {
                if *input {
                    given.push((*part, unwritten(seg, false)));
                } else if part != seg {
                    return None;
                }
            }
            Some((w, r, given))
        })
        .collect();
    // `/orders/new` before `/orders/{id}`: a word before an input, from the
    // left.
    found.sort_by_key(|(_, r, _)| r.parts().map(|(_, input)| input).collect::<Vec<_>>());
    found
}

/// A piece of an address as it was meant: `%20` is a space, and so is `+` in
/// a query or a form.
pub fn unwritten(text: &str, plus: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'+' if plus => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(a), Some(b)) => {
                    out.push((a * 16 + b) as u8);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// The fields of a query, or of a form a browser sends.
pub fn fields(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (unwritten(k, true), unwritten(v, true))
        })
        .collect()
}

/// Why a word is no method of a request to a service, if it is none.
pub fn no_method(word: &str) -> Option<&'static str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    match word.to_ascii_uppercase().as_str() {
        "CONNECT" | "TRACE" => {
            Some("is a word between a client and a proxy, and no request to a service")
        }
        m if m.is_empty() || !m.chars().all(plain) => Some(
            "is no method of a request: one word, as in \"PROPFIND\", or one input that says it, `\"{verb}\"`",
        ),
        _ => None,
    }
}

/// Whether a value of this type can be written in an address: one word or
/// number, not a record nor a list.
pub fn in_an_address(ty: &Type, file: &File) -> bool {
    match file.solid(ty) {
        Type::Text
        | Type::Int
        | Type::Number
        | Type::Bool
        | Type::Url
        | Type::Money
        | Type::Duration => true,
        Type::Named(n) => file
            .type_decl(n)
            .is_some_and(|t| !t.choices.is_empty() && t.fields.is_empty()),
        _ => false,
    }
}

/// A value from the text of an address or of a form.
pub fn from_text(text: &str, ty: &Type, file: &File) -> Result<Value, String> {
    if let Type::Optional(inner) = ty {
        return match text.is_empty() {
            true => Ok(Value::Null),
            false => from_text(text, inner, file),
        };
    }
    let number = || {
        serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_number)
    };
    Ok(match file.solid(ty) {
        Type::Text | Type::Url | Type::Money | Type::Duration => json!(text),
        Type::Int => text
            .trim()
            .parse::<i64>()
            .map(|n| json!(n))
            .map_err(|_| format!("`{text}` is not a whole number"))?,
        Type::Number => number().ok_or_else(|| format!("`{text}` is not a number"))?,
        // What a box that is ticked sends is `on`.
        Type::Bool => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => json!(true),
            "false" | "no" | "off" | "0" | "" => json!(false),
            _ => return Err(format!("`{text}` is neither yes nor no")),
        },
        Type::Named(n)
            if file
                .type_decl(n)
                .is_some_and(|t| t.fields.is_empty() && !t.choices.is_empty()) =>
        {
            json!(text)
        }
        _ => serde_json::from_str(text)
            .map_err(|_| format!("`{text}` is not {}", crate::expr::type_name(ty)))?,
    })
}

/// The field of a query or of a form, as its type: a list is every field of
/// that name (several boxes ticked). None when it is not there.
fn field_of(
    all: &[(String, String)],
    name: &str,
    ty: &Type,
    file: &File,
) -> Result<Option<Value>, String> {
    let mut its = all.iter().filter(|(n, _)| n == name).map(|(_, t)| t);
    let v = match file.solid(ty) {
        Type::List(inner) => its
            .map(|t| from_text(t, inner, file))
            .collect::<Result<Vec<_>, _>>()
            .map(|v| (!v.is_empty()).then(|| Value::Array(v))),
        _ => its.next().map(|t| from_text(t, ty, file)).transpose(),
    };
    v.map_err(|m| format!("`{name}`: {m}"))
}

/// Whether it may be the name of a header.
pub fn header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `session_id`: what a cookie can be called (RFC 6265).
pub fn cookie_name(name: &str) -> bool {
    let ok = |b: u8| b.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={}".contains(&b);
    !name.is_empty() && name.bytes().all(ok)
}

/// What a cookie can hold: no space, and none of the signs that end it.
pub fn cookie_value(text: &str) -> bool {
    let ok = |b: u8| b.is_ascii_graphic() && !b"\",;\\".contains(&b);
    text.bytes().all(ok)
}

/// Whether a header is where a caller shows who they are.
pub fn holds_a_key(name: &str) -> bool {
    ["authorization", "proxy-authorization", "cookie"]
        .iter()
        .any(|k| name.eq_ignore_ascii_case(k))
}

/// The inputs a request to a route gives: those in its headers and its path, then those of
/// its query, then those of its body (a JSON object, or a form), or its whole
/// body as one input.
pub fn route_inputs(
    file: &File,
    wf: &Workflow,
    r: &Route,
    path: &[(&str, String)],
    query: &str,
    headers: &HashMap<String, String>,
    raw: &[u8],
) -> Result<Value, String> {
    let mut given = said_of(file, wf, r, path, query, headers, raw)?;
    // What a request says nothing of is none, where the input may be.
    for p in caller_inputs(file, wf, &r.door) {
        if matches!(p.ty, Type::Optional(_)) && p.default.is_none() && given.get(&p.name).is_none()
        {
            given[p.name.as_str()] = Value::Null;
        }
    }
    Ok(given)
}

fn said_of(
    file: &File,
    wf: &Workflow,
    r: &Route,
    path: &[(&str, String)],
    query: &str,
    headers: &HashMap<String, String>,
    raw: &[u8],
) -> Result<Value, String> {
    let mine = caller_inputs(file, wf, &r.door);
    let mut out = Map::new();
    // Read from a header, an input is read from nowhere else.
    for (name, header) in &r.headers {
        let Some(p) = mine.iter().find(|p| p.name == *name) else {
            continue;
        };
        match headers.get(&header.to_ascii_lowercase()) {
            Some(text) => {
                let v = from_text(text.trim(), &p.ty, file)
                    .map_err(|m| format!("the header `{header}`: {m}"))?;
                out.insert(name.clone(), v);
            }
            None if p.default.is_some() || matches!(p.ty, Type::Optional(_)) => {}
            None => return Err(format!("the header `{header}` is missing")),
        }
    }
    let from_header = |name: &str| r.headers.iter().any(|(n, _)| n == name);
    let input = |name: &str| mine.iter().find(|p| p.name == name && !from_header(name));
    let kind = headers.get("content-type").map_or("", String::as_str);
    for (name, text) in path {
        if let Some(p) = input(name) {
            let v = from_text(text, &p.ty, file).map_err(|m| format!("`{name}`: {m}"))?;
            out.insert(p.name.clone(), v);
        }
    }
    // Those of a query and of a form. A link gets names added to it on its
    // way, and a form has buttons: one that is no input is passed over.
    let take = |all: Vec<(String, String)>, out: &mut Map<String, Value>| -> Result<(), String> {
        let mut had: Vec<&str> = vec![];
        for (name, text) in &all {
            let Some(p) = input(name).filter(|p| r.body.as_deref() != Some(p.name.as_str())) else {
                continue;
            };
            if had.contains(&name.as_str()) || out.contains_key(name) {
                continue;
            }
            had.push(name);
            // A field left empty of an input that has a value of its own.
            if text.is_empty() && p.default.is_some() && !matches!(file.solid(&p.ty), Type::Text) {
                continue;
            }
            if let Some(v) = field_of(&all, name, &p.ty, file)? {
                out.insert(name.clone(), v);
            }
        }
        Ok(())
    };
    take(fields(query), &mut out)?;
    if matches!(r.method.as_str(), "get" | "delete") {
        return Ok(Value::Object(out));
    }
    // A form in parts, as a page's script sends one (`new FormData(form)`)
    // and a form that holds a file does.
    let parts = crate::form::read(kind, raw)?;
    let form = parts.is_some()
        || kind.split(';').next().is_some_and(|k| {
            k.trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        });
    // JSON is JSON whatever it is called: `curl -d '{...}'` says a form.
    let form = form && !serde_json::from_slice::<Value>(raw).is_ok_and(|v| v.is_object());
    let text = || std::str::from_utf8(raw).map_err(|_| "the body is not text in UTF-8".to_string());
    let filled = || match &parts {
        Some(all) => Ok(all.clone()),
        None => text().map(fields),
    };
    if let Some(p) = r.body.as_deref().and_then(input) {
        let v = match file.solid(&p.ty) {
            Type::Text => json!(text()?),
            // A form as one value: each field of a record as its type, or
            // every one as a text, of a `Json`.
            solid if form => {
                let all = filled()?;
                let decl = match solid {
                    Type::Named(n) => file.type_decl(n),
                    _ => None,
                };
                let mut m = Map::new();
                match decl {
                    // A body that says nothing of what it is goes by the
                    // name of a form.
                    Some(d)
                        if !all.is_empty()
                            && !all
                                .iter()
                                .any(|(k, _)| d.fields.iter().any(|(n, _)| *n == *k)) =>
                    {
                        let fields: Vec<String> =
                            d.fields.iter().map(|(n, _)| format!("`{n}`")).collect();
                        return Err(format!("the body is read as a form (its `content-type` is `{kind}`), and has none of the fields {}. JSON is sent as `application/json`", fields.join(", ")));
                    }
                    Some(d) => {
                        for (name, ty) in &d.fields {
                            if let Some(v) = field_of(&all, name, ty, file)? {
                                m.insert(name.clone(), v);
                            }
                        }
                    }
                    None => m.extend(all.into_iter().map(|(k, v)| (k, json!(v)))),
                }
                Value::Object(m)
            }
            _ => {
                let v: Value =
                    serde_json::from_slice(raw).map_err(|_| "the body is not JSON".to_string())?;
                // What a service sends holds more than what is read of it.
                crate::expr::conform_answer(&v, &p.ty, file)
                    .map_err(|m| format!("the body: {m}"))?
            }
        };
        out.insert(p.name.clone(), v);
        return Ok(Value::Object(out));
    }
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Object(out));
    }
    if form {
        take(filled()?, &mut out)?;
        return Ok(Value::Object(out));
    }
    let Ok(Value::Object(body)) = serde_json::from_slice(raw) else {
        return Err("the body is a JSON object, one entry per input, or a form".to_string());
    };
    for (k, v) in body {
        if path.iter().any(|(n, _)| *n == k) {
            return Err(format!("`{k}` is said in the address, not in the body"));
        }
        // As in a form: a service sends more than what is read of it.
        if input(&k).is_none() {
            continue;
        }
        out.insert(k, v);
    }
    Ok(Value::Object(out))
}

/// The type of an answer whose status the program says: `HttpReply`.
pub const REPLY: &str = "HttpReply";

/// Whether a tool answers with the whole of what the service sent back.
pub fn gives_reply(out: Option<&Type>) -> bool {
    matches!(out, Some(Type::Named(n)) if n == REPLY)
}

/// The headers of a run's own answer that its caller is sent: those that say
/// something of what is answered. The rest are the server's to write.
const SENT_ON: [&str; 9] = [
    "etag",
    "last-modified",
    "content-disposition",
    "content-language",
    "link",
    "retry-after",
    "allow",
    "expires",
    "vary",
];

pub fn sent_on(headers: &Value) -> Vec<(&'static str, String)> {
    let all = headers.as_object().into_iter().flatten();
    all.filter_map(|(name, v)| {
        let low = name.to_ascii_lowercase();
        let name = SENT_ON.into_iter().find(|n| *n == low)?;
        let v = v.as_str()?;
        let plain = v.len() <= 4096 && v.chars().all(|c| c == ' ' || c.is_ascii_graphic());
        plain.then(|| (name, v.to_string()))
    })
    .collect()
}

/// The type a route's workflow may return, put in a program that has a route,
/// and what a tool of an `api` may answer with (`-> HttpReply`).
pub fn derive_types(file: &mut File) -> Vec<String> {
    let whole = |t: &crate::ast::ApiTool| gives_reply(t.output.as_ref());
    let asked = file
        .tools
        .iter()
        .flat_map(|e| e.apis.iter().chain(&e.contracts))
        .any(whole);
    if routes(file).is_empty() && !asked {
        return vec![];
    }
    if routes(file).iter().any(|(_, r)| !r.scripts.is_empty()) {
        for w in &mut file.workflows {
            w.body.exposes.iter_mut().for_each(|e| e.from_pages = true);
            w.body
                .routes
                .iter_mut()
                .for_each(|r| r.door.from_pages = true);
        }
    }
    match file.types.iter().find(|t| t.name == REPLY) {
        Some(t) if t.line == 0 => return vec![],
        Some(t) => {
            return vec![format!(
                "line {}: `{REPLY}` is the type of an answer with its status (what a `route` sends, what a tool `-> HttpReply` got), and this program has a type of that name: choose another",
                t.line
            )]
        }
        None => {}
    }
    let field = |n: &str, t: Type| (n.to_string(), t);
    let doc = |n: &str, d: &str| (n.to_string(), d.to_string());
    file.types.push(TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: REPLY.to_string(),
        params: vec![],
        labels: vec![],
        origin: None,
        fields: vec![
            field("status", Type::Int),
            field("body", Type::Text),
            field("file", Type::Optional(Box::new(Type::File))),
            field("location", Type::Optional(Box::new(Type::Text))),
            field("type", Type::Optional(Box::new(Type::Text))),
            field(
                "headers",
                Type::Optional(Box::new(Type::Map(Box::new(Type::Text)))),
            ),
        ],
        docs: vec![
            doc("status", "the status of the answer: 200, 303, 404..."),
            doc("body", "what is sent, as the route's `reply` says"),
            doc(
                "file",
                "what was sent where it is no text (a picture, a PDF), kept under `out/files/`: its `body` is then empty",
            ),
            doc(
                "location",
                "where a browser goes next, with a status of 301 to 308",
            ),
            doc(
                "type",
                "what `body` is, where `reply` does not say it: \"text/xml\", \"text/csv\"",
            ),
            doc(
                "headers",
                "the headers of an answer, each under its name in small letters: `r.headers?.get(\"etag\")`",
            ),
        ],
        choices: vec![],
        untrusted: vec![],
        variants: vec![],
        line: 0,
    });
    vec![]
}

/// Every endpoint of a program, with the workflow it opens on.
pub fn all(file: &File) -> Vec<(&Workflow, &Expose)> {
    file.workflows
        .iter()
        .flat_map(|w| w.body.exposes.iter().map(move |e| (w, e)))
        .collect()
}

/// Whether a program can be reached by others than its operator: a workflow
/// is exposed, or another service calls it.
pub fn has_door(file: &File) -> bool {
    file.webhooks.iter().any(|h| h.heard.is_none())
        || file
            .workflows
            .iter()
            .any(|w| !w.body.exposes.is_empty() || !w.body.routes.is_empty())
}

/// The endpoint a request's path is for, and what follows its own path.
pub fn find<'f, 'p>(
    file: &'f File,
    path: &'p str,
) -> Option<(&'f Workflow, &'f Expose, Vec<&'p str>)> {
    let path = path.trim_end_matches('/');
    all(file).into_iter().find_map(|(w, e)| {
        let rest = path.strip_prefix(e.path.as_str())?;
        if !rest.is_empty() && !rest.starts_with('/') {
            return None;
        }
        let rest: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        Some((w, e, rest))
    })
}

/// The inputs a caller gives: those of the workflow that hold no agent, and
/// that are not read from what the caller signed in with. Who works is the
/// program's to say, not a stranger's; who asks, the sign-in's.
pub fn caller_inputs<'f>(file: &'f File, wf: &'f Workflow, e: &Expose) -> Vec<&'f Param> {
    wf.params
        .iter()
        .filter(|p| !crate::expr::holds_agent(&p.ty, file) && !e.knows(&p.name))
        .collect()
}

/// A default that is written as it is: one that is worked out (`today()`) is
/// not known before a run begins.
fn written(e: &Expr) -> Option<Value> {
    match e {
        Expr::Lit(v) => Some(v.clone()),
        Expr::Str(parts) => parts
            .iter()
            .map(|p| match p {
                Part::Lit(t) => Some(t.as_str()),
                Part::Expr(_) => None,
            })
            .collect::<Option<String>>()
            .map(Value::String),
        Expr::List(all) => all
            .iter()
            .map(written)
            .collect::<Option<Vec<_>>>()
            .map(Value::Array),
        Expr::Call(of, how, _) if how == crate::span::WRITTEN => written(of),
        Expr::Neg(x) => match written(x)? {
            Value::Number(n) => n.as_i64().map(|n| json!(-n)),
            _ => None,
        },
        _ => None,
    }
}

/// What a workflow at an address is said to do, wherever it is listed for
/// those who call it: its `describe:`, or the `///` lines above it, or its
/// `label:`.
pub fn described(w: &Workflow, e: &Expose) -> Option<String> {
    e.describe
        .clone()
        .or_else(|| w.doc.clone())
        .or_else(|| w.body.label.clone())
}

pub fn inputs_schema(file: &File, wf: &Workflow, e: &Expose) -> Value {
    let mine = caller_inputs(file, wf, e);
    let props: Map<String, Value> = mine
        .iter()
        .map(|p| {
            let mut s = crate::expr::schema_sent(&p.ty, file);
            if let Some(d) = &p.doc {
                crate::expr::describe(&mut s, d);
            }
            let default = p.default.as_ref().and_then(written);
            if let (Some(v), Some(o)) = (default, s.as_object_mut()) {
                o.insert("default".into(), v);
            }
            (p.name.clone(), s)
        })
        .collect();
    let required: Vec<&String> = mine
        .iter()
        .filter(|p| p.default.is_none())
        .map(|p| &p.name)
        .collect();
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// How long a caller that asks to wait is kept, at most.
pub fn wait_ms(e: &Expose) -> u64 {
    e.wait
        .as_deref()
        .and_then(crate::expr::duration_ms)
        .unwrap_or(30_000) as u64
}

/// The card: everything a caller needs to use the endpoint, and nothing of
/// how the workflow behind it is written.
pub fn card(file: &File, wf: &Workflow, e: &Expose, plan: &str) -> Value {
    let p = &e.at();
    let mut card = json!({
        "contract": CONTRACT,
        "name": e.name(),
        "path": p,
        "title": wf.body.label,
        "describe": described(wf, e),
        "plan": plan,
        "auth": if e.open { "none" } else { "bearer" },
        "input": inputs_schema(file, wf, e),
        "output": crate::expr::schema_given(&wf.out_type, file),
        "limit": e.limit.as_ref().map(|(n, per)| json!({"requests": n, "per": per})),
        "wait_ms": wait_ms(e),
        "calls": {
            "start":   {"method": "POST", "path": p},
            "run":     {"method": "GET",  "path": format!("{p}/runs/{{id}}")},
            "events":  {"method": "GET",  "path": format!("{p}/runs/{{id}}/events")},
            "file":    {"method": "GET",  "path": format!("{p}/runs/{{id}}/files/{{name}}")},
            "answer":  {"method": "POST", "path": format!("{p}/runs/{{id}}/answers")},
            "cancel":  {"method": "POST", "path": format!("{p}/runs/{{id}}/cancel")},
            "pass":    {"method": "POST", "path": format!("{p}/runs/{{id}}/pass")},
            "socket":  {"method": "GET",  "path": format!("{p}/socket")},
            "openapi": {"method": "GET",  "path": format!("{p}/openapi.json")},
        },
    });
    // (Its `metadata` is for whoever runs the server, and is not told here.)
    let marks = crate::marks::of(file, wf);
    for k in ["version", "tags"] {
        if !marks[k].is_null() {
            card[k] = marks[k].clone();
        }
    }
    if !e.streams.is_empty() {
        card["streams"] = json!(e.streams);
    }
    if let Some(s) = &e.signed_in {
        card["sign_in"] = json!({"issuer": s.issuer.now(), "audience": s.audience.now()});
    }
    if e.a2a {
        card["calls"]["a2a"] = json!({"method": "POST", "path": format!("{p}/a2a"),
            "card": format!("{p}/{}", crate::a2a::CARD)});
    }
    if e.ag_ui {
        card["calls"]["ag_ui"] =
            json!({"method": "POST", "path": p, "accept": "text/event-stream"});
    }
    if e.page {
        card["calls"]["page"] = json!({"method": "GET", "path": p, "accept": "text/html"});
    }
    if e.chat {
        card["chat"] = crate::ag_ui::Hears::of(file, wf, e).card();
        let o = &e.opens;
        for (k, v) in [("hello", &o.hello), ("placeholder", &o.placeholder)] {
            if let Some(v) = v {
                card["chat"][k] = json!(v);
            }
        }
        if !o.ideas.is_empty() {
            card["chat"]["try"] = json!(o.ideas);
        }
    }
    if e.mcp {
        card["calls"]["mcp"] =
            json!({"method": "POST", "path": crate::mcp::PATH, "tool": e.name()});
    }
    card
}

/// The shape of a run as its caller sees it, as a JSON Schema.
pub fn run_schema(output: Value) -> Value {
    json!({
        "type": "object",
        "required": ["id", "state"],
        "properties": {
            "id": {"type": "string"},
            "state": {"type": "string", "enum": ["running", "waiting", "done", "failed", "cancelled"]},
            "result": output,
            "error": {"type": "string", "description": "Why the run failed"},
            "why": {"type": "string", "description": "The same in the program's own words, where the check that failed has some: for a person to read"},
            "cancelled": {"type": "object", "description": "Who stopped the run, and why", "properties": {
                "by": {"type": "string"}, "reason": {"type": "string"}}},
            "cancelling": {"type": "boolean", "description": "Told to stop, and not stopped yet: it stops before its next step"},
            "asks": {"type": "array", "description": "What the run asks of its caller", "items": {
                "type": "object", "required": ["ask", "message", "choices"],
                "properties": {
                    "ask": {"type": "string"},
                    "n": {"type": "integer", "description": "Which asking of the question this is: a question asked again (an answer it refused, a loop) counts up"},
                    "message": {"type": "string"},
                    "choices": {"type": "array", "items": {"type": "string"}},
                    "context": {},
                    "schema": {"type": "object", "description": "The form of the `value` that answers it, as a JSON Schema"},
                }}},
            "said": {"type": "array", "items": {"type": "string"}},
            "shown": {"description": "What the run says of itself now, in place of what it said before"},
            "files": {"type": "array", "description": "The files among these: each is fetched at its `href`, with the same key. The result says the `href` where it says the file", "items": {
                "type": "object", "required": ["name", "href"], "properties": {
                    "name": {"type": "string"},
                    "href": {"type": "string"},
                }}},
            "usage": {"type": "object", "properties": {
                "model_turns": {"type": "integer"},
                "input_tokens": {"type": "integer"},
                "output_tokens": {"type": "integer"},
            }},
        },
    })
}

/// Where the place its callers sign in at says what it is, if they do.
pub fn signs_in_at(e: &Expose) -> Option<String> {
    let issuer = e.signed_in.as_ref()?.issuer.now()?;
    Some(crate::signed::described_at(&issuer)[0].clone())
}

/// The inputs of a run that are read from what its caller signed in with.
/// `Err`: that says nothing of one the workflow needs, or no such thing.
pub fn known_inputs(file: &File, wf: &Workflow, e: &Expose) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let (Some(s), Some(who)) = (&e.signed_in, &e.who) else {
        return Ok(out);
    };
    for (name, claim) in &s.claims {
        let Some(p) = wf.params.iter().find(|p| p.name == *name) else {
            continue;
        };
        if claim == crate::ast::SignedIn::BEARER {
            let v = match (&who.bearer, &p.default) {
                (Some(t), _) => json!(t.0),
                (None, Some(_)) => continue,
                (None, None) if matches!(p.ty, Type::Optional(_)) => Value::Null,
                _ => {
                    return Err(
                        "this needs the token of your sign-in, and a session has none".into(),
                    )
                }
            };
            out.insert(name.clone(), v);
            continue;
        }
        let list = matches!(file.solid(&p.ty), Type::List(_));
        let v = crate::signed::given(crate::signed::claim(&who.claims, claim), list);
        if v.is_null() {
            match (&p.ty, &p.default) {
                (_, Some(_)) => {}
                (Type::Optional(_), None) => {
                    out.insert(name.clone(), Value::Null);
                }
                _ => return Err(format!("your sign-in says no `{claim}`, which this needs")),
            }
            continue;
        }
        // A list is no text, and what holds fields is no value here.
        let v = match v {
            Value::Array(_) if !list => Err(()),
            Value::Object(_) => Err(()),
            v => crate::expr::conform_answer(&v, &p.ty, file).map_err(|_| ()),
        };
        out.insert(
            name.clone(),
            v.map_err(|()| {
                format!(
                    "the `{claim}` of your sign-in is not {}, which this needs",
                    crate::expr::type_name(p.ty.solid())
                )
            })?,
        );
    }
    Ok(out)
}

/// The endpoint as an OpenAPI 3.1 document, for the tools that read one.
pub fn openapi(file: &File, wf: &Workflow, e: &Expose, plan: &str) -> Value {
    let p = &e.path;
    let name = e.name();
    let error = json!({"description": "Refused", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Error"}}}});
    let run = json!({"description": "The run, as its caller sees it", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Run"}}}});
    let id = json!({"name": "id", "in": "path", "required": true, "schema": {"type": "string"}});
    let wait = json!({"name": "wait", "in": "query", "required": false,
        "description": "Seconds to hold the answer until the run is done, failed or asks something",
        "schema": {"type": "integer", "minimum": 0}});
    let security = if e.open {
        json!([])
    } else {
        json!([{"token": []}])
    };
    let marks = crate::marks::of(file, wf);
    let version = match marks["version"].as_str() {
        Some(v) => v.to_string(),
        None => plan.chars().take(12).collect(),
    };
    let title = wf.body.label.as_ref().unwrap_or(&name);
    let mut doc = json!({
        "openapi": "3.1.0",
        "info": {
            "title": title,
            "version": version,
            "description": described(wf, e).unwrap_or_default(),
            "x-leash-contract": CONTRACT,
        },
        "paths": {
            p.as_str(): {
                "get": {"operationId": format!("{name}_card"), "summary": "What the endpoint takes and answers",
                    "responses": {"200": {"description": "The card", "content": {"application/json": {"schema": {"type": "object"}}}}}},
                "post": {"operationId": format!("{name}_start"), "summary": "Begin a run",
                    "parameters": [wait.clone(),
                        {"name": "Idempotency-Key", "in": "header", "required": false, "schema": {"type": "string"},
                         "description": "Asked twice under one key, a run is begun once"}],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {
                        "type": "object", "properties": {"inputs": {"$ref": "#/components/schemas/Inputs"}}}}}},
                    "description": "With `Accept: text/event-stream` the answer is the run as it happens, the first event `started`",
                    "responses": {"201": run.clone(), "200": run.clone(), "400": error.clone(), "401": error.clone(),
                        "403": error.clone(), "409": error.clone(), "429": error.clone()}},
            },
            format!("{p}/runs/{{id}}"): {
                "get": {"operationId": format!("{name}_run"), "summary": "Where a run stands",
                    "parameters": [id.clone(), wait.clone()],
                    "responses": {"200": run.clone(), "401": error.clone(), "404": error.clone()}},
                "delete": {"operationId": format!("{name}_cancel_delete"), "summary": "Stop a run (the same as its `cancel`)",
                    "parameters": [id.clone(), wait.clone()],
                    "responses": {"200": run.clone(), "202": run.clone(), "401": error.clone(), "404": error.clone(), "409": error.clone()}},
            },
            format!("{p}/runs/{{id}}/cancel"): {
                "post": {"operationId": format!("{name}_cancel"), "summary": "Stop a run: nothing more is done in it",
                    "parameters": [id.clone(), wait.clone()],
                    "requestBody": {"required": false, "content": {"application/json": {"schema": {
                        "type": "object", "properties": {"reason": {"type": "string"}}}}}},
                    "responses": {"200": run.clone(), "202": run.clone(), "401": error.clone(), "404": error.clone(), "409": error.clone()}},
            },
            format!("{p}/runs/{{id}}/pass"): {
                "post": {"operationId": format!("{name}_pass"), "summary": "A key to look at this run alone, for a few minutes: `?pass=` on its address, its events and its files",
                    "parameters": [id.clone()],
                    "requestBody": {"required": false, "content": {"application/json": {"schema": {
                        "type": "object", "properties": {"minutes": {"type": "integer", "minimum": 1, "maximum": crate::pass::MOST, "default": crate::pass::MINUTES}}}}}},
                    "responses": {"201": {"description": "The pass, and until when it is good", "content": {"application/json": {"schema": {
                        "type": "object", "properties": {"pass": {"type": "string"}, "until": {"type": "string"}, "events": {"type": "string"}}}}}},
                        "400": error.clone(), "401": error.clone(), "404": error.clone()}},
            },
            format!("{p}/runs/{{id}}/events"): {
                "get": {"operationId": format!("{name}_events"), "summary": "The run as it happens",
                    "parameters": [id.clone(), {"name": "Last-Event-ID", "in": "header", "required": false, "schema": {"type": "integer"},
                        "description": "The last event a reader had: the feed goes on from there"}],
                    "responses": {"200": {"description": "Server-sent events, each a JSON object whose `type` is its kind", "content": {"text/event-stream": {"schema": {"type": "string"}}}},
                        "401": error.clone(), "404": error.clone()}},
            },
            format!("{p}/runs/{{id}}/answers"): {
                "post": {"operationId": format!("{name}_answer"), "summary": "Answer what the run asked of its caller",
                    "parameters": [id],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {
                        "type": "object", "required": ["ask", "answer"], "properties": {
                            "ask": {"type": "string"}, "answer": {"type": "string"}, "value": {},
                            "edits": {"type": "object"},
                            "n": {"type": "integer", "description": "The asking this answers, as `asks` lists it: an answer for another is refused (409)"}}}}}},
                    "responses": {"200": {"description": "Recorded", "content": {"application/json": {"schema": {"type": "object"}}}},
                        "400": error.clone(), "401": error.clone(), "404": error.clone(), "409": error}},
            },
        },
        "components": {
            "schemas": {
                "Inputs": inputs_schema(file, wf, e),
                "Run": run_schema(crate::expr::schema(&wf.out_type, file)),
                "Error": {"type": "object", "required": ["error"], "properties": {"error": {"type": "string"}}},
            },
        },
        "security": security,
    });
    let marked = |d: &Option<String>| d.as_ref().is_some_and(|d| crate::doc::going(d).is_some());
    if marked(&wf.doc) || marked(&e.describe) {
        doc["paths"][p.as_str()]["post"]["deprecated"] = json!(true);
    }
    if let Some(at) = signs_in_at(e) {
        doc["components"]["securitySchemes"] =
            json!({"token": {"type": "openIdConnect", "openIdConnectUrl": at}});
    } else if !e.open {
        doc["components"]["securitySchemes"] =
            json!({"token": {"type": "http", "scheme": "bearer"}});
    }
    doc
}

/// Whether a name is one that a signed-in person goes by here: who their
/// sign-in says they are, or what the program reads of it (`claims`). What it
/// says besides is not looked at: a nickname is whatever they made it.
fn goes_by(e: &Expose, who: &crate::signed::Person, name: &str) -> bool {
    let read = e.signed_in.iter().flat_map(|s| &s.claims);
    let mut read = read.map(|(_, at)| crate::signed::claim(&who.claims, at));
    who.subject == name
        || read.any(|v| match v {
            Value::String(s) => s == name,
            Value::Number(n) => n.to_string() == name,
            _ => false,
        })
}

/// What a caller is told of a sign-in that a run waits for (`connect`): where,
/// and what for; and the link, if it is for them to open. An application that
/// holds the endpoint's key shows it to whom it is for. A person who signed
/// in gets the one for their own account. Whoever else calls is told that it
/// waits: with the link they would have the agent act on an account of theirs
/// in another's name.
fn connect_told(e: &Expose, runs: &Path, id: &str, wait: &Value) -> Value {
    let c = &wait["connect"];
    let mut told = json!({"to": c["set"]});
    if !c["why"].is_null() {
        told["why"] = c["why"].clone();
    }
    let whose = c["for"].as_str().unwrap_or("");
    let theirs = match (&e.signed_in, &e.who) {
        _ if anybody(e) => false,
        (None, _) => true,
        (Some(_), who) => who.as_ref().is_some_and(|who| goes_by(e, who, whose)),
    };
    if theirs {
        told["for"] = json!(whose);
        // On a page, the browser says that it is them.
        let own = e.page && e.signed_in.is_some();
        if let Some(url) = crate::accounts::link_of(runs, id, wait, own) {
            told["url"] = json!(url);
        }
    }
    told
}

/// Where the runs of a journal are kept.
fn beside(journal: &str) -> &Path {
    Path::new(journal).parent().unwrap_or(Path::new("."))
}

/// One event of a run's journal as its caller is shown it, if it is.
pub fn caller_event(
    file: &File,
    workflow: &str,
    (e, runs): (&Expose, &Path),
    id: &str,
    ev: &Value,
) -> Option<Value> {
    let role = e.role.as_str();
    let d = &ev["data"];
    let step = || {
        ev["path"]
            .as_str()
            .and_then(|p| p.rsplit('/').next())
            .unwrap_or("")
            .to_string()
    };
    Some(match ev["kind"].as_str()? {
        "said" if d["name"].is_null() => json!({"type": "said", "text": d["text"]}),
        "run.shown" | "said" => {
            let mut v = json!({"shown": d["value"]});
            addressed(file, Some(workflow), e, id, &mut v);
            let mut shown = match d["name"].as_str() {
                Some(name) => json!({"type": "said", "name": name}),
                None => json!({"type": "shown"}),
            };
            shown["value"] = v["shown"].take();
            if v["files"].is_array() {
                shown["files"] = v["files"].take();
            }
            shown
        }
        "task.started" => json!({"type": "step", "step": step(), "state": "started"}),
        "task.done" => json!({"type": "step", "step": step(), "state": "done"}),
        "ask.waiting" => {
            let mine = d["roles"]
                .as_array()
                .is_some_and(|r| r.iter().any(|x| x == role));
            if mine {
                let mut v = json!({"asks": [{"context": d["context"]}]});
                addressed(file, Some(workflow), e, id, &mut v);
                let mut ask = json!({"type": "ask", "ask": d["id"], "asking": d["n"].as_u64().unwrap_or(0), "message": d["message"], "choices": d["choices"], "context": v["asks"][0]["context"]});
                if v["files"].is_array() {
                    ask["files"] = v["files"].take();
                }
                ask
            } else {
                json!({"type": "waiting"})
            }
        }
        "until.waiting" if d["connect"].is_object() => {
            let wait = json!({"addr": ev["addr"], "connect": d["connect"], "until": d["until"]});
            json!({"type": "waiting", "connect": connect_told(e, runs, id, &wait)})
        }
        "ask.answered" => json!({"type": "answered", "ask": d["id"]}),
        // What the run took unread goes with its result: "done" alone
        // would say more than was checked.
        "run.done" => {
            let mut done = json!({"type": "done", "result": d["output"]});
            addressed(file, Some(workflow), e, id, &mut done);
            if d["unchecked"].is_array() && !e.open {
                done["unchecked"] = d["unchecked"].clone();
            }
            done
        }
        "run.failed" => json!({"type": "failed", "error": to_caller(&d["reason"], anybody(e))}),
        "run.cancelled" => json!({"type": "cancelled", "by": d["by"], "reason": d["reason"]}),
        _ => return None,
    })
}

/// Whether it is no caller of the program's that reads: a door open to all, or
/// a pass, which is made to be handed to somebody who holds no key.
fn anybody(e: &Expose) -> bool {
    e.open || e.pass.is_some()
}

/// Why a run failed, as its caller reads it: where the program's services are
/// is on record for the people who follow the run, and is not the caller's to
/// know. Nor, where anybody may call, what a service answered: it speaks to
/// who holds its key (of their account, of what they sent).
fn to_caller(reason: &Value, anybody: bool) -> Value {
    let Some(text) = reason.as_str() else {
        return reason.clone();
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let scheme = rest[..at]
            .rfind(|c: char| !c.is_ascii_alphanumeric() && !"+-.".contains(c))
            .map_or(0, |i| {
                i + rest[i..].chars().next().map_or(1, char::len_utf8)
            });
        let end = rest[at..]
            .find(|c: char| c.is_whitespace() || "\"'`<>()|,;".contains(c))
            .map_or(rest.len(), |i| at + i);
        // `"https://"` alone, as a check writes it, says no place.
        let host = rest[at + 3..end].starts_with(|c: char| c.is_alphanumeric() || c == '[');
        if scheme == at || !host {
            out.push_str(&rest[..at + 3]);
            rest = &rest[at + 3..];
            continue;
        }
        out.push_str(&rest[..scheme]);
        out.push_str("(an address on record)");
        if anybody {
            // The engine's own words, and none of the service's.
            let down = rest[end..].starts_with(" could not be reached");
            out.push_str(match down {
                true => " could not be reached",
                false => " did not do what it was asked",
            });
            return json!(out);
        }
        // What ends the sentence is not the address's.
        let kept = rest[..end].trim_end_matches(['.', ':', '!', '?']).len();
        rest = &rest[kept..];
    }
    out.push_str(rest);
    json!(out)
}

/// The form of what answers a question, as a JSON Schema, for whoever draws
/// it: a record's fields, a number, one of a few words.
fn answer_schema(file: &File, context: &Value) -> Option<Value> {
    answer_type(file, context).map(|ty| crate::expr::schema_sent(&ty, file))
}

/// The type of what answers a question.
pub fn answer_type(file: &File, context: &Value) -> Option<Type> {
    let ty = crate::parser::parse_type(context["wants"].as_str()?).ok()?;
    let known = match ty.solid() {
        Type::Named(n) => file.type_decl(n).is_some(),
        _ => true,
    };
    known.then_some(ty)
}

/// A name as a piece of an address.
fn encoded(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Where a run stands, as its caller sees it: the files it gives by the
/// address each is fetched at. Their paths are this machine's own affair.
pub fn view(file: &File, journal: &str, id: &str, e: &Expose) -> Result<Value, String> {
    let (mut v, workflow) = as_it_stands(file, journal, id, e)?;
    addressed(file, workflow.as_deref(), e, id, &mut v);
    Ok(v)
}

/// The files a run gives its caller, by name, each with its path.
pub fn files(file: &File, journal: &str, id: &str, e: &Expose) -> Vec<(String, String)> {
    match as_it_stands(file, journal, id, e) {
        Ok((v, workflow)) => crate::sent::handed(file, workflow.as_deref(), &v, &e.files),
        Err(_) => vec![],
    }
}

/// Puts, in what a caller is told of a run (its `result`, its `asks`, what it
/// has `shown`), the address of each file it may have in place of its path.
fn addressed(file: &File, workflow: Option<&str>, e: &Expose, id: &str, v: &mut Value) {
    let files = crate::sent::handed(file, workflow, v, &e.files);
    if files.is_empty() {
        return;
    }
    // An assistant of this machine opens them where they are.
    let here = crate::sent::is_from_here();
    let mut said = vec![];
    for (name, path) in files {
        if here {
            said.push(json!({"name": name, "path": path}));
            continue;
        }
        let href = format!("{}/runs/{id}/files/{}", e.at(), encoded(&name));
        for k in ["result", "asks", "shown"] {
            if let Some(part) = v.get_mut(k) {
                *part = crate::sent::renamed(part, &path, &href);
            }
        }
        said.push(json!({"name": name, "href": href}));
    }
    v["files"] = said.into();
}

fn as_it_stands(
    file: &File,
    journal: &str,
    id: &str,
    e: &Expose,
) -> Result<(Value, Option<String>), String> {
    let role = e.role.as_str();
    let s = crate::status(journal)?;
    let state = match s["state"].as_str().unwrap_or("running") {
        "done" => "done",
        "failed" => "failed",
        "cancelled" => "cancelled",
        // One its owner paused waits on its own side, as a caller sees it.
        "waiting" | "paused" => "waiting",
        _ => "running",
    };
    let asks: Vec<Value> = s["pending"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["roles"].as_array().is_some_and(|r| r.iter().any(|x| x == role)))
        .map(|a| {
            let mut q = json!({"ask": a["id"], "n": a["n"].as_u64().unwrap_or(0), "message": a["message"], "choices": a["choices"], "context": a["context"]});
            if let Some(mut s) = answer_schema(file, &a["context"]) {
                // What it starts as, for a form that knows the word.
                if !a["context"]["draft"].is_null() {
                    s["default"] = a["context"]["draft"].clone();
                }
                q["schema"] = s;
            }
            q
        })
        .collect();
    let mut said: Vec<Value> = vec![];
    let (mut held_up, mut given) = (String::new(), vec![]);
    for l in std::fs::read_to_string(journal).unwrap_or_default().lines() {
        let Ok(e) = serde_json::from_str::<Value>(l) else {
            continue;
        };
        match e["kind"].as_str() {
            // Told under a name, it is for a program that follows the run.
            Some("said") if e["data"]["name"].is_null() => said.push(e["data"]["text"].clone()),
            Some("fail.given") => {
                let d = &e["data"];
                // Of a failure the program made itself: what a service of its
                // own answered is no matter of its caller's.
                let status = d["status"].as_u64().filter(|_| d["tool"].is_null());
                let words = d["reason"].as_str().unwrap_or("").to_string();
                given.push((words, status.filter(|s| (400..600).contains(s))));
            }
            Some("ensure.failed") => {
                held_up = e["data"]["ensure"].as_str().unwrap_or("").to_string();
            }
            _ => {}
        }
    }
    let mut v = json!({
        "id": id,
        "state": state,
        "asks": asks,
        "said": said,
        "usage": {
            "model_turns": s["cost"]["model_turns"],
            "input_tokens": s["cost"]["input_tokens"],
            "output_tokens": s["cost"]["output_tokens"],
        },
    });
    // Somebody is to sign in to a service for it to go on.
    let waits = s["waits_until"].as_array().into_iter().flatten();
    let connects: Vec<Value> = waits
        .filter(|w| w["connect"].is_object())
        .map(|w| connect_told(e, beside(journal), id, w))
        .collect();
    if !connects.is_empty() {
        v["connects"] = connects.into();
    }
    if state == "done" {
        v["result"] = s["output"].clone();
        // With the result, what "done" does not cover.
        // (It names steps and what they gave: not for anybody who passes.)
        if s["unchecked"].is_array() && !e.open {
            v["unchecked"] = s["unchecked"].clone();
        }
    }
    if state == "failed" {
        v["error"] = to_caller(&s["reason"], anybody(e));
        // The words the program has for it (`ensure … else "a depth from 1 to
        // 5"`), beside the check they are of: those are for a person.
        let reason = s["reason"].as_str().unwrap_or("");
        let own = given
            .into_iter()
            .rfind(|(w, _)| !w.is_empty() && reason.ends_with(w));
        let words = (!held_up.is_empty())
            .then(|| crate::steps::else_words(reason, &held_up))
            .flatten();
        // Or those of its `fail "…"`, with the status it gave.
        let (words, status) = match (words, own) {
            (None, Some((w, s))) => (Some(w), s),
            (words, _) => (words, None),
        };
        if let Some(status) = status {
            v["status"] = json!(status);
        }
        if let Some(words) = words {
            v["why"] = json!(words);
        }
    }
    if state == "cancelled" {
        v["cancelled"] = s["cancelled"].clone();
    }
    // What the run says of itself (`show`), for whoever asks how it stands.
    if !s["shown"].is_null() {
        v["shown"] = s["shown"].clone();
    }
    // Told to stop and not there yet: it stops before its next step.
    if s["cancelling"] == true {
        v["cancelling"] = json!(true);
    }
    Ok((v, s["workflow"].as_str().map(str::to_string)))
}

/// Two texts compared without saying, by the time it takes, where they differ.
pub fn same_token(a: &str, b: &str) -> bool {
    // Compared as digests, every byte of them: the time it takes says
    // nothing of where the two differ, nor of how long the token is.
    use sha2::{Digest, Sha256};
    let (a, b) = (Sha256::digest(a.as_bytes()), Sha256::digest(b.as_bytes()));
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// How many requests each caller has made lately, per endpoint.
#[derive(Default)]
pub struct Limiter {
    seen: HashMap<(String, String), VecDeque<Instant>>,
}

impl Limiter {
    /// Counts one request. Refused, it answers how many seconds until the
    /// caller may ask again.
    pub fn take(&mut self, e: &Expose, caller: &str) -> Result<(), u64> {
        let Some((n, per)) = &e.limit else {
            return Ok(());
        };
        let window = Duration::from_secs(match per.as_str() {
            "second" => 1,
            "minute" => 60,
            "hour" => 3600,
            _ => 86_400,
        });
        let now = Instant::now();
        // A table that only grew would be a way to fill the server's memory.
        if self.seen.len() > 50_000 {
            self.seen.retain(|_, times| {
                times
                    .back()
                    .is_some_and(|t| now.duration_since(*t) < window)
            });
        }
        let times = self
            .seen
            .entry((e.path.clone(), caller.to_string()))
            .or_default();
        while times
            .front()
            .is_some_and(|t| now.duration_since(*t) >= window)
        {
            times.pop_front();
        }
        if times.len() as i64 >= *n {
            let wait = times
                .front()
                .map(|t| window.saturating_sub(now.duration_since(*t)).as_secs() + 1)
                .unwrap_or(1);
            return Err(wait);
        }
        times.push_back(now);
        Ok(())
    }
}

// ---- the socket: RFC 6455, as much of it as a JSON conversation needs ----

/// SHA-1, which the WebSocket handshake asks for and nothing else here does.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ABC[(n >> 18) as usize & 63] as char);
        out.push(ABC[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ABC[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ABC[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// What the server answers a client's `Sec-WebSocket-Key` with.
pub fn accept_key(key: &str) -> String {
    let mut joined = key.trim().as_bytes().to_vec();
    joined.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64(&sha1(&joined))
}

/// One frame from the server: a text, a pong or a close. Never masked.
pub fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | opcode];
    match payload.len() {
        n if n < 126 => out.push(n as u8),
        n if n < 65_536 => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

/// A message read whole from a client.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    Text(String),
    Ping(Vec<u8>),
    Pong,
    Close,
}

/// What a client has sent so far, put back together: frames may come in
/// pieces, and a message in several frames.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
    /// The frames of a message that has not ended yet.
    partial: Vec<u8>,
}

/// The longest message a client may send.
const MAX_MESSAGE: usize = 1024 * 1024;

impl Reader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole message, if one has arrived. An error is a client
    /// that does not speak the protocol: the connection is closed.
    pub fn take(&mut self) -> Result<Option<Incoming>, String> {
        loop {
            if self.buf.len() < 2 {
                return Ok(None);
            }
            let (fin, opcode) = (self.buf[0] & 0x80 != 0, self.buf[0] & 0x0f);
            if self.buf[0] & 0x70 != 0 {
                return Err("an extension nobody agreed on".into());
            }
            let masked = self.buf[1] & 0x80 != 0;
            let (len, mut at) = match self.buf[1] & 0x7f {
                126 => {
                    if self.buf.len() < 4 {
                        return Ok(None);
                    }
                    (u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize, 4)
                }
                127 => {
                    if self.buf.len() < 10 {
                        return Ok(None);
                    }
                    let mut n = [0u8; 8];
                    n.copy_from_slice(&self.buf[2..10]);
                    (u64::from_be_bytes(n).min(usize::MAX as u64) as usize, 10)
                }
                n => (n as usize, 2),
            };
            // A browser always masks what it sends; one that does not is
            // not a client of this protocol.
            if !masked {
                return Err("a client's frames are masked".into());
            }
            if len > MAX_MESSAGE || self.partial.len() + len > MAX_MESSAGE {
                return Err("a message of more than 1 MiB".into());
            }
            if self.buf.len() < at + 4 + len {
                return Ok(None);
            }
            let mask = [
                self.buf[at],
                self.buf[at + 1],
                self.buf[at + 2],
                self.buf[at + 3],
            ];
            at += 4;
            let payload: Vec<u8> = self.buf[at..at + len]
                .iter()
                .enumerate()
                .map(|(i, b)| b ^ mask[i % 4])
                .collect();
            self.buf.drain(..at + len);
            match opcode {
                // A piece of a message, its first or a later one.
                0x0..=0x2 => {
                    if opcode == 0x2 {
                        return Err("this socket speaks JSON, as text".into());
                    }
                    self.partial.extend_from_slice(&payload);
                    if fin {
                        let whole = std::mem::take(&mut self.partial);
                        return String::from_utf8(whole)
                            .map(|t| Some(Incoming::Text(t)))
                            .map_err(|_| "a text that is not UTF-8".to_string());
                    }
                }
                0x8 => return Ok(Some(Incoming::Close)),
                0x9 => return Ok(Some(Incoming::Ping(payload))),
                0xA => return Ok(Some(Incoming::Pong)),
                other => return Err(format!("unknown frame {other:#x}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_type_of_an_answer_may_say_more_of_itself() {
        for t in [
            "text/plain",
            "text/plain; version=0.0.4",
            "application/x-pdf;charset=utf-8",
            "a/b; profile=\"https://x.example/s\"",
        ] {
            assert!(media_type(t), "{t}");
        }
        for t in [
            "text",
            "text/plain;",
            "text/plain; version",
            "text/plain\r\nx: y",
            "a/b; c=\"d\"e\"",
            "",
        ] {
            assert!(!media_type(t), "{t}");
        }
    }

    #[test]
    fn a_caller_is_not_told_where_a_service_is() {
        let told = |s: &str| to_caller(&json!(s), false).as_str().unwrap().to_string();
        assert_eq!(
            told("chat/reply: http://10.0.0.7:8080/v1 could not be reached (refused): start it"),
            "chat/reply: (an address on record) could not be reached (refused): start it"
        );
        assert_eq!(
            told("`nats://user:pw@h:4222`, then (wss://é.example/x)."),
            "`(an address on record)`, then ((an address on record))."
        );
        // A check that names a scheme, and no place.
        let check = "`url.starts_with(\"https://\")` does not hold";
        assert_eq!(told(check), check);
        assert_eq!(to_caller(&Value::Null, false), Value::Null);
        // Where anybody may call: what happened, and none of the service's words.
        let to_all = |s: &str| to_caller(&json!(s), true).as_str().unwrap().to_string();
        assert_eq!(
            to_all("agent `a`: http://10.0.0.7/v1 could not be reached (refused): start it"),
            "agent `a`: (an address on record) could not be reached"
        );
        assert_eq!(
            to_all("agent `a`: HTTP 401 from POST https://h.example/v1: no such key k-1"),
            "agent `a`: HTTP 401 from POST (an address on record) did not do what it was asked"
        );
    }

    #[test]
    fn the_handshake_answers_as_the_rfc_says() {
        // The example of RFC 6455, section 1.3.
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        // FIPS 180 test vectors.
        let hex = |d: [u8; 20]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(
            hex(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(base64(b"any carnal pleas"), "YW55IGNhcm5hbCBwbGVhcw==");
        assert_eq!(base64(b"any carnal pleasu"), "YW55IGNhcm5hbCBwbGVhc3U=");
        assert_eq!(base64(b"any carnal pleasur"), "YW55IGNhcm5hbCBwbGVhc3Vy");
    }

    fn masked(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let mask = [7u8, 11, 13, 17];
        let mut out = vec![if fin { 0x80 } else { 0 } | opcode];
        match payload.len() {
            n if n < 126 => out.push(0x80 | n as u8),
            n if n < 65_536 => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                out.push(0x80 | 127);
                out.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        out.extend_from_slice(&mask);
        out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        out
    }

    #[test]
    fn frames_are_read_whole_however_they_arrive() {
        let mut r = Reader::default();
        // The example of RFC 6455, section 5.7: a masked "Hello".
        r.push(&[
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ]);
        assert_eq!(r.take(), Ok(Some(Incoming::Text("Hello".into()))));
        assert_eq!(r.take(), Ok(None));
        // A byte at a time.
        let bytes = masked(0x1, true, "{\"type\":\"ping\"}".as_bytes());
        for b in &bytes[..bytes.len() - 1] {
            r.push(&[*b]);
            assert_eq!(r.take(), Ok(None));
        }
        r.push(&bytes[bytes.len() - 1..]);
        assert_eq!(
            r.take(),
            Ok(Some(Incoming::Text("{\"type\":\"ping\"}".into())))
        );
        // A message in two frames, a ping between them, and a long one.
        r.push(&masked(0x1, false, b"Hel"));
        r.push(&masked(0x9, true, b"x"));
        r.push(&masked(0x0, true, b"lo"));
        assert_eq!(r.take(), Ok(Some(Incoming::Ping(b"x".to_vec()))));
        assert_eq!(r.take(), Ok(Some(Incoming::Text("Hello".into()))));
        let long = "é".repeat(40_000);
        r.push(&masked(0x1, true, long.as_bytes()));
        assert_eq!(r.take(), Ok(Some(Incoming::Text(long))));
        r.push(&masked(0x8, true, b""));
        assert_eq!(r.take(), Ok(Some(Incoming::Close)));
        // What is not the protocol ends the conversation.
        let mut r = Reader::default();
        r.push(&[0x81, 0x05, b'H', b'e', b'l', b'l', b'o']);
        assert!(r.take().is_err());
        let mut r = Reader::default();
        r.push(&masked(0x2, true, b"\x00\x01"));
        assert!(r.take().is_err());
        // What the server sends, a client reads: lengths of each size.
        assert_eq!(frame(0x1, b"hi"), [0x81, 2, b'h', b'i']);
        assert_eq!(frame(0x1, &[0u8; 300])[..4], [0x81, 126, 1, 44]);
        assert_eq!(frame(0x1, &vec![0u8; 70_000])[..2], [0x81, 127]);
    }

    #[test]
    fn a_path_is_made_of_plain_words() {
        assert!(path_ok("/sdr").is_ok());
        assert!(path_ok("/sales/sdr-2").is_ok());
        for bad in [
            "sdr",
            "/",
            "/sdr/",
            "/Sdr",
            "/a b",
            "/runs",
            "/runs/x",
            "/sdr/runs",
            "/x/socket",
            "/a//b",
        ] {
            assert!(path_ok(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_caller_is_held_to_the_limit() {
        let e = Expose {
            path: "/sdr".into(),
            limit: Some((2, "minute".into())),
            ..Default::default()
        };
        let mut l = Limiter::default();
        assert!(l.take(&e, "a").is_ok());
        assert!(l.take(&e, "a").is_ok());
        let wait = l.take(&e, "a").unwrap_err();
        assert!((1..=61).contains(&wait), "{wait}");
        // Each caller has its own count.
        assert!(l.take(&e, "b").is_ok());
        assert!(same_token("abc", "abc"));
        assert!(!same_token("abc", "abd"));
        assert!(!same_token("abc", "abcd"));
        assert!(!same_token("", "x"));
    }
}
