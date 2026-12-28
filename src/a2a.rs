//! Agent2Agent: the protocol agents built with different tools speak to one
//! another (<https://a2a-protocol.org>), over JSON-RPC, in the two versions
//! that are in use, 1.0 and 0.3.
//!
//! Both sides are here. `a2a: yes` in an `expose` makes its workflow an agent
//! any other can find and call (`serve.rs` holds the door; what is said
//! through it is worded here). And an agent whose provider is `remote` hands
//! its tasks to one (`client.rs`).
//!
//! A run is a task of the protocol: `running` is `working`, a question to the
//! caller is `input-required`, and the result is its one artifact. Everything
//! is worded as 1.0 words it; 0.3 is a translation at the edge.

pub(crate) mod calls;
pub(crate) mod client;

use crate::ast::*;
use crate::sent::Whole;
use serde_json::{json, Map, Value};

/// Where an agent's card is, under its own address.
pub const CARD: &str = ".well-known/agent-card.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V1,
    V03,
}

impl Version {
    pub fn name(self) -> &'static str {
        match self {
            Version::V1 => "1.0",
            Version::V03 => "0.3",
        }
    }

    /// `1.0`, `1.0.0`, `0.3.0`: a patch number changes nothing.
    pub fn of(text: &str) -> Option<Version> {
        let mut parts = text.trim().split('.');
        match (parts.next(), parts.next()) {
            (Some("1"), Some("0")) => Some(Version::V1),
            (Some("0"), Some("3")) => Some(Version::V03),
            _ => None,
        }
    }
}

/// What is asked of an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Send,
    Stream,
    Get,
    List,
    Cancel,
    Subscribe,
    /// Being told by a call back, which is not done.
    Push,
    /// A fuller card for who is let in: there is none.
    Extended,
}

const METHODS: [(&str, Version, Method); 20] = [
    ("SendMessage", Version::V1, Method::Send),
    ("SendStreamingMessage", Version::V1, Method::Stream),
    ("GetTask", Version::V1, Method::Get),
    ("ListTasks", Version::V1, Method::List),
    ("CancelTask", Version::V1, Method::Cancel),
    ("SubscribeToTask", Version::V1, Method::Subscribe),
    (
        "CreateTaskPushNotificationConfig",
        Version::V1,
        Method::Push,
    ),
    ("GetTaskPushNotificationConfig", Version::V1, Method::Push),
    ("ListTaskPushNotificationConfigs", Version::V1, Method::Push),
    (
        "DeleteTaskPushNotificationConfig",
        Version::V1,
        Method::Push,
    ),
    ("GetExtendedAgentCard", Version::V1, Method::Extended),
    ("message/send", Version::V03, Method::Send),
    ("message/stream", Version::V03, Method::Stream),
    ("tasks/get", Version::V03, Method::Get),
    ("tasks/cancel", Version::V03, Method::Cancel),
    ("tasks/resubscribe", Version::V03, Method::Subscribe),
    (
        "tasks/pushNotificationConfig/set",
        Version::V03,
        Method::Push,
    ),
    (
        "tasks/pushNotificationConfig/get",
        Version::V03,
        Method::Push,
    ),
    (
        "tasks/pushNotificationConfig/list",
        Version::V03,
        Method::Push,
    ),
    (
        "agent/getAuthenticatedExtendedCard",
        Version::V03,
        Method::Extended,
    ),
];

/// Why a call is refused, as the protocol numbers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub code: i64,
    pub why: String,
}

impl Fault {
    pub fn new(code: i64, why: impl Into<String>) -> Fault {
        Fault {
            code,
            why: why.into(),
        }
    }
    pub fn request(why: impl Into<String>) -> Fault {
        Fault::new(-32600, why)
    }
    pub fn params(why: impl Into<String>) -> Fault {
        Fault::new(-32602, why)
    }
    /// A task that is not there, or is someone else's: the same words.
    pub fn no_task() -> Fault {
        Fault::new(-32001, "no such task")
    }
    pub fn unsupported(why: impl Into<String>) -> Fault {
        Fault::new(-32004, why)
    }

    fn reason(&self) -> Option<&'static str> {
        Some(match self.code {
            -32001 => "TASK_NOT_FOUND",
            -32002 => "TASK_NOT_CANCELABLE",
            -32003 => "PUSH_NOTIFICATION_NOT_SUPPORTED",
            -32004 => "UNSUPPORTED_OPERATION",
            -32005 => "CONTENT_TYPE_NOT_SUPPORTED",
            -32009 => "VERSION_NOT_SUPPORTED",
            _ => return None,
        })
    }

    pub fn answer(&self, id: &Value) -> Value {
        let mut error = json!({"code": self.code, "message": self.why});
        if let Some(reason) = self.reason() {
            error["data"] = json!([{
                "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                "reason": reason,
                "domain": "a2a-protocol.org",
            }]);
        }
        json!({"jsonrpc": "2.0", "id": id, "error": error})
    }
}

/// One call, read: what is asked, in which version, with its parameters in
/// the words of 1.0.
#[derive(Debug)]
pub struct Call {
    pub id: Value,
    pub version: Version,
    pub method: Method,
    pub params: Value,
    /// Where its caller reached this server.
    pub base: String,
}

