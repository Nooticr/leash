//! A task handed to an agent of another kind: one that says, in its card,
//! that it speaks Agent2Agent.
//!
//! The message is the task as a model would be put it, the agent's inputs
//! beside it; what the other agent hands over is the task's result, held to
//! its type and its `ensure`s here like any other. It is asked to answer at
//! once and is then looked at until it is done, so that this side can stop
//! waiting, and say so, whenever its own run is told to.

use super::calls::{Does, Gathered, No};
use super::{is_over, message_down, task_with, Version, CARD};
use crate::ast::{File, Type};
use crate::host::{ToolCall, Turn, TurnRequest};
use crate::live::LiveHost;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Where an agent is spoken to, and in which version.
#[derive(Debug, PartialEq, Eq)]
pub struct Interface {
    pub url: String,
    pub version: Version,
    pub tenant: Option<String>,
}

impl Interface {
    /// One that the program names itself, with no card.
    pub fn at(url: String, version: Version) -> Interface {
        Interface {
            url,
            version,
            tenant: None,
        }
    }
}

pub(crate) fn is_card(v: &Value) -> bool {
    v["supportedInterfaces"].is_array() || (v["skills"].is_array() && v["url"].is_string())
}

/// `https://a.example/x/y` is `https://a.example`.
pub fn origin(url: &str) -> &str {
    let from = url.find("://").map_or(0, |i| i + 3);
    url[from..].find('/').map_or(url, |i| &url[..from + i])
}

/// The card of the agent at an address: what the address itself answered, or
/// what is under its well-known name, there or at the root of its host.
pub(crate) fn find(
    host: &LiveHost,
    url: &str,
    headers: &[(&str, String)],
    answered: &Value,
) -> Option<Value> {
    if is_card(answered) {
        return Some(answered.clone());
    }
    let mut at = vec![format!("{url}/{CARD}")];
    let root = format!("{}/{CARD}", origin(url));
    if !at.contains(&root) {
        at.push(root);
    }
    at.iter().find_map(|at| {
        let (_, v) = host.get_json(at, headers, Duration::from_secs(30)).ok()?;
        is_card(&v).then_some(v)
    })
}

/// An address as the library that sends the request reads it: `(scheme,
/// host, port, what follows)`. Read any other way, a host could be made to
/// look like another (`https://a.example?@b.example`).
fn read_url(url: &str) -> Option<(String, String, Option<u16>, String)> {
    let r = ureq::get(url).request_url().ok()?;
    let u = r.as_url();
    let mut after = u.path().to_string();
    if let Some(q) = u.query() {
        after.push('?');
        after.push_str(q);
    }
    let host = u.host_str()?.trim_matches(['[', ']']).to_ascii_lowercase();
    Some((u.scheme().to_string(), host, u.port(), after))
}