/// The version a caller says (`A2A-Version`), or, when it says none, the one
/// its method belongs to.
pub fn call(body: &Value, said: Option<&str>) -> Result<Call, (Value, Fault)> {
    let id = match &body["id"] {
        v @ (Value::String(_) | Value::Number(_)) => v.clone(),
        _ => Value::Null,
    };
    let no = |f: Fault| (id.clone(), f);
    if body["jsonrpc"] != "2.0" || !body["method"].is_string() {
        return Err(no(Fault::request(
            "a call is a JSON-RPC 2.0 request: {\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"SendMessage\", \"params\": {...}}",
        )));
    }
    let name = body["method"].as_str().unwrap_or("");
    let said = said.map(str::trim).filter(|v| !v.is_empty());
    let version = match said {
        Some(v) => Some(Version::of(v).ok_or_else(|| {
            no(Fault::new(
                -32009,
                format!("version `{v}` of the protocol is not spoken here: 1.0 and 0.3 are"),
            ))
        })?),
        None => None,
    };
    let known = METHODS
        .iter()
        .find(|(n, v, _)| *n == name && version.is_none_or(|w| w == *v));
    let Some((_, version, method)) = known else {
        return Err(no(Fault::new(
            -32601,
            format!(
                "`{name}` is not a method of version {} of the protocol",
                version.unwrap_or(Version::V03).name()
            ),
        )));
    };
    let mut params = match &body["params"] {
        Value::Null => json!({}),
        v @ Value::Object(_) => v.clone(),
        _ => return Err(no(Fault::params("`params` is an object"))),
    };
    if *version == Version::V03 {
        if params["message"].is_object() {
            params["message"] = message_up(&params["message"]);
        }
        if let Some(blocking) = params["configuration"]["blocking"].as_bool() {
            params["configuration"]["returnImmediately"] = json!(!blocking);
        }
    }
    Ok(Call {
        id,
        version: *version,
        method: *method,
        params,
        base: String::new(),
    })
}

// ---- the two versions ----

/// `(1.0, 0.3)`, for each state a task can be in.
const STATES: [(&str, &str); 9] = [
    ("TASK_STATE_UNSPECIFIED", "unknown"),
    ("TASK_STATE_SUBMITTED", "submitted"),
    ("TASK_STATE_WORKING", "working"),
    ("TASK_STATE_COMPLETED", "completed"),
    ("TASK_STATE_FAILED", "failed"),
    ("TASK_STATE_CANCELED", "canceled"),
    ("TASK_STATE_INPUT_REQUIRED", "input-required"),
    ("TASK_STATE_REJECTED", "rejected"),
    ("TASK_STATE_AUTH_REQUIRED", "auth-required"),
];

fn moved(from: &Value, to: &mut Map<String, Value>, names: &[(&str, &str)]) {
    for (a, b) in names {
        if !from[*a].is_null() {
            to.insert(b.to_string(), from[*a].clone());
        }
    }
}

const SAME: [(&str, &str); 6] = [
    ("messageId", "messageId"),
    ("contextId", "contextId"),
    ("taskId", "taskId"),
    ("metadata", "metadata"),
    ("extensions", "extensions"),
    ("referenceTaskIds", "referenceTaskIds"),
];

/// A part of a message, from 0.3 to 1.0.
fn part_up(p: &Value) -> Value {
    let mut out = Map::new();
    match p["kind"].as_str() {
        Some("file") => {
            let f = &p["file"];
            moved(
                f,
                &mut out,
                &[
                    ("bytes", "raw"),
                    ("uri", "url"),
                    ("name", "filename"),
                    ("mimeType", "mediaType"),
                ],
            );
        }
        _ => moved(p, &mut out, &[("text", "text"), ("data", "data")]),
    }
    moved(p, &mut out, &[("metadata", "metadata")]);
    Value::Object(out)
}

/// And from 1.0 to 0.3.
fn part_down(p: &Value) -> Value {
    let mut out = Map::new();
    if let Some(t) = p["text"].as_str() {
        out.insert("kind".into(), json!("text"));
        out.insert("text".into(), json!(t));
    } else if p["raw"].is_string() || p["url"].is_string() {
        let mut f = Map::new();
        moved(
            p,
            &mut f,
            &[
                ("raw", "bytes"),
                ("url", "uri"),
                ("filename", "name"),
                ("mediaType", "mimeType"),
            ],
        );
        out.insert("kind".into(), json!("file"));
        out.insert("file".into(), Value::Object(f));
    } else {
        // In 0.3 what a data part holds is an object, always.
        let data = &p["data"];
        out.insert("kind".into(), json!("data"));
        out.insert(
            "data".into(),
            match data {
                Value::Object(_) => data.clone(),
                _ => json!({"value": data}),
            },
        );
    }
    moved(p, &mut out, &[("metadata", "metadata")]);
    Value::Object(out)
}

fn parts(of: &Value, each: fn(&Value) -> Value) -> Value {
    Value::Array(
        of["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(each)
            .collect(),
    )
}

fn message_up(m: &Value) -> Value {
    let mut out = Map::new();
    moved(m, &mut out, &SAME);
    out.insert(
        "role".into(),
        json!(if m["role"] == "agent" {
            "ROLE_AGENT"
        } else {
            "ROLE_USER"
        }),
    );
    out.insert("parts".into(), parts(m, part_up));
    Value::Object(out)
}

fn message_down(m: &Value) -> Value {
    let mut out = Map::new();
    moved(m, &mut out, &SAME);
    out.insert("kind".into(), json!("message"));
    out.insert(
        "role".into(),
        json!(if m["role"] == "ROLE_AGENT" {
            "agent"
        } else {
            "user"
        }),
    );
    out.insert("parts".into(), parts(m, part_down));
    Value::Object(out)
}

fn status_with(s: &Value, down: bool) -> Value {
    let mut out = Map::new();
    let state = s["state"].as_str().unwrap_or("");
    let state = STATES
        .iter()
        .find(|(new, old)| state == if down { *new } else { *old })
        .map_or(state, |(new, old)| if down { *old } else { *new });
    out.insert("state".into(), json!(state));
    if s["message"].is_object() {
        out.insert(
            "message".into(),
            if down {
                message_down(&s["message"])
            } else {
                message_up(&s["message"])
            },
        );
    }
    moved(s, &mut out, &[("timestamp", "timestamp")]);
    Value::Object(out)
}

fn artifact_with(a: &Value, each: fn(&Value) -> Value) -> Value {
    let mut out = Map::new();
    moved(
        a,
        &mut out,
        &[
            ("artifactId", "artifactId"),
            ("name", "name"),
            ("description", "description"),
            ("metadata", "metadata"),
        ],
    );
    out.insert("parts".into(), parts(a, each));
    Value::Object(out)
}

fn task_with(t: &Value, down: bool) -> Value {
    let mut out = Map::new();
    moved(
        t,
        &mut out,
        &[
            ("id", "id"),
            ("contextId", "contextId"),
            ("metadata", "metadata"),
        ],
    );
    if down {
        out.insert("kind".into(), json!("task"));
    }
    out.insert("status".into(), status_with(&t["status"], down));
    let each = if down { part_down } else { part_up };
    if let Some(list) = t["artifacts"].as_array() {
        out.insert(
            "artifacts".into(),
            list.iter().map(|a| artifact_with(a, each)).collect(),
        );
    }
    if let Some(list) = t["history"].as_array() {
        let each = if down { message_down } else { message_up };
        out.insert("history".into(), list.iter().map(each).collect());
    }
    Value::Object(out)
}

/// A task, a message or an event of a stream (`{"task": ...}`), as this
/// version of the protocol sends it.
pub fn sent(version: Version, one: Value) -> Value {
    if version == Version::V1 {
        return one;
    }
    if one["task"].is_object() {
        return task_with(&one["task"], true);
    }
    if one["message"].is_object() {
        return message_down(&one["message"]);
    }
    if one["statusUpdate"].is_object() {
        let u = &one["statusUpdate"];
        let status = status_with(&u["status"], true);
        let last = !matches!(status["state"].as_str(), Some("submitted" | "working"));
        return json!({"kind": "status-update", "taskId": u["taskId"], "contextId": u["contextId"],
            "status": status, "final": last});
    }
    let u = &one["artifactUpdate"];
    json!({"kind": "artifact-update", "taskId": u["taskId"], "contextId": u["contextId"],
        "artifact": artifact_with(&u["artifact"], part_down), "append": u["append"], "lastChunk": u["lastChunk"]})
}

/// A task alone, as `GetTask` answers it.
pub fn task_sent(version: Version, task: Value) -> Value {
    match version {
        Version::V1 => task,
        Version::V03 => task_with(&task, true),
    }
}

// ---- a workflow as an agent ----

/// The name of an endpoint in words.
fn in_words(e: &Expose) -> String {
    e.name().replace('_', " ")
}

fn is_text(ty: &Type) -> bool {
    matches!(ty, Type::Text) || matches!(ty, Type::Optional(inner) if matches!(**inner, Type::Text))
}

/// The input a text goes in, when that is all a caller sends: the one named
/// `goal`, or the first text the workflow cannot begin without, or its first
/// text.
pub fn text_input<'f>(file: &'f File, wf: &'f Workflow, e: &Expose) -> Option<&'f Param> {
    let texts: Vec<&Param> = crate::endpoint::caller_inputs(file, wf, e)
        .into_iter()
        .filter(|p| is_text(&p.ty))
        .collect();
    texts
        .iter()
        .find(|p| p.name == "goal")
        .or_else(|| texts.iter().find(|p| p.default.is_none()))
        .or_else(|| texts.first())
        .copied()
}

/// What a caller sends, in a sentence: the protocol's card has no place for
/// the shape of what an agent takes.
fn takes(file: &File, wf: &Workflow, e: &Expose) -> String {
    let inputs = crate::endpoint::caller_inputs(file, wf, e);
    if inputs.is_empty() {
        return "It takes nothing: any message begins it.".into();
    }
    let listed: Vec<String> = inputs
        .iter()
        .map(|p| {
            format!(
                "`{}` ({}{})",
                p.name,
                crate::expr::type_name(&p.ty),
                if p.default.is_some() {
                    ", may be left out"
                } else {
                    ""
                }
            )
        })
        .collect();
    let alone = match text_input(file, wf, e) {
        Some(p)
            if inputs
                .iter()
                .all(|q| q.default.is_some() || q.name == p.name) =>
        {
            format!(" A text alone is its `{}`.", p.name)
        }
        _ => String::new(),
    };
    format!(
        "Its inputs, by name, are the fields of a data part: {}.{alone}",
        listed.join(", ")
    )
}

/// The card of the agent a workflow is to others, in the words of both
/// versions. `base` is the address the caller reached the server at.
pub fn card(file: &File, wf: &Workflow, e: &Expose, plan: &str, base: &str) -> Value {
    let url = format!("{base}{}/a2a", e.path);
    let what = crate::endpoint::described(wf, e).unwrap_or_else(|| in_words(e));
    let answers = if is_text(&wf.out_type) {
        "text/plain"
    } else {
        "application/json"
    };
    let mut modes = vec!["application/json", "text/plain"];
    let takes_files = crate::endpoint::caller_inputs(file, wf, e)
        .iter()
        .any(|p| crate::sent::holds_a_file(&p.ty, file));
    if takes_files {
        modes.push("*/*");
    }
    let marks = crate::marks::of(file, wf);
    let version = marks["version"].as_str().unwrap_or(plan);
    let tags = match &marks["tags"] {
        Value::Null => json!([e.name()]),
        said => said.clone(),
    };
    let mut card = json!({
        "name": in_words(e),
        "description": what,
        "version": version,
        "supportedInterfaces": [
            {"url": url, "protocolBinding": "JSONRPC", "protocolVersion": "1.0"},
            {"url": url, "protocolBinding": "JSONRPC", "protocolVersion": "0.3"},
        ],
        // What a reader of 0.3 looks for.
        "protocolVersion": "0.3.0",
        "url": url,
        "preferredTransport": "JSONRPC",
        "capabilities": {"streaming": true, "pushNotifications": false},
        "defaultInputModes": modes,
        "defaultOutputModes": [answers],
        "skills": [{
            "id": e.name(),
            "name": in_words(e),
            "description": format!("{what}. {}", takes(file, wf, e)).replace(".. ", ". "),
            "tags": tags,
        }],
    });
    if let Some(at) = crate::endpoint::signs_in_at(e) {
        card["securitySchemes"] = json!({"token": {
            "openIdConnectSecurityScheme": {"openIdConnectUrl": at},
            "type": "openIdConnect", "openIdConnectUrl": at,
        }});
        card["securityRequirements"] = json!([{"schemes": {"token": {"list": []}}}]);
        card["security"] = json!([{"token": []}]);
    } else if !e.open {
        card["securitySchemes"] = json!({"token": {
            "httpAuthSecurityScheme": {"scheme": "Bearer"},
            "type": "http", "scheme": "bearer",
        }});
        card["securityRequirements"] = json!([{"schemes": {"token": {"list": []}}}]);
        card["security"] = json!([{"token": []}]);
    }
    card
}

/// Numbers as they were meant. Where the protocol is held as protobuf, as
/// its own libraries hold it, every number is a double, and `3` is sent as
/// `3.0`.
pub(crate) fn whole(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0 => json!(f as i64),
            _ => v.clone(),
        },
        Value::Array(items) => Value::Array(items.iter().map(whole).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), whole(v))).collect()),
        _ => v.clone(),
    }
}