fn is_here(host: &str) -> bool {
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// How the card says to speak to the agent, over JSON-RPC, in the newest
/// version both sides know. The address is the program's to say: a card
/// names another path of the same host, or a host under it, and no other.
pub fn interface(card: &Value, url: &str) -> Result<Interface, String> {
    let mut ways: Vec<(String, String, String, Option<String>)> = vec![];
    for i in card["supportedInterfaces"].as_array().into_iter().flatten() {
        ways.push((
            i["protocolBinding"].as_str().unwrap_or("").to_string(),
            i["protocolVersion"].as_str().unwrap_or("").to_string(),
            i["url"].as_str().unwrap_or("").to_string(),
            i["tenant"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(String::from),
        ));
    }
    if ways.is_empty() {
        let version = card["protocolVersion"].as_str().unwrap_or("0.3.0");
        let first = card["preferredTransport"].as_str().unwrap_or("JSONRPC");
        ways.push((
            first.to_string(),
            version.to_string(),
            card["url"].as_str().unwrap_or("").to_string(),
            None,
        ));
        for i in card["additionalInterfaces"]
            .as_array()
            .into_iter()
            .flatten()
        {
            ways.push((
                i["transport"].as_str().unwrap_or("").to_string(),
                version.to_string(),
                i["url"].as_str().unwrap_or("").to_string(),
                None,
            ));
        }
    }
    let mut best: Option<Interface> = None;
    for (binding, version, to, tenant) in &ways {
        if binding != "JSONRPC" {
            continue;
        }
        let Some(version) = Version::of(version) else {
            continue;
        };
        if best.is_none() || version == Version::V1 {
            best = Some(Interface {
                url: to.clone(),
                version,
                tenant: tenant.clone(),
            });
            if version == Version::V1 {
                break;
            }
        }
    }
    let Some(mut best) = best else {
        let spoken: Vec<String> = ways
            .iter()
            .map(|(b, v, ..)| format!("{b} {v}").trim().to_string())
            .collect();
        return Err(format!(
            "{url} speaks Agent2Agent over {}: Leash speaks it over JSON-RPC, versions 1.0 and 0.3",
            spoken.join(", ")
        ));
    };
    if best.url.starts_with('/') {
        best.url = format!("{}{}", origin(url), best.url);
    }
    let (Some((scheme, mine, ..)), Some((to, theirs, port, after))) =
        (read_url(url), read_url(&best.url))
    else {
        return Err(format!(
            "the card of {url} gives no address to call: \"{}\"",
            best.url
        ));
    };
    if is_here(&mine) && is_here(&theirs) {
        // An agent on this machine says the address it listens on, which is
        // not always one to call (`0.0.0.0`).
        let name = if mine.contains(':') {
            format!("[{mine}]")
        } else {
            mine
        };
        let port = port.map(|p| format!(":{p}")).unwrap_or_default();
        best.url = format!("{to}://{name}{port}{after}");
    } else if theirs != mine && !theirs.ends_with(&format!(".{mine}")) {
        return Err(format!(
            "the card of {url} sends its callers to {theirs}, another host: a task goes only where the program says. Write that address as the agent's `url`"
        ));
    } else if scheme == "https" && to != "https" {
        return Err(format!(
            "the card of {url} sends its callers to {theirs} in the clear: it is not followed there"
        ));
    }
    Ok(best)
}

/// The header a key goes in: `Authorization: Bearer`, unless the card says
/// one of its own.
pub(crate) fn key_header(card: &Value) -> Option<String> {
    let schemes = card["securitySchemes"].as_object()?;
    let bearer = schemes.values().any(|s| {
        matches!(
            s["type"].as_str(),
            Some("http" | "oauth2" | "openIdConnect")
        ) || s["httpAuthSecurityScheme"].is_object()
            || s["oauth2SecurityScheme"].is_object()
            || s["openIdConnectSecurityScheme"].is_object()
    });
    if bearer {
        return None;
    }
    schemes.values().find_map(|s| {
        let of = match &s["apiKeySecurityScheme"] {
            Value::Null => s,
            inner => inner,
        };
        let place = of["location"].as_str().or(of["in"].as_str());
        let name = of["name"].as_str()?;
        let plain = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        (place == Some("header") && plain).then(|| name.to_ascii_lowercase())
    })
}

pub(crate) fn text_of(parts: &Value) -> String {
    parts
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The JSON a text holds: all of it, what is fenced in it, or what stands
/// between its first bracket and its last.
fn json_in(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    [('{', '}'), ('[', ']')]
        .iter()
        .filter_map(|(a, b)| Some((t.find(*a)?, t.rfind(*b)?)))
        .filter(|(i, j)| i < j)
        .min()
        .and_then(|(i, j)| serde_json::from_str(&t[i..=j]).ok())
}

/// A file among what an agent handed over: its path, once it is kept here, or
/// the address it is at. `None` of a part that is none.
pub(crate) fn kept(p: &Value, root: Option<&std::path::Path>) -> Option<Result<Value, String>> {
    if let Some(url) = p["url"].as_str() {
        return Some(Ok(json!(url)));
    }
    let name = p["filename"].as_str().unwrap_or("file");
    let mime = p["mediaType"].as_str().unwrap_or("");
    Some(
        crate::media::decode64(p["raw"].as_str()?)
            .and_then(|b| crate::seen::keep(root, name, &b, mime))
            .map(Value::String),
    )
}

/// What an agent handed over where a file is wanted: the files themselves,
/// kept here. `None` when it handed over none, or no file is wanted.
pub(crate) fn files_of(
    parts: &[Value],
    wants: &Type,
    file: &File,
) -> Result<Option<Value>, String> {
    let kept = |p: &Value| kept(p, file.root.as_deref());
    let all = |parts: &[Value]| parts.iter().filter_map(kept).collect::<Result<Vec<_>, _>>();
    Ok(match wants.solid() {
        t if crate::sent::is_file(t) => all(parts)?.into_iter().next(),
        Type::List(t) if crate::sent::is_file(t) => Some(all(parts)?)
            .filter(|l| !l.is_empty())
            .map(Value::Array),
        t if crate::sent::holds_a_file(t, file) => {
            // In a record, each is named as it is called.
            let (files, rest): (Vec<Value>, Vec<Value>) = parts
                .iter()
                .cloned()
                .partition(|p| p["raw"].is_string() || p["url"].is_string());
            if files.is_empty() || rest.is_empty() {
                return Ok(None);
            }
            let mut value = result_of(&rest, &json!({"type": "object"}))?;
            for p in &files {
                if let (Some(name), Some(at)) = (p["filename"].as_str(), kept(p)) {
                    let at = at?;
                    value = crate::sent::renamed(&value, name, at.as_str().unwrap_or(""));
                }
            }
            Some(value)
        }
        _ => None,
    })
}

/// What an agent handed over, as a value of the task's type, as near as it
/// can be read: the type itself is held to where every result is.
pub(crate) fn result_of(parts: &[Value], schema: &Value) -> Result<Value, String> {
    let all = Value::Array(parts.to_vec());
    let text = text_of(&all);
    let data: Vec<Value> = parts
        .iter()
        .filter(|p| !p["data"].is_null())
        .map(|p| super::whole(&p["data"]))
        .collect();
    let of_text = schema["type"] == "string";
    if text.trim().is_empty() && data.is_empty() {
        return Err(
            match parts
                .iter()
                .find(|p| !p["raw"].is_null() || !p["url"].is_null())
            {
                Some(f) => format!(
                "it handed over a file ({}), and a task takes a text or a value from another agent",
                f["filename"].as_str().or(f["mediaType"].as_str()).unwrap_or("with no name")
            ),
                None => "it ended and handed nothing over".into(),
            },
        );
    }
    if of_text {
        return Ok(if text.trim().is_empty() {
            json!(crate::expr::text(&data[0]))
        } else {
            json!(text)
        });
    }
    let value = match data.as_slice() {
        [] => json_in(&text).unwrap_or_else(|| json!(text)),
        [one] => one.clone(),
        // Several, where a list is wanted, are its items.
        many if schema["type"] == "array" => json!(many),
        [.., last] => last.clone(),
    };
    // In 0.3 what is no object is held in one.
    let held = value.as_object().filter(|m| m.len() == 1);
    match held.and_then(|m| m.get("value").or(m.get("result"))) {
        Some(inner) if schema["type"] != "object" => Ok(inner.clone()),
        _ => Ok(value),
    }
}

/// The parts of everything a task handed over; with no artifact, what it
/// said last.
pub(crate) fn handed(task: &Value) -> Vec<Value> {
    let of = |v: &Value| v["parts"].as_array().cloned().unwrap_or_default();
    let made: Vec<Value> = task["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(of)
        .collect();
    if !made.is_empty() {
        return made;
    }
    if task["status"]["message"].is_object() {
        return of(&task["status"]["message"]);
    }
    task["history"]
        .as_array()
        .into_iter()
        .flatten()
        .rfind(|m| m["role"] == "ROLE_AGENT")
        .map(of)
        .unwrap_or_default()
}

/// Whether an agent takes values, and not words alone, as its card says.
pub(crate) fn takes_data(card: &Value) -> bool {
    card["defaultInputModes"].as_array().is_none_or(|m| {
        m.is_empty()
            || m.iter()
                .filter_map(|x| x.as_str())
                .any(|x| x == "application/json" || x == "*/*" || x == "application/*")
    })
}

/// A value to be sent, each file in it by its name; the files themselves go
/// beside it, as parts of the message.
pub(crate) fn with_files(
    v: &Value,
    ty: &Type,
    file: &File,
    sent: &mut Vec<Value>,
) -> Result<Value, String> {
    crate::sent::each_file(v, ty, file, &mut |v, t| {
        let whole = crate::sent::to_send(v, t, file)?;
        let Some(name) = whole["name"].as_str() else {
            sent.push(json!({ "url": v }));
            return Ok(v.clone());
        };
        let (_, mime) = crate::seen::what(name, &[]);
        sent.push(json!({"raw": whole["data"], "filename": name, "mediaType": mime}));
        Ok(json!(name))
    })
}

/// What an agent answered, in the words of 1.0: `{"task"}` or `{"message"}`.
fn read(result: &Value) -> Value {
    if result["task"].is_object() || result["message"].is_object() {
        return result.clone();
    }
    if result["kind"] == "message" {
        return json!({"message": super::message_up(result)});
    }
    if result["kind"] == "task" {
        return json!({"task": task_with(result, false)});
    }
    json!({"task": result})
}

/// One attempt at a task, and who does it.
struct Line<'h> {
    host: &'h LiveHost,
    /// The address the program says, for what is told.
    shown: &'h str,
    to: Interface,
    headers: Vec<(&'h str, String)>,
}

impl Line<'_> {
    fn ask(
        &self,
        method: (&str, &str),
        mut params: Value,
        limit: Duration,
        tries: u64,
    ) -> Result<Value, String> {
        if let Some(t) = &self.to.tenant {
            params["tenant"] = json!(t);
        }
        let name = match self.to.version {
            Version::V1 => method.0,
            Version::V03 => method.1,
        };
        let reply = self.host.post_tries(
            &self.to.url,
            &self.headers,
            &json!({"jsonrpc": "2.0", "id": 1, "method": name, "params": params}),
            Some(limit),
            tries,
        )?;
        let v: Value = serde_json::from_str(&reply.body)
            .map_err(|e| format!("{}: not JSON ({e})", self.shown))?;
        if !v["error"].is_null() {
            return Err(format!(
                "{} refused it: {} ({})",
                self.shown,
                crate::expr::text(&v["error"]["message"]),
                v["error"]["code"]
            ));
        }
        Ok(v["result"].clone())
    }

    /// The message, answered as the agent goes on: what it says while it
    /// works, and the words of a result that is a text (`text`, the name of
    /// it), as they come. How the task stands at the end; or nothing, where
    /// the agent does not stream after all and did nothing.
    fn hear(
        &self,
        req: &TurnRequest,
        mut params: Value,
        left: Duration,
        waited: &str,
        text: Option<&str>,
    ) -> Result<Option<Value>, String> {
        if let Some(t) = &self.to.tenant {
            params["tenant"] = json!(t);
        }
        let method = Does::Stream.name(self.to.version);
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut headers = self.headers.clone();
        headers.push(("accept", "text/event-stream".into()));
        let host = self.host;
        // What has been handed on: of the result, and of what it says.
        let (mut all, mut words, mut said) = (Gathered::default(), String::new(), String::new());
        let came = {
            let _once = crate::quiet::Tries::of(Some(1));
            let _told = crate::quiet::Told::of(req.halt);
            let _whole = crate::quiet::Answer::of(Some(&format!("{}ms", left.as_millis())));
            host.a2a_events(&self.to.url, &headers, &body, &mut |one| {
                all.add(one);
                let (now, works) = all.said();
                if works != said {
                    host.piece(req, "thinking", &works);
                    said = works;
                }
                // The words of a text are told once: where an agent writes
                // another in its place, the whole is told at the end alone.
                let (Some(out), Some(more)) = (text, now.strip_prefix(&words)) else {
                    return;
                };
                if !more.is_empty() {
                    host.piece(req, "text", more);
                    words = now;
                    host.begun(req, |p| {
                        let whole = json!({out: words}).to_string();
                        p.submitted = whole.strip_suffix("\"}").unwrap_or(&whole).into();
                    });
                }
            })
        };
        let id = all.id().map(String::from);
        let why = match came {
            Ok(()) => return self.whole(all),
            Err(No::Said { code, .. }) if id.is_none() && No::unknown(code) => return Ok(None),
            Err(No::Said { body, .. }) if id.is_none() => {
                return Err(format!("{} refused it: {body}", self.shown))
            }
            Err(No::Said { body, .. }) => body.to_string(),
            Err(No::Broke(why)) => why,
        };
        let Some(id) = id else {
            return Err(why);
        };
        let task = format!("the task it began at {} ({id})", self.shown);
        if req.halt.asked().is_some() {
            self.let_go(&id);
            return Err(format!("{task} was told to stop, as this run was"));
        }
        if left.is_zero()
            || crate::quiet::ended().is_some()
            || why.contains(crate::quiet::NO_LONGER)
        {
            self.let_go(&id);
            return Err(match why.contains("(`timeout`)") {
                true => format!("{task} was still under way after {waited}: it was told to stop"),
                false => format!("{task}: {why}. It was told to stop"),
            });
        }
        // The connection broke, and the task did not: it is looked after.
        self.whole(all)
    }

    fn whole(&self, all: Gathered) -> Result<Option<Value>, String> {
        let heard = all.whole();
        let heard =
            heard.ok_or_else(|| format!("{} began no task and said nothing", self.shown))?;
        Ok(Some(heard))
    }

    /// The task is let go of when this side stops waiting for it.
    fn let_go(&self, id: &str) {
        let _ = self.ask(
            ("CancelTask", "tasks/cancel"),
            json!({"id": id}),
            Duration::from_secs(10),
            1,
        );
    }
}

/// How long an agent is left alone between two looks at its task: as long as
/// the program says (`poll: 10s`), or a quarter of a second at first and five
/// seconds in the end.
pub(crate) struct Pace {
    next: Duration,
    said: bool,
}

impl Pace {
    pub(crate) fn of(said: Option<&str>) -> Pace {
        let said = said.and_then(crate::expr::fine_ms);
        Pace {
            next: Duration::from_millis(said.map_or(250, |ms| ms.max(1) as u64)),
            said: said.is_some(),
        }
    }

    pub(crate) fn next(&mut self) -> Duration {
        let now = self.next;
        if !self.said {
            self.next = (now * 2).min(Duration::from_secs(5));
        }
        now
    }
}

/// The whole of a task, handed to the agent whose card this is.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hand_over(
    host: &LiveHost,
    req: &TurnRequest,
    url: &str,
    card: &Value,
    (key, lets_in): (Option<&str>, &[(&'static str, String)]),
    told: &str,
    out: &str,
    name: &str,
) -> Result<Turn, String> {
    let to = interface(card, url)?;
    let said = crate::live::beside(req.agent)?;
    let keyed = key.is_some() || !lets_in.is_empty();
    crate::net::guard(&to.url, keyed || crate::net::carries_a_key(&said))?;
    let version = to.version;
    let own = key_header(card);
    let mut headers: Vec<(&str, String)> = vec![("a2a-version", version.name().to_string())];
    if let Some(k) = key {
        match &own {
            Some(h) => headers.push((h.as_str(), k.to_string())),
            None => headers.push(("authorization", format!("Bearer {k}"))),
        }
    } else {
        headers.extend(lets_in.iter().cloned());
    }
    headers.extend(said);
    let schema = req
        .tools
        .iter()
        .find(|t| t.name == "submit")
        .map(|t| t.schema["properties"][out].clone())
        .unwrap_or(Value::Null);
    let of_text = schema["type"] == "string";
    let takes_data = takes_data(card);
    // A file goes whole, beside the values, which say its name.
    let (mut given, mut sent) = (req.given.clone(), vec![]);
    for (name, v) in req.given.as_object().into_iter().flatten() {
        let Some(p) = req.agent.params.iter().find(|p| p.name == *name) else {
            continue;
        };
        let named = with_files(v, &p.ty, host.program(), &mut sent);
        given[name] = named.map_err(|m| format!("`{name}`: {m}"))?;
    }
    let given = given.as_object().filter(|m| !m.is_empty());
    let mut text = told.to_string();
    if let (Some(given), false) = (given, takes_data) {
        text.push_str(&format!("\n\nWhat you are given:\n{}", json!(given)));
    }
    if !of_text {
        text.push_str(&format!(
            "\n\nAnswer with JSON and nothing else, of this shape:\n{schema}"
        ));
    }
    let mut parts = vec![json!({"text": text})];
    if let (Some(given), true) = (given, takes_data) {
        parts.push(json!({"data": given}));
    }
    parts.extend(sent);
    let mut message = json!({"messageId": name, "role": "ROLE_USER", "parts": parts});
    if let Some(c) = req.conversation {
        message["contextId"] = json!(c);
    }
    let modes = if of_text {
        json!(["text/plain"])
    } else {
        json!(["application/json", "text/plain"])
    };
    let mut answered: Option<Value> = None;
    let mut params = match version {
        Version::V1 => {
            json!({"message": message, "configuration": {"acceptedOutputModes": modes, "returnImmediately": true}})
        }
        Version::V03 => {
            json!({"message": message_down(&message), "configuration": {"acceptedOutputModes": modes, "blocking": false}})
        }
    };
    let line = Line {
        host,
        shown: url,
        to,
        headers,
    };
    let waited = req.agent.timeout.as_deref().unwrap_or("10m");
    let limit =
        Duration::from_millis(crate::expr::fine_ms(waited).unwrap_or(600_000).max(1_000) as u64);
    let result = |parts: &[Value]| match files_of(parts, req.wants, host.program())? {
        Some(v) => Ok(v),
        None => result_of(parts, &schema),
    };
    let began = Instant::now();
    let look = |id: &str| {
        let how = ("GetTask", "tasks/get");
        let ask = || line.ask(how, json!({"id": id}), Duration::from_secs(30), 4);
        let unheard = |why: &str| why.contains("went quiet");
        crate::quiet::looked(began + limit, ask, unheard).map(|v| read(&v))
    };
    let streams = card["capabilities"]["streaming"] == true && host.in_pieces(req);
    // Sent once: whether an agent knows a message it was already sent is its
    // own to say, and most do not.
    let send = |p: Value| {
        if streams {
            let left = limit.saturating_sub(began.elapsed());
            if let Some(at) = line.hear(req, p.clone(), left, waited, of_text.then_some(out))? {
                return Ok(at);
            }
        }
        line.ask(("SendMessage", "message/send"), p, limit, 1)
            .map(|v| read(&v))
    };
    let mut at = match crate::questions::answer(req.messages, req.asked) {
        None => send(params)?,
        // It asked: the answer goes to the same task, unless a process that
        // died had sent it already.
        Some((raw, answer)) => {
            let id = crate::expr::text(&raw["task"]);
            let now = look(&id)?;
            match asks(&now["task"]).filter(|a| a["asks"] == raw["asks"]) {
                None => now,
                Some(_) => {
                    let answer = answer.map_err(|why| {
                        line.let_go(&id);
                        format!("what the task it began at {url} ({id}) asks could not be answered: {why}")
                    })?;
                    let message = json!({"messageId": name, "taskId": id, "contextId": raw["context"],
                        "role": "ROLE_USER", "parts": [{"text": answer}]});
                    params["message"] = match version {
                        Version::V1 => message,
                        Version::V03 => message_down(&message),
                    };
                    answered = Some(raw["asks"].clone());
                    send(params)?
                }
            }
        }
    };
    let mut pace = Pace::of(req.agent.poll.as_deref());
    loop {
        // An agent may answer at once, with no task to follow.
        if at["message"].is_object() {
            let parts = at["message"]["parts"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let its = (&at["message"]["contextId"], "");
            return done(result(&parts)?, out, url, its, version);
        }
        let task = &at["task"];
        let id = task["id"]
            .as_str()
            .ok_or_else(|| format!("{url} began no task: {}", crate::expr::text(&at)))?
            .to_string();
        let state = task["status"]["state"].as_str().unwrap_or("").to_string();
        let said = text_of(&task["status"]["message"]["parts"]);
        let because = if said.trim().is_empty() {
            String::new()
        } else {
            // Its words end a sentence of ours.
            format!(": \"{}\"", said.trim())
        };
        match state.as_str() {
            "TASK_STATE_COMPLETED" => {
                let its = (&task["contextId"], id.as_str());
                return done(result(&handed(task))?, out, url, its, version);
            }
            _ if is_over(&state) => {
                let how = match state.as_str() {
                    "TASK_STATE_CANCELED" => "was stopped there",
                    "TASK_STATE_REJECTED" => "was refused there",
                    _ => "failed",
                };
                return Err(format!("the task it began at {url} ({id}) {how}{because}"));
            }
            // Answered a moment ago, and not read there yet.
            "TASK_STATE_INPUT_REQUIRED"
                if answered.is_some() && asks(task).map(|a| a["asks"].clone()) == answered => {}
            "TASK_STATE_INPUT_REQUIRED" if req.asked.is_some() => {
                let (by, mut raw) = (
                    req.asked.expect("just seen"),
                    asks(task).unwrap_or_default(),
                );
                let (said, words) = (raw["said"].take(), raw["words"].take());
                if let Some(why) = crate::questions::too_many(req.messages, by) {
                    line.let_go(&id);
                    return Err(format!("the task it began at {url} ({id}) {why}"));
                }
                raw["agent"] = json!(url);
                raw["a2a"] = json!(version.name());
                let n = crate::expr::text(&raw["asks"]);
                return Ok(crate::questions::turn(
                    by,
                    said.as_str().unwrap_or(""),
                    &words,
                    &format!("{id}-{n}"),
                    raw,
                ));
            }
            "TASK_STATE_INPUT_REQUIRED" | "TASK_STATE_AUTH_REQUIRED" => {
                line.let_go(&id);
                let (what, how) = match state.ends_with("AUTH_REQUIRED") {
                    true => ("asks its caller to sign in", "A task cannot do that: its `key` or its `headers` say who asks"),
                    false => ("asks its caller something", "This task says nobody who answers: say it in the `goal`, or name a workflow that does, `questions: reply`"),
                };
                return Err(format!(
                    "the task it began at {url} ({id}) {what}{because}. {how} (the task there was told to stop)"
                ));
            }
            _ => {}
        }
        // Between two looks: whether this side was told to stop, or has
        // waited long enough.
        let until = Instant::now() + pace.next();
        loop {
            if req.halt.asked().is_some() {
                line.let_go(&id);
                return Err(format!(
                    "the task it began at {url} ({id}) was told to stop, as this run was"
                ));
            }
            if began.elapsed() >= limit {
                line.let_go(&id);
                return Err(format!(
                    "the task it began at {url} ({id}) was still under way after {waited}: it was told to stop"
                ));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(200)));
        }
        at = look(&id)?;
    }
}

/// What a task that waits for its caller asks: which question it is, so that
/// it is answered once, what it says, and the words it may be answered with
/// where it is another Leash program that asks.
fn asks(task: &Value) -> Option<Value> {
    if task["status"]["state"] != "TASK_STATE_INPUT_REQUIRED" {
        return None;
    }
    let message = &task["status"]["message"];
    let parts = &message["parts"];
    let data = || {
        let of = |p: &Value| (!p["data"].is_null()).then(|| p["data"].clone());
        parts.as_array().into_iter().flatten().filter_map(of)
    };
    let mut said = text_of(parts).trim().to_string();
    if said.is_empty() {
        said = data().map(|d| d.to_string()).collect::<Vec<_>>().join("\n");
    }
    let which = match message["messageId"].as_str().filter(|m| !m.is_empty()) {
        Some(m) => m.to_string(),
        None => said.clone(),
    };
    let words = data().find(|d| d["ask"].is_string() && d["choices"].is_array());
    let words = words.map_or(Value::Null, |d| super::words(&d).clone());
    Some(
        json!({"task": task["id"], "context": task["contextId"], "asks": which, "said": said, "words": words}),
    )
}

/// `its`: the names it has there, of the conversation and of the task.
fn done(
    value: Value,
    out: &str,
    url: &str,
    (context, id): (&Value, &str),
    version: Version,
) -> Result<Turn, String> {
    Ok(Turn {
        calls: vec![ToolCall {
            id: if id.is_empty() { "a2a" } else { id }.to_string(),
            name: "submit".into(),
            args: json!({out: value}),
        }],
        raw: json!({"agent": url, "task": id, "context": context, "a2a": version.name()}),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::a2a::sent;

    #[test]
    fn the_way_a_card_says_is_taken_and_no_other_host() {
        let card = |ways: Value| json!({"supportedInterfaces": ways, "skills": []});
        let way = |b: &str, v: &str, u: &str| json!({"protocolBinding": b, "protocolVersion": v, "url": u});
        let at = "https://agents.example.com/desk";
        let got = interface(
            &card(json!([
                way("GRPC", "1.0", "https://agents.example.com:443"),
                way("JSONRPC", "0.3", "https://agents.example.com/old"),
                way("JSONRPC", "1.0", "https://agents.example.com/new"),
            ])),
            at,
        )
        .unwrap();
        assert_eq!(
            (got.url.as_str(), got.version),
            ("https://agents.example.com/new", Version::V1)
        );
        // The older card names its one address, and a transport beside it.
        let old = json!({"protocolVersion": "0.3.0", "url": "https://agents.example.com/a", "skills": []});
        assert_eq!(interface(&old, at).unwrap().version, Version::V03);
        // A host under the one the program names is its owner's; another is not.
        let one = |u: &str| {
            interface(
                &card(json!([way("JSONRPC", "1.0", u)])),
                "https://example.com",
            )
        };
        assert!(one("https://agents.example.com/rpc").is_ok());
        assert!(one("https://example.com.evil.example/rpc")
            .unwrap_err()
            .contains("another host"));
        assert!(one("https://notexample.com/rpc")
            .unwrap_err()
            .contains("another host"));
        for trick in [
            "https://example.com@evil.example/rpc",
            "https://evil.example?@example.com/rpc",
            "https://evil.example#@example.com/rpc",
            "https://evil.example\\\\@example.com/rpc",
            "",
        ] {
            assert!(one(trick).is_err(), "{trick}");
        }
        // What begins with `/` is a path of the program's own host.
        let own = one("//evil.example/rpc").unwrap().url;
        assert!(own.starts_with("https://example.com/"), "{own}");
        assert!(one("http://example.com/rpc")
            .unwrap_err()
            .contains("in the clear"));
        // An agent on this machine that says where it listens.
        let here = interface(
            &card(json!([way("JSONRPC", "1.0", "http://0.0.0.0:9999/rpc")])),
            "http://127.0.0.1:9999",
        );
        assert_eq!(here.unwrap().url, "http://127.0.0.1:9999/rpc");
        // And one out there does not send a task back to this machine.
        assert!(one("http://127.0.0.1:80/admin").is_err());
        let none = interface(&card(json!([way("GRPC", "1.0", "x")])), at).unwrap_err();
        assert!(none.contains("over GRPC 1.0"), "{none}");
    }

    #[test]
    fn a_result_is_read_from_what_was_handed_over() {
        let text = json!({"type": "string"});
        let record = json!({"type": "object", "properties": {"n": {"type": "integer"}}});
        let number = json!({"type": "integer"});
        let list = json!({"type": "array"});
        let get = |parts: Value, s: &Value| result_of(parts.as_array().unwrap(), s);
        assert_eq!(
            get(json!([{"text": "a"}, {"text": "b"}]), &text),
            Ok(json!("a\nb"))
        );
        assert_eq!(
            get(json!([{"text": "note"}, {"data": {"n": 1}}]), &record),
            Ok(json!({"n": 1}))
        );
        assert_eq!(
            get(
                json!([{"text": "Here it is:\n```json\n{\"n\": 2}\n```"}]),
                &record
            ),
            Ok(json!({"n": 2}))
        );
        assert_eq!(get(json!([{"text": " 12 "}]), &number), Ok(json!(12)));
        assert_eq!(
            get(json!([{"data": {"value": 3.0}}]), &number),
            Ok(json!(3))
        );
        assert_eq!(
            get(json!([{"data": 1}, {"data": 2}]), &list),
            Ok(json!([1, 2]))
        );
        assert!(get(
            json!([{"url": "https://x.example/a.png", "filename": "a.png"}]),
            &text
        )
        .unwrap_err()
        .contains("a file (a.png)"));
        assert!(get(json!([]), &text).unwrap_err().contains("nothing"));
    }

    #[test]
    fn a_key_goes_in_the_header_the_card_names() {
        let old = json!({"securitySchemes": {"k": {"type": "apiKey", "in": "header", "name": "X-Agent-Key"}}});
        assert_eq!(key_header(&old).as_deref(), Some("x-agent-key"));
        let new = json!({"securitySchemes": {"k": {"apiKeySecurityScheme": {"location": "header", "name": "X-Agent-Key"}}}});
        assert_eq!(key_header(&new).as_deref(), Some("x-agent-key"));
        let bearer = json!({"securitySchemes": {"t": {"type": "http", "scheme": "bearer"}}});
        assert_eq!(key_header(&bearer), None);
        let odd =
            json!({"securitySchemes": {"k": {"type": "apiKey", "in": "header", "name": "x\r\ny"}}});
        assert_eq!(key_header(&odd), None);
        assert_eq!(key_header(&json!({})), None);
    }

    #[test]
    fn a_task_is_read_in_either_version() {
        let old = json!({"kind": "task", "id": "t", "contextId": "c", "status": {"state": "completed"},
            "artifacts": [{"artifactId": "a", "parts": [{"kind": "text", "text": "x"}]}]});
        let new = read(&old);
        assert_eq!(new["task"]["status"]["state"], "TASK_STATE_COMPLETED");
        assert_eq!(handed(&new["task"]), [json!({"text": "x"})]);
        let again = sent(Version::V03, new);
        assert_eq!(again["artifacts"][0]["parts"][0]["kind"], "text");
    }
}