/// The texts and the data of a message. A file is neither, and is refused.
pub fn read_parts(message: &Value) -> Result<(String, Vec<Value>), Fault> {
    let Some(parts) = message["parts"].as_array().filter(|p| !p.is_empty()) else {
        return Err(Fault::params("`message.parts` holds at least one part"));
    };
    let (mut texts, mut data) = (vec![], vec![]);
    for p in parts {
        if let Some(t) = p["text"].as_str() {
            texts.push(t.to_string());
        } else if p["raw"].is_string() || p["url"].is_string() {
            // Read by `files`, for what takes one.
        } else if !p["data"].is_null() {
            data.push(whole(&p["data"]));
        } else {
            return Err(Fault::params(
                "a part holds a `text`, or `data`: this one holds neither",
            ));
        }
    }
    Ok((texts.join("\n"), data))
}

/// The files of a message, in the form a caller sends one in.
fn files(message: &Value) -> Vec<Value> {
    let parts = message["parts"].as_array();
    let of = |p: &Value| match (&p["raw"], &p["url"]) {
        (Value::String(raw), _) => {
            let name = p["filename"].as_str().unwrap_or("");
            // One with no name is known by its first bytes.
            let name = if name.is_empty() { "file" } else { name };
            Some(json!({"name": name, "data": raw}))
        }
        (_, Value::String(url)) => Some(json!(url)),
        _ => None,
    };
    parts.into_iter().flatten().filter_map(of).collect()
}

/// Puts each file of a message where it goes: where the data says its name,
/// else in the inputs that take one and were not given, in order. A list
/// takes all that are left.
fn placed(
    file: &File,
    known: &[&Param],
    given: &mut Map<String, Value>,
    sent: Vec<Value>,
) -> Result<(), Fault> {
    let mut used = vec![false; sent.len()];
    for p in known {
        let Some(v) = given.get_mut(&p.name) else {
            continue;
        };
        let named = crate::sent::each_file(v, &p.ty, file, &mut |v, _| {
            let at = sent.iter().position(|f| f["name"] == *v && v.is_string());
            Ok(at.map_or(v.clone(), |i| {
                used[i] = true;
                sent[i].clone()
            }))
        });
        if let Ok(named) = named {
            *v = named;
        }
    }
    let left = sent.into_iter().zip(used).filter(|(_, used)| !used);
    let mut sent = left.map(|(f, _)| f).peekable();
    for p in known {
        if given.contains_key(&p.name) || sent.peek().is_none() {
            continue;
        }
        match p.ty.solid() {
            t if crate::sent::is_file(t) => {
                given.insert(p.name.clone(), sent.next().unwrap_or(Value::Null));
            }
            Type::List(t) if crate::sent::is_file(t) => {
                given.insert(p.name.clone(), sent.by_ref().collect());
            }
            _ => {}
        }
    }
    match sent.next() {
        None => Ok(()),
        Some(_) => Err(Fault::new(
            -32005,
            "a file was sent that none of its inputs takes: send a text, or the inputs as a data part",
        )),
    }
}

/// The inputs of the workflow a message begins.
pub fn inputs(file: &File, wf: &Workflow, e: &Expose, message: &Value) -> Result<Value, Fault> {
    let (text, data) = read_parts(message)?;
    let sent = files(message);
    let mut given = Map::new();
    for d in data {
        let Value::Object(fields) = d else {
            return Err(Fault::params(format!(
                "a data part holds the inputs by name. {}",
                takes(file, wf, e)
            )));
        };
        given.extend(fields);
    }
    let known = crate::endpoint::caller_inputs(file, wf, e);
    let of_files = !sent.is_empty();
    placed(file, &known, &mut given, sent)?;
    let text = text.trim();
    if text.is_empty() {
        return Ok(Value::Object(given));
    }
    // An agent that sends texts only writes the inputs as one.
    if given.is_empty() {
        if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(text) {
            if !fields.is_empty() && fields.keys().all(|k| known.iter().any(|p| &p.name == k)) {
                return Ok(Value::Object(fields));
            }
        }
    }
    match text_input(file, wf, e).filter(|p| !given.contains_key(&p.name)) {
        Some(p) => {
            given.insert(p.name.clone(), json!(text));
        }
        // With data that says everything, a text beside it is a covering note.
        None if !given.is_empty() || of_files => {}
        None => {
            return Err(Fault::params(format!(
                "a text says none of its inputs. {}",
                takes(file, wf, e)
            )))
        }
    }
    Ok(Value::Object(given))
}

fn listed(choices: &Value) -> String {
    choices
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str())
        .map(|c| format!("`{c}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a run asks its caller, as the answer the endpoint takes
/// (`{ask, answer, value, n}`), from a message to a task that waits.
pub fn answered(asks: &[Value], message: &Value) -> Result<Value, Fault> {
    let (text, mut data) = read_parts(message)?;
    data.extend(files(message));
    let text = text.trim();
    let named = data.iter().find_map(|d| d["ask"].as_str());
    let ask = match named {
        Some(id) => asks.iter().find(|a| a["ask"] == id),
        None if asks.len() == 1 => asks.first(),
        None => {
            let open: Vec<&str> = asks.iter().filter_map(|a| a["ask"].as_str()).collect();
            return Err(Fault::params(format!(
                "several questions are open: say which this answers, in a data part {{\"ask\": ..., \"answer\": ...}} (open: {})",
                open.join(", ")
            )));
        }
    };
    let Some(ask) = ask else {
        return Err(Fault::params("no such question is open"));
    };
    let said = data.iter().find(|d| d["answer"].is_string());
    if let Some(said) = said {
        let mut out = json!({"ask": ask["ask"], "answer": said["answer"], "value": said["value"]});
        if said["n"].is_u64() {
            out["n"] = said["n"].clone();
        }
        return Ok(out);
    }
    // A question for a value: the text is it, or what it says.
    if ask["choices"] == json!(["provide"]) {
        let value = match data.first() {
            Some(d) => d.get("value").unwrap_or(d).clone(),
            None if ask["context"]["text"] == true || ask["context"]["options"].is_array() => {
                json!(text)
            }
            None => serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
        };
        return Ok(json!({"ask": ask["ask"], "answer": "provide", "value": value, "n": ask["n"]}));
    }
    // A yes is one of the words offered, alone: nothing is read into a text.
    // Where what is said goes with it, that stands after a colon.
    let (word, words) = match text.split_once(':') {
        Some((word, words)) if crate::mcp::with_words(ask) => (word.trim(), json!(words.trim())),
        _ => (text, Value::Null),
    };
    let word = word.trim_end_matches(['.', '!']).to_ascii_lowercase();
    let offered = ask["choices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str())
        .find(|c| c.eq_ignore_ascii_case(&word));
    match offered {
        Some(c) => Ok(json!({"ask": ask["ask"], "answer": c, "value": words, "n": ask["n"]})),
        None => Err(Fault::params(format!(
            "this is answered with one of {}, alone",
            listed(&ask["choices"])
        ))),
    }
}

/// `n`: which of the things it says this is, so that the same one said twice
/// (in a stream, then in the task) has one name.
fn spoken(run: &str, n: &str, context: &str, parts: Value) -> Value {
    json!({"messageId": format!("{run}-{n}"), "taskId": run, "contextId": context,
        "role": "ROLE_AGENT", "parts": parts})
}

/// The words a question is answered with, where only some will do.
pub(crate) fn words(ask: &Value) -> &Value {
    match ask["choices"] == json!(["provide"]) {
        true => &ask["context"]["options"],
        false => &ask["choices"],
    }
}

/// A question to the caller, in words and as data.
pub(crate) fn question(ask: &Value) -> Value {
    let label = crate::expr::text(&ask["message"]);
    let how = if ask["choices"] == json!(["provide"]) {
        match (&ask["context"]["options"], &ask["context"]["wants"]) {
            (o @ Value::Array(_), _) => format!(" (one of {})", listed(o)),
            (_, Value::String(ty)) if ty != "Text" => format!(" ({ty})"),
            _ => String::new(),
        }
    } else {
        let words = match crate::mcp::with_words(ask) {
            true => ", and after a colon what you have to say",
            false => "",
        };
        format!(
            " (answer {}{words})",
            listed(&ask["choices"]).replace(", ", " or ")
        )
    };
    let mut show = match crate::people::looked_at(&ask["context"]) {
        Value::Null => String::new(),
        v => format!("\n\n{}", crate::expr::text(v)),
    };
    if let Some(v) = crate::people::starts_as(&ask["context"]) {
        show.push_str(&format!("\n\nIt starts as: {}", crate::expr::text(v)));
    }
    json!([
        {"text": format!("{label}{how}{show}"), "mediaType": "text/plain"},
        {"data": {"ask": ask["ask"], "n": ask["n"], "message": ask["message"],
            "choices": ask["choices"], "context": ask["context"]}, "mediaType": "application/json"},
    ])
}

/// The addresses of files, as whoever is told of them can ask for them: a
/// part says where on this server a file is, and `base` where the server is.
pub fn reached(mut said: Value, base: &str) -> Value {
    fn each(v: &mut Value, base: &str) {
        for a in v["artifacts"].as_array_mut().into_iter().flatten() {
            parts(a, base);
        }
    }
    fn parts(artifact: &mut Value, base: &str) {
        for p in artifact["parts"].as_array_mut().into_iter().flatten() {
            if let Some(at) = p["url"].as_str().filter(|u| u.starts_with('/')) {
                p["url"] = json!(format!("{base}{at}"));
            }
        }
    }
    each(&mut said, base);
    if said["task"].is_object() {
        each(&mut said["task"], base);
    }
    if said["artifactUpdate"].is_object() {
        parts(&mut said["artifactUpdate"]["artifact"], base);
    }
    for t in said["tasks"].as_array_mut().into_iter().flatten() {
        each(t, base);
    }
    said
}

/// The result, as the one thing a task hands over: its files whole, each by
/// the name the result says for it, or where it is fetched, for one that is
/// not in `whole`.
pub fn artifact(name: &str, view: &Value, whole: &[Whole]) -> Value {
    let mut result = view["result"].clone();
    let mut apart = vec![];
    for f in view["files"].as_array().into_iter().flatten() {
        let (Some(at), Some(name)) = (f["href"].as_str(), f["name"].as_str()) else {
            continue;
        };
        result = crate::sent::renamed(&result, at, name);
        if !whole.iter().any(|(n, ..)| n == name) {
            apart.push((name, at));
        }
    }
    let mut parts = vec![match &result {
        Value::String(t) => json!({"text": t, "mediaType": "text/plain"}),
        v => json!({"data": v, "mediaType": "application/json"}),
    }];
    // One file and nothing else is itself, not its name.
    if whole.iter().any(|(n, ..)| result == n.as_str()) || apart.iter().any(|(n, _)| result == *n) {
        parts.clear();
    }
    for (name, mime, bytes) in whole {
        parts.push(
            json!({"raw": crate::endpoint::base64(bytes), "filename": name, "mediaType": mime}),
        );
    }
    for (name, at) in apart {
        parts.push(json!({"url": at, "filename": name}));
    }
    json!({"artifactId": "result", "name": name, "parts": parts})
}

/// Where a run stands (`endpoint::view`), as a task's status.
pub fn status(view: &Value, context: &str, at: u64) -> Value {
    let run = view["id"].as_str().unwrap_or("");
    let said = view["said"].as_array().map_or(0, Vec::len);
    let words = |n: &str, t: &str| {
        spoken(
            run,
            n,
            context,
            json!([{"text": t, "mediaType": "text/plain"}]),
        )
    };
    let asks = view["asks"].as_array().filter(|a| !a.is_empty());
    let (state, message) = match view["state"].as_str().unwrap_or("") {
        "done" => ("TASK_STATE_COMPLETED", None),
        "failed" => (
            "TASK_STATE_FAILED",
            Some(words("end", &crate::expr::text(&view["error"]))),
        ),
        "cancelled" => (
            "TASK_STATE_CANCELED",
            view["cancelled"]["reason"]
                .as_str()
                .filter(|r| !r.is_empty())
                .map(|r| words("end", r)),
        ),
        "waiting" if asks.is_some() => {
            let n = asks
                .and_then(|a| a.first())
                .map(|a| format!("ask-{}-{}", crate::expr::text(&a["ask"]), a["n"]))
                .unwrap_or_default();
            let list: Vec<Value> = asks
                .into_iter()
                .flatten()
                .flat_map(|a| question(a).as_array().cloned().unwrap_or_default())
                .collect();
            (
                "TASK_STATE_INPUT_REQUIRED",
                Some(spoken(run, &n, context, Value::Array(list))),
            )
        }
        // Somebody is to sign in to a service, by a link: the task goes on by
        // itself once they have.
        "waiting" if signs_in(view).next().is_some() => {
            let say = |c: &Value| {
                let why = c["why"]
                    .as_str()
                    .map(|w| format!(" ({w})"))
                    .unwrap_or_default();
                let (to, url) = (crate::expr::text(&c["to"]), crate::expr::text(&c["url"]));
                json!({"text": format!("Sign in to {to}{why}: {url}"), "mediaType": "text/plain"})
            };
            let mut parts: Vec<Value> = signs_in(view).map(say).collect();
            parts.extend(
                signs_in(view)
                    .map(|c| json!({"data": {"connect": c}, "mediaType": "application/json"})),
            );
            let n = format!("connect-{said}");
            (
                "TASK_STATE_AUTH_REQUIRED",
                Some(spoken(run, &n, context, Value::Array(parts))),
            )
        }
        // It waits on a person of its own, or is under way: the caller has
        // nothing to do but wait.
        _ => (
            "TASK_STATE_WORKING",
            view["said"]
                .as_array()
                .and_then(|s| s.last())
                .and_then(|t| t.as_str())
                .map(|t| words(&said.to_string(), t)),
        ),
    };
    let mut out = json!({"state": state, "timestamp": crate::keep::stamp(at)});
    if let Some(m) = message {
        out["message"] = m;
    }
    out
}

/// A run, as a task.
pub fn task(view: &Value, whole: &[Whole], name: &str, context: &str, at: u64) -> Value {
    let mut t = json!({"id": view["id"], "contextId": context, "status": status(view, context, at),
        "metadata": {"usage": view["usage"]}});
    if view["state"] == "done" {
        t["artifacts"] = json!([artifact(name, view, whole)]);
        // What the run took unread goes with its result.
        if view["unchecked"].is_array() {
            t["metadata"]["unchecked"] = view["unchecked"].clone();
        }
    }
    t
}

/// Whether nothing more comes of a task unless its caller does something.
pub fn at_rest(view: &Value) -> bool {
    match view["state"].as_str() {
        Some("done" | "failed" | "cancelled") => true,
        Some("waiting") => {
            view["asks"].as_array().is_some_and(|a| !a.is_empty())
                || signs_in(view).next().is_some()
        }
        _ => false,
    }
}

/// The sign-ins a run waits for that its caller was given the link of.
pub fn signs_in(view: &Value) -> impl Iterator<Item = &Value> {
    let all = view["connects"].as_array().into_iter().flatten();
    all.filter(|c| c["url"].is_string())
}

/// Whether a task in this state has ended.
pub fn is_over(state: &str) -> bool {
    matches!(
        state,
        "TASK_STATE_COMPLETED"
            | "TASK_STATE_FAILED"
            | "TASK_STATE_CANCELED"
            | "TASK_STATE_REJECTED"
    )
}

/// What a stream sends for a line of what the run said.
pub fn says(run: &str, context: &str, n: usize, text: &str, at: u64) -> Value {
    json!({"statusUpdate": {"taskId": run, "contextId": context, "status": {
        "state": "TASK_STATE_WORKING", "timestamp": crate::keep::stamp(at),
        "message": spoken(run, &n.to_string(), context, json!([{"text": text, "mediaType": "text/plain"}])),
    }}})
}

/// What a task writes while it is written, as an artifact that grows: named by
/// the step, begun anew where its words are, and whole when the step is over.
/// The run's own result is an artifact of its own, at the end.
pub fn written(ev: &Value, run: &str, context: &str) -> Option<Value> {
    let (value, append, last) = match ev["type"].as_str()? {
        "token" => (&ev["text"], ev["begins"] != true, false),
        "partial" => (&ev["value"], false, false),
        "taken_back" => (&json!(""), false, false),
        // Only of a task whose words are sent does a step say its result.
        "step" if !ev["result"].is_null() => (&ev["result"], false, true),
        _ => return None,
    };
    let part = match value {
        Value::String(t) => json!({"text": t, "mediaType": "text/plain"}),
        v => json!({"data": v, "mediaType": "application/json"}),
    };
    let artifact = json!({"artifactId": format!("step-{}", ev["path"].as_str()?),
        "name": ev["step"], "parts": [part]});
    Some(
        json!({"artifactUpdate": {"taskId": run, "contextId": context,
        "artifact": artifact, "append": append, "lastChunk": last}}),
    )
}

/// What a stream sends last: the result, if there is one, and how it stands.
pub fn closing(view: &Value, whole: &[Whole], name: &str, context: &str, at: u64) -> Vec<Value> {
    let run = &view["id"];
    let mut out = vec![];
    if view["state"] == "done" {
        out.push(
            json!({"artifactUpdate": {"taskId": run, "contextId": context,
            "artifact": artifact(name, view, whole), "append": false, "lastChunk": true}}),
        );
    }
    out.push(json!({"statusUpdate": {"taskId": run, "contextId": context,
        "status": status(view, context, at)}}));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_method_says_the_version_when_the_caller_does_not() {
        let ask = |m: &str, v: Option<&str>| {
            call(&json!({"jsonrpc": "2.0", "id": 1, "method": m}), v)
                .map(|c| (c.version, c.method))
                .map_err(|(_, f)| f.code)
        };
        assert_eq!(ask("SendMessage", None), Ok((Version::V1, Method::Send)));
        assert_eq!(
            ask("SendMessage", Some("1.0")),
            Ok((Version::V1, Method::Send))
        );
        assert_eq!(ask("message/send", None), Ok((Version::V03, Method::Send)));
        assert_eq!(ask("tasks/get", Some("")), Ok((Version::V03, Method::Get)));
        assert_eq!(ask("message/send", Some("1.0")), Err(-32601));
        assert_eq!(ask("SendMessage", Some("0.3")), Err(-32601));
        assert_eq!(ask("SendMessage", Some("7.1")), Err(-32009));
        assert_eq!(ask("Dance", None), Err(-32601));
        assert_eq!(call(&json!([]), None).unwrap_err().1.code, -32600);
    }

    #[test]
    fn what_goes_down_to_the_older_version_comes_back_up() {
        let m = json!({"messageId": "m", "contextId": "c", "taskId": "t", "role": "ROLE_AGENT", "parts": [
            {"text": "a"}, {"data": {"n": 1}},
            {"raw": "AAAA", "filename": "a.png", "mediaType": "image/png"},
            {"url": "https://x.example/a", "mediaType": "text/csv"},
        ]});
        let old = message_down(&m);
        assert_eq!(old["kind"], "message");
        assert_eq!(old["role"], "agent");
        assert_eq!(
            old["parts"][2],
            json!({"kind": "file", "file": {"bytes": "AAAA", "name": "a.png", "mimeType": "image/png"}})
        );
        assert_eq!(message_up(&old), m);
        let t = json!({"id": "t", "contextId": "c", "metadata": {"x": 1},
            "status": {"state": "TASK_STATE_INPUT_REQUIRED", "timestamp": "2026-12-22T00:00:00Z", "message": m},
            "artifacts": [{"artifactId": "r", "name": "n", "parts": [{"text": "done"}]}]});
        let old = sent(Version::V03, json!({"task": t}));
        assert_eq!(old["kind"], "task");
        assert_eq!(old["status"]["state"], "input-required");
        assert_eq!(task_with(&old, false), t);
        // A value that is no object is held in one.
        assert_eq!(
            part_down(&json!({"data": 3})),
            json!({"kind": "data", "data": {"value": 3}})
        );
    }

    #[test]
    fn a_yes_is_the_word_that_was_offered() {
        let asks = [
            json!({"ask": "1.2", "n": 0, "message": "Send it?", "choices": ["approve", "reject"], "context": {}}),
        ];
        let say = |t: &str| answered(&asks, &json!({"parts": [{"text": t}]}));
        assert_eq!(say("Approve.").unwrap()["answer"], "approve");
        assert_eq!(say(" reject ").unwrap()["answer"], "reject");
        for vague in ["yes", "I approve of the idea, but not yet", "ok", ""] {
            assert_eq!(say(vague).unwrap_err().code, -32602, "{vague}");
        }
        let asks = [
            json!({"ask": "1.2", "n": 1, "message": "How many?", "choices": ["provide"], "context": {"wants": "Int"}}),
        ];
        let got = answered(
            &asks,
            &json!({"parts": [{"data": {"ask": "1.2", "answer": "provide", "value": 12.0, "n": 1.0}}]}),
        )
        .unwrap();
        assert_eq!((&got["value"], &got["n"]), (&json!(12), &json!(1)));
        let talk = [
            json!({"ask": "1.1#floor1", "n": 0, "message": "Who speaks next?", "choices": ["ecology", "finish"], "context": {"says": true}}),
        ];
        let say = |t: &str| {
            let got = answered(&talk, &json!({"parts": [{"text": t}]})).unwrap();
            (got["answer"].clone(), got["value"].clone())
        };
        assert_eq!(
            say("Ecology: what of it: safe?"),
            (json!("ecology"), json!("what of it: safe?"))
        );
        assert_eq!(say("finish"), (json!("finish"), Value::Null));
        let got = answered(&asks, &json!({"parts": [{"text": "12"}]})).unwrap();
        assert_eq!(got["value"], json!(12));
        assert_eq!(got["n"], 1);
    }
}
