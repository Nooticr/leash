//! The Model Context Protocol (<https://modelcontextprotocol.io>), by which
//! assistants are given tools, in the versions that are in use.
//!
//! Both sides are here in part. `mcp: yes` in an `expose` makes its workflow a
//! tool any assistant can be given (`serve.rs` holds the door; what is said
//! through it is worded here). And a program's own `tools` are called on the
//! servers it names: over HTTP by `live.rs`, on this machine by
//! `mcp_stdio.rs`, with what both say of themselves worded here.
//!
//! The protocol has two ways of beginning. Up to 2025-11-25 a client greets
//! the server once (`initialize`) and the two keep a session. From 2026-07-28
//! nothing is kept: every request says which version it speaks. Both are
//! spoken on both sides, and told apart by what the other says.

use crate::ast::*;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Where a server that offers workflows as tools is called.
pub const PATH: &str = "/mcp";

/// The version that keeps nothing between two requests.
pub const NOW: &str = "2026-07-28";

/// Those that begin with a greeting, the latest first.
pub const BEFORE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// The headers and the body of a request do not say the same.
pub const MISMATCH: i64 = -32020;
/// Nothing is at the address asked for, as the versions with a greeting say
/// it; the later one has `-32602`, like any wrong parameter.
const NOT_THERE: i64 = -32002;
/// The version asked for is not spoken here.
pub const UNSUPPORTED: i64 = -32022;

/// The tools beside the workflows: a run may outlast a call, and may ask.
pub const LOOK: &str = "run_look";
pub const ANSWER: &str = "run_answer";
pub const CANCEL: &str = "run_cancel";
pub const BESIDE: [&str; 3] = [LOOK, ANSWER, CANCEL];

/// What the address of a run begins with, as a resource.
const RUNS: &str = "leash://runs/";

// ---- what is asked of a server ----

/// One request to answer.
#[derive(Debug, Clone)]
pub struct Call {
    pub id: Value,
    pub method: String,
    pub params: Value,
    /// It says its version itself: nothing was greeted, nothing is kept.
    pub now: bool,
    /// Its user can be asked a question through it, in a form.
    pub asks: bool,
    /// What it says it is, for the record of the run it begins.
    pub client: String,
}

/// Why a request is not answered with a result.
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    pub status: u16,
    pub code: i64,
    pub why: String,
    pub data: Value,
}

impl Fault {
    pub fn new(status: u16, code: i64, why: impl Into<String>) -> Fault {
        Fault {
            status,
            code,
            why: why.into(),
            data: Value::Null,
        }
    }

    pub fn params(why: impl Into<String>) -> Fault {
        Fault::new(200, -32602, why)
    }

    /// A method that is not one: `404` where every request stands alone.
    pub fn method(name: &str, now: bool) -> Fault {
        Fault::new(
            if now { 404 } else { 200 },
            -32601,
            format!("`{name}` is not done here"),
        )
    }

    pub fn answer(&self, id: &Value) -> Value {
        let mut error = json!({"code": self.code, "message": self.why});
        if !self.data.is_null() {
            error["data"] = self.data.clone();
        }
        json!({"jsonrpc": "2.0", "id": id, "error": error})
    }
}

/// Reads one message, or says how it is refused, with the status. `None`: it
/// wants no answer (a notification, or an answer to something nobody here
/// asked). Over standard input and output there are no headers.
pub fn read(
    body: &Value,
    headers: Option<&HashMap<String, String>>,
) -> Result<Option<Call>, (u16, Value)> {
    let id = body["id"].clone();
    let refuse = |f: Fault| (f.status, f.answer(&id));
    let Some(method) = body["method"].as_str() else {
        if body.get("result").is_some() || body.get("error").is_some() {
            return Ok(None);
        }
        return Err(refuse(Fault::new(
            400,
            -32600,
            "a request has a `method`: this is not one",
        )));
    };
    if id.is_null() {
        return Ok(None);
    }
    let params = &body["params"];
    let meta = &params["_meta"];
    let said = headers
        .and_then(|h| h.get("mcp-protocol-version"))
        .map(|v| v.trim().to_string());
    // A date after the last of those that begin with a greeting.
    let later = said.as_deref().is_some_and(|v| v > BEFORE[0]);
    let now = meta[VERSION].is_string() || later;
    if now {
        stands_alone(method, params, said.as_deref(), headers).map_err(refuse)?;
    }
    let forms = &meta[CAPABILITIES]["elicitation"];
    Ok(Some(Call {
        id,
        method: method.to_string(),
        params: params.clone(),
        now,
        // An empty `elicitation` is one that takes forms.
        asks: now
            && forms
                .as_object()
                .is_some_and(|f| f.is_empty() || f.contains_key("form")),
        client: who(&meta[CLIENT]),
    }))
}

/// Who greets, in the versions that begin with a greeting.
pub fn greeting_of(call: &Call) -> Option<String> {
    (call.method == "initialize" && !call.now).then(|| who(&call.params["clientInfo"]))
}

/// A client's name and version, as they are kept on a run's record.
fn who(of: &Value) -> String {
    let one = |k: &str| of[k].as_str().unwrap_or("").to_string();
    let said = format!("{} {}", one("name"), one("version"));
    said.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect()
}

/// A request that says its version in itself: its headers repeat what its
/// body says, so that what stands between the two can read them, and one
/// that says two things is refused.
fn stands_alone(
    method: &str,
    params: &Value,
    said: Option<&str>,
    headers: Option<&HashMap<String, String>>,
) -> Result<(), Fault> {
    let meta = &params["_meta"];
    let Some(version) = meta[VERSION].as_str() else {
        return Err(Fault::new(
            400,
            MISMATCH,
            format!("the version is in the headers and not in `_meta[\"{VERSION}\"]`"),
        ));
    };
    let mismatch = |name: &str, got: Option<&str>, want: &str| {
        Fault::new(
            400,
            MISMATCH,
            match got {
                None => format!("the header `{name}: {want}` is missing"),
                Some(got) => format!("the header `{name}` says `{got}` and the body `{want}`"),
            },
        )
    };
    if headers.is_some() && said != Some(version) {
        return Err(mismatch("MCP-Protocol-Version", said, version));
    }
    if version != NOW {
        let mut f = Fault::new(400, UNSUPPORTED, "Unsupported protocol version");
        let all: Vec<&str> = std::iter::once(NOW).chain(BEFORE).collect();
        f.data = json!({"supported": all, "requested": version});
        return Err(f);
    }
    if let Some(headers) = headers {
        let named = headers.get("mcp-method").map(|m| m.trim());
        if named != Some(method) {
            return Err(mismatch("Mcp-Method", named, method));
        }
        let of = match method {
            "tools/call" | "prompts/get" => params["name"].as_str(),
            "resources/read" => params["uri"].as_str(),
            _ => None,
        };
        if let Some(of) = of {
            let got = headers.get("mcp-name").map(|v| plain(v.trim()));
            if got.as_deref() != Some(of) {
                return Err(mismatch("Mcp-Name", got.as_deref(), of));
            }
        }
    }
    if !meta[CAPABILITIES].is_object() {
        return Err(Fault::new(
            400,
            -32602,
            format!("`_meta[\"{CAPABILITIES}\"]` is missing"),
        ));
    }
    Ok(())
}

/// A header's value as it was before it was made fit for a header.
fn plain(v: &str) -> String {
    use base64::Engine as _;
    v.strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
        .and_then(|v| base64::engine::general_purpose::STANDARD.decode(v).ok())
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_else(|| v.to_string())
}

/// A value made fit for a header: as it is, or wrapped when a header could
/// not carry it whole.
pub fn in_header(v: &str) -> String {
    let safe = v
        .chars()
        .all(|c| c == ' ' || c == '\t' || c.is_ascii_graphic())
        && v.trim() == v
        && !(v.starts_with("=?base64?") && v.ends_with("?="));
    if safe {
        v.to_string()
    } else {
        format!("=?base64?{}?=", crate::endpoint::base64(v.as_bytes()))
    }
}

// ---- what a server says ----

fn itself() -> Value {
    json!({"name": "leash", "version": env!("CARGO_PKG_VERSION")})
}

/// The server a program is: the folder that holds it.
fn program(name: &str, says: &Value) -> Value {
    let mut it = itself();
    if !name.is_empty() {
        it["name"] = json!(name);
        it["title"] = json!(name);
    }
    // What the program says it is, in its own words.
    for (k, from) in [
        ("name", "name"),
        ("title", "name"),
        ("title", "title"),
        ("version", "version"),
    ] {
        if let Some(v) = says[from].as_str() {
            it[k] = json!(v);
        }
    }
    it
}

const HOW: &str = "Each tool runs a workflow and answers with its result once it is `done`, or else with the run: its `id` and its `state`. A run that is still `running` or `waiting` goes on by itself: look at it again with `run_look` and its `id`, rather than beginning another.";

/// The greeting of the versions that have one: the version asked for when it
/// is spoken here, or else the latest that begins this way.
pub fn greeted(name: &str, says: &Value, params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or("");
    let version = BEFORE
        .iter()
        .find(|v| **v == asked)
        .copied()
        .unwrap_or(BEFORE[0]);
    json!({"protocolVersion": version, "capabilities": offers(),
        "serverInfo": program(name, says), "instructions": HOW})
}

/// Tools, for a model; prompts, for a person to pick; resources, for either
/// to read again. No change of any of them is announced.
fn offers() -> Value {
    json!({"tools": {}, "prompts": {}, "resources": {}})
}

/// What a server is, for a client that greets nobody.
pub fn discovered(name: &str, says: &Value) -> Value {
    lasting(json!({"supportedVersions": [NOW], "capabilities": offers(),
        "instructions": HOW, "_meta": {SERVER: program(name, says)}}))
}

/// An answer that may be kept a while, by the one who asked: which tools
/// there are depends on the key it holds.
fn lasting(v: Value) -> Value {
    kept(v, 300_000)
}

fn kept(mut v: Value, ms: u64) -> Value {
    v["ttlMs"] = json!(ms);
    v["cacheScope"] = json!("private");
    v
}

/// What a workflow is for, in the words of its endpoint or its own.
fn what(w: &Workflow, e: &Expose) -> String {
    crate::endpoint::described(w, e).unwrap_or_else(|| format!("Runs the workflow `{}`", w.name))
}

/// The tools of a server: the workflows a caller may run, in the program's
/// order, and what looks at a run, answers it and stops it.
pub fn listed(file: &File, open: &[(&Workflow, &Expose)]) -> Value {
    let id = json!({"type": "string", "description": "The run, by the `id` a workflow's tool answered with"});
    let mut all: Vec<Value> = open
        .iter()
        .map(|(w, e)| {
            json!({
                "name": e.name(),
                "description": what(w, e),
                "inputSchema": crate::endpoint::inputs_schema(file, w, e),
                "outputSchema": crate::endpoint::run_schema(crate::expr::schema(&w.out_type, file)),
            })
        })
        .collect();
    let any = crate::endpoint::run_schema(json!({}));
    all.push(json!({
        "name": LOOK,
        "description": "Looks at a run that was begun before: where it stands, what it asks, its result. Waits a while for it to move on.",
        "inputSchema": {"type": "object", "required": ["id"], "additionalProperties": false, "properties": {
            "id": id,
            "wait": {"type": "integer", "minimum": 0, "description": "Seconds to wait, at most, for it to end or to ask something"}}},
        "outputSchema": any,
        "annotations": {"readOnlyHint": true},
    }));
    all.push(json!({
        "name": ANSWER,
        "description": "Gives a run the answer to a question in its `asks`. The question is for the person you work for: ask them, and give what they said. Never answer for them.",
        "inputSchema": {"type": "object", "required": ["id", "ask", "answer"], "additionalProperties": false, "properties": {
            "id": id,
            "ask": {"type": "string", "description": "The question, by its `ask`"},
            "n": {"type": "integer", "description": "Its `n`: which asking of the question this answers"},
            "answer": {"type": "string", "description": "One of its `choices`"},
            "value": {"description": "With `provide`: the value asked for"}}},
        "outputSchema": any,
    }));
    all.push(json!({
        "name": CANCEL,
        "description": "Stops a run that was begun before: nothing more is done in it.",
        "inputSchema": {"type": "object", "required": ["id"], "additionalProperties": false, "properties": {
            "id": id,
            "reason": {"type": "string", "description": "Why, for the record"}}},
        "outputSchema": any,
        "annotations": {"idempotentHint": true},
    }));
    lasting(json!({"tools": all}))
}

/// An answer, as the version it is for has it: the later one says what kind
/// of answer it is, and how long it may be kept.
pub fn sent(call: &Call, mut result: Value) -> Value {
    if call.now {
        if result["resultType"].is_null() {
            result["resultType"] = json!("complete");
        }
    } else if let Some(r) = result.as_object_mut() {
        r.remove("ttlMs");
        r.remove("cacheScope");
    }
    json!({"jsonrpc": "2.0", "id": call.id, "result": result})
}

/// A tool that did not do what was asked, in words the model can act on.
pub fn refused(why: &str) -> Value {
    json!({"content": [{"type": "text", "text": why}], "isError": true})
}

// ---- what a person picks: prompts ----

/// The workflows as prompts: a client shows them to the person who uses it
/// (as `/quote`, say), who picks one and fills what it takes.
pub fn prompts(file: &File, open: &[(&Workflow, &Expose)]) -> Value {
    let all: Vec<Value> = open
        .iter()
        .map(|(w, e)| {
            let takes: Vec<Value> = crate::endpoint::caller_inputs(file, w, e)
                .iter()
                .map(|p| {
                    json!({"name": p.name, "description": takes_a(&p.ty, file),
                        "required": p.default.is_none()})
                })
                .collect();
            json!({"name": e.name(), "description": what(w, e), "arguments": takes})
        })
        .collect();
    lasting(json!({"prompts": all}))
}

/// What to write in a box, in a few words: a type, or the texts to choose
/// from.
fn takes_a(ty: &Type, file: &File) -> String {
    match crate::expr::schema(ty, file)["enum"].as_array() {
        Some(all) => {
            let all: Vec<String> = all.iter().map(crate::expr::text).collect();
            all.join(" | ")
        }
        None => crate::expr::type_name(ty),
    }
}

/// One of them, filled: the words that have the model run the workflow with
/// just that. A client gives every value as text; each is read as its type,
/// and what is wrong with one is said here, to the person who wrote it.
pub fn prompt(file: &File, w: &Workflow, e: &Expose, given: &Value) -> Result<Value, Fault> {
    let none = Map::new();
    let given = match given {
        Value::Null => &none,
        Value::Object(m) => m,
        _ => return Err(Fault::params("`arguments` is an object")),
    };
    let takes = crate::endpoint::caller_inputs(file, w, e);
    if let Some(k) = given.keys().find(|k| !takes.iter().any(|p| &p.name == *k)) {
        return Err(Fault::params(format!("`{}` takes no `{k}`", e.name())));
    }
    let mut inputs = Map::new();
    for p in &takes {
        // A box left empty is one that was not filled.
        let v = given.get(&p.name).filter(|v| **v != "" && !v.is_null());
        match v {
            Some(v) => {
                let v = crate::expr::conform_answer(v, &p.ty, file)
                    .map_err(|m| Fault::params(format!("`{}`: {m}", p.name)))?;
                inputs.insert(p.name.clone(), v);
            }
            None if p.default.is_none() => {
                return Err(Fault::params(format!(
                    "`{}` needs `{}`: {}",
                    e.name(),
                    p.name,
                    takes_a(&p.ty, file)
                )))
            }
            None => {}
        }
    }
    let with = match inputs.is_empty() {
        true => "with no arguments".to_string(),
        false => format!("with exactly these arguments:\n\n{}", Value::Object(inputs)),
    };
    let words = format!(
        "Call the tool `{}` once, {with}\n\nThen tell me what it answered. If it asks something, put the question to me and give it what I say: do not answer for me. If it is still under way, look at it again with `{LOOK}` and its `id`, rather than beginning another.",
        e.name()
    );
    Ok(json!({"description": what(w, e), "messages": [
        {"role": "user", "content": {"type": "text", "text": words}}]}))
}

// ---- what is read again: a run, as a resource ----

/// The address of any run, for a client to fill in.
pub fn templates() -> Value {
    lasting(json!({"resourceTemplates": [{
        "uriTemplate": format!("{RUNS}{{id}}"),
        "name": "run",
        "title": "A run",
        "description": "A run begun with one of these tools, by its `id`: where it stands, what it asks, its result.",
        "mimeType": "application/json",
    }]}))
}

/// The run an address is of.
pub fn run_at(uri: &str) -> Option<&str> {
    uri.strip_prefix(RUNS)
        .filter(|id| !id.is_empty() && !id.contains(['/', '?', '#']))
}

/// One run among the resources a client can show: which workflow, when it
/// last moved, where it stands.
pub fn run_listed(e: &Expose, view: &Value, moved: &str) -> Value {
    let id = view["id"].as_str().unwrap_or("");
    let state = view["state"].as_str().unwrap_or("running");
    let day = moved.get(..16).unwrap_or(moved).replace('T', " ");
    json!({
        "uri": format!("{RUNS}{id}"),
        "name": format!("{} {id}", e.name()),
        "title": format!("{}, {day} UTC, {state}", e.name()),
        "description": format!("A run of `{}`, {state}: what it asks, its result", e.name()),
        "mimeType": "application/json",
        "annotations": {"lastModified": moved},
    })
}

/// The runs a page holds, and where the next one begins. A run moves on: the
/// list is asked for again rather than kept.
pub fn runs_listed(all: Vec<Value>, next: Option<String>) -> Value {
    let mut v = kept(json!({"resources": all}), 0);
    if let Some(next) = next {
        v["nextCursor"] = json!(next);
    }
    v
}

/// A run read by its address. One that has ended says the same tomorrow.
pub fn run_read(uri: &str, view: &Value) -> Value {
    let ended = matches!(
        view["state"].as_str(),
        Some("done" | "failed" | "cancelled")
    );
    kept(
        json!({"contents": [{"uri": uri, "mimeType": "application/json",
            "text": serde_json::to_string_pretty(&told(view)).unwrap_or_default()}]}),
        if ended { 60_000 } else { 0 },
    )
}

/// Nothing is at this address, for whoever asks.
pub fn not_there(uri: &str, now: bool) -> Fault {
    let mut f = Fault::new(
        200,
        if now { -32602 } else { NOT_THERE },
        "Resource not found: a run is read at `leash://runs/` and the `id` its tool answered with",
    );
    f.data = json!({"uri": uri});
    f
}

/// A run as its caller is told of it: without what is empty, nor what only
/// the endpoint's own callers count.
fn told(view: &Value) -> Value {
    let mut run = view.clone();
    if let Some(r) = run.as_object_mut() {
        r.remove("usage");
        for k in ["asks", "said"] {
            if r.get(k)
                .is_some_and(|v| v.as_array().is_none_or(Vec::is_empty))
            {
                r.remove(k);
            }
        }
    }
    run
}

/// Where a run stands (`endpoint::view`), as the answer of a tool.
pub fn outcome(view: &Value, whole: &[crate::sent::Whole]) -> Value {
    let run = told(view);
    let state = view["state"].as_str().unwrap_or("");
    let open = view["asks"].as_array().is_some_and(|a| !a.is_empty());
    let next = match state {
        "running" => Some("It is still under way, and goes on by itself. Look at it again with `run_look` and its `id`."),
        "waiting" if open => Some("It waits for the answer to what it `asks`. Put the question to the person you work for, then give what they said with `run_answer`."),
        "waiting" if crate::a2a::signs_in(view).next().is_some() => Some("It waits for the person you work for to sign in: give them the `url` in `connects`, to open in their browser. It goes on by itself once they have. Look at it again then with `run_look` and its `id`."),
        "waiting" => Some("It waits for someone on its own side. Look at it again later with `run_look` and its `id`."),
        _ => None,
    };
    // Done, with nothing beside its result to tell: the result is the answer,
    // as any tool's is. The run stays in the structured part.
    let bare = state == "done"
        && run.as_object().is_some_and(|r| {
            r.contains_key("result")
                && r.keys()
                    .all(|k| matches!(k.as_str(), "id" | "state" | "result"))
        });
    let words = match &run["result"] {
        r if bare => crate::expr::text(r),
        _ => run.to_string(),
    };
    let mut content = vec![json!({"type": "text", "text": words})];
    // The files it gives, for a client that can show them.
    for (name, mime, bytes) in whole {
        let data = crate::endpoint::base64(bytes);
        content.push(match mime.split('/').next() {
            Some(kind @ ("image" | "audio")) => {
                json!({"type": kind, "data": data, "mimeType": mime})
            }
            _ => json!({"type": "resource", "resource": {
                "uri": format!("file:///{name}"), "mimeType": mime, "blob": data}}),
        });
    }
    if let Some(next) = next {
        content.push(json!({"type": "text", "text": next}));
    }
    let mut out = json!({"content": content, "structuredContent": run});
    if state == "failed" {
        out["isError"] = json!(true);
    }
    out
}

// ---- a run's questions, put to the caller's user ----

/// The name of a question's form: the question, and which asking of it, so
/// that an answer that comes late answers nothing else.
fn form_name(ask: &Value) -> String {
    format!(
        "{}#{}",
        ask["ask"].as_str().unwrap_or(""),
        ask["n"].as_u64().unwrap_or(0)
    )
}

/// What a run asks, as forms for the user of the client that called. The
/// call is made again with what they said, and with `requestState`: the
/// run's id, which only opens what it opened to begin with (the key is
/// checked again, and the run is looked for among those of the same tool).
pub fn asked(id: &str, asks: &[Value], again: Option<&str>) -> Value {
    let forms: Map<String, Value> = asks
        .iter()
        .map(|a| {
            let form = json!({"method": "elicitation/create", "params": {
                "mode": "form", "message": worded(a, again), "requestedSchema": form(a)}});
            (form_name(a), form)
        })
        .collect();
    json!({"resultType": "input_required", "inputRequests": forms, "requestState": id})
}

/// The question in words, with what it shows: whoever says yes has seen to
/// what.
pub fn worded(ask: &Value, again: Option<&str>) -> String {
    let mut out = match again {
        Some(why) => format!("The last answer was not taken: {why}\n\n"),
        None => String::new(),
    };
    out.push_str(&crate::expr::text(&ask["message"]));
    let context = &ask["context"];
    if let Some(why) = context["not_taken"].as_str() {
        out.push_str(&format!("\n\nThe last answer was not taken: {why}"));
    }
    let shown = crate::people::looked_at(context);
    if !shown.is_null() {
        out.push_str(&format!("\n\n{}", written(shown)));
    }
    if let Some(v) = crate::people::starts_as(context) {
        out.push_str(&format!("\n\nIt starts as: {}", written(v)));
    }
    // What else goes with it, but for what only says how to draw it.
    let hints = [
        "show",
        "draft",
        "in_parts",
        "backup",
        "options",
        "text",
        "wants",
        "declines",
        "optional",
        "not_taken",
        "says",
    ];
    for (k, v) in context.as_object().into_iter().flatten() {
        if !hints.contains(&k.as_str()) && !v.is_null() {
            out.push_str(&format!("\n\n{k}: {}", written(v)));
        }
    }
    out
}

fn written(v: &Value) -> String {
    match v {
        Value::Object(_) | Value::Array(_) if crate::money::Money::read(v).is_err() => {
            serde_json::to_string_pretty(v).unwrap_or_default()
        }
        v => crate::expr::text(v),
    }
}

pub fn provides(ask: &Value) -> bool {
    ask["choices"] == json!(["provide"])
}

/// Whether words may go with the choice: who leads a talk says whom they give
/// the floor to, and what they want of them.
pub fn with_words(ask: &Value) -> bool {
    ask["context"]["says"] == true
}

/// What a form may hold: one text, number, yes or no, or one of a few.
fn form(ask: &Value) -> Value {
    let context = &ask["context"];
    let (name, field) = if provides(ask) {
        let wants = context["wants"].as_str().unwrap_or("Text");
        let mut field = match (wants, &context["options"]) {
            (_, Value::Array(o)) => json!({"type": "string", "enum": o}),
            ("Int", _) => json!({"type": "integer"}),
            ("Number", _) => json!({"type": "number"}),
            ("Bool", _) => json!({"type": "boolean"}),
            ("Date", _) => json!({"type": "string", "format": "date"}),
            ("Text", _) => json!({"type": "string"}),
            (other, _) => json!({"type": "string", "description": other}),
        };
        field["title"] = json!("Answer");
        // Filled in with what it starts as: one of no plain type as its JSON.
        match &context["draft"] {
            Value::Null => {}
            v if v.is_object() || v.is_array() => field["default"] = json!(v.to_string()),
            v => field["default"] = v.clone(),
        }
        ("value", field)
    } else {
        (
            "answer",
            json!({"type": "string", "title": "Answer", "enum": ask["choices"]}),
        )
    };
    let mut form = json!({"type": "object", "properties": {name: field}, "required": [name]});
    if with_words(ask) {
        form["properties"]["words"] =
            json!({"type": "string", "title": "What you have to say to them"});
    }
    form
}

/// The answer a filled form gives, as the endpoint takes it; none when the
/// form was put away, which leaves the question open. To decline is to say
/// no, where a no can be said.
pub fn answered(ask: &Value, said: &Value) -> Option<Value> {
    let one = |answer: Value, value: Value| {
        Some(json!({"ask": ask["ask"], "n": ask["n"], "answer": answer, "value": value}))
    };
    match said["action"].as_str() {
        Some("accept") if provides(ask) => {
            let value = said["content"]["value"].clone();
            let wants = ask["context"]["wants"].as_str().unwrap_or("Text");
            let wants = wants.trim_end_matches('?');
            // Of a type no form holds, what was written is read as it.
            let value = match &value {
                Value::String(t) if wants != "Text" && !ask["context"]["options"].is_array() => {
                    serde_json::from_str(t).unwrap_or(value)
                }
                _ => value,
            };
            one(json!("provide"), value)
        }
        Some("accept") => one(
            said["content"]["answer"].clone(),
            said["content"]["words"].clone(),
        ),
        Some("decline") => {
            let no = ask["context"]["declines"] == true
                || ask["choices"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|c| c == "reject"));
            no.then(|| one(json!("reject"), Value::Null)).flatten()
        }
        _ => None,
    }
}

/// The questions still open that a call made again answers, each with what
/// was said of it.
pub fn answers<'a>(asks: &'a [Value], responses: &'a Value) -> Vec<(&'a Value, Option<Value>)> {
    asks.iter()
        .filter_map(|a| {
            let said = responses.get(form_name(a))?;
            Some((a, answered(a, said)))
        })
        .collect()
}

// ---- what a client says ----

/// How a server is spoken to, where the program says it: `client: { name:
/// "acme-desk"  version: "3.1" }` and `protocol: "2025-06-18"`.
#[derive(Debug, Clone, Default)]
pub struct Speaks {
    /// Whom the server is told that it speaks with: a name and a version.
    pub client: Option<(String, String)>,
    /// The one version of the protocol that is spoken with it.
    pub protocol: Option<String>,
}

impl Speaks {
    fn client(&self) -> Value {
        match &self.client {
            Some((name, version)) => json!({"name": name, "version": version}),
            None => itself(),
        }
    }

    /// What a request that stands alone says of whoever makes it, beside what
    /// it says already.
    pub fn alone(&self, mut params: Value) -> Value {
        if !params["_meta"].is_object() {
            params["_meta"] = json!({});
        }
        params["_meta"][VERSION] = json!(NOW);
        params["_meta"][CLIENT] = self.client();
        params["_meta"][CAPABILITIES] = json!({});
        params
    }

    /// The greeting of the versions that have one. Asked for, where the
    /// program names none, is the one most servers know; what they answer in
    /// is read alike.
    pub fn greeting(&self) -> Value {
        let version = self.protocol.as_deref().unwrap_or("2025-06-18");
        json!({"protocolVersion": version, "capabilities": {}, "clientInfo": self.client()})
    }

    /// Whether the server keeps nothing between two requests, where the
    /// version says it and the server need not be asked.
    pub fn known(&self) -> Option<bool> {
        self.protocol.as_ref().map(|p| p == NOW)
    }

    /// Whether a server that was greeted speaks the version the program
    /// names; whichever it chose will do where it names none.
    pub fn held(&self, answer: &Value) -> Result<(), String> {
        let Some(named) = &self.protocol else {
            return Ok(());
        };
        let refused = |e: &str| {
            Err(format!(
                "it does not take version {named} of the Model Context Protocol (`protocol`): {e}"
            ))
        };
        match answer["result"]["protocolVersion"].as_str() {
            Some(theirs) if theirs != named => refused(&format!("it answers in {theirs}")),
            None if answer["error"].is_object() => {
                refused(answer["error"]["message"].as_str().unwrap_or("error"))
            }
            _ => Ok(()),
        }
    }
}

/// Why a version is not one that is spoken here.
pub fn unspoken(version: &str) -> Option<String> {
    let known: Vec<&str> = std::iter::once(NOW).chain(BEFORE).collect();
    (!known.contains(&version)).then(|| {
        format!(
            "Leash speaks the Model Context Protocol in {}, and not in \"{version}\"",
            known.join(", ")
        )
    })
}

/// Whether a server keeps nothing between two requests (`Ok(true)`), or is
/// to be greeted (`Ok(false)`), by what it answered when it was asked what it
/// is. One that names only versions unknown here cannot be spoken to; one
/// that did not understand is of those that are greeted.
pub fn stands(answer: &Value) -> Result<bool, String> {
    let said = match &answer["error"] {
        Value::Null => &answer["result"]["supportedVersions"],
        e if e["code"] == UNSUPPORTED => &e["data"]["supported"],
        _ => &Value::Null,
    };
    let Some(all) = said.as_array() else {
        return Ok(false);
    };
    if all.iter().any(|v| v == NOW) {
        return Ok(true);
    }
    if all.iter().any(|v| BEFORE.iter().any(|b| v == b)) {
        return Ok(false);
    }
    Err(unknown(all))
}

fn unknown(all: &[Value]) -> String {
    let theirs: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
    format!(
        "it speaks the Model Context Protocol in {}, and Leash in {NOW} and {}",
        if theirs.is_empty() {
            "no version it names".to_string()
        } else {
            theirs.join(", ")
        },
        BEFORE.join(", ")
    )
}

/// The headers a tool's calls repeat arguments in, each with where in the
/// arguments its value is.
pub type Repeated = Vec<(String, Vec<String>)>;

/// What a tool's description asks to be repeated in the headers of a call
/// (`x-mcp-header`), as (header, where the value is). One that is asked for
/// in a way the protocol does not allow is no header.
pub fn repeated(schema: &Value) -> Repeated {
    fn walk(schema: &Value, at: &mut Vec<String>, out: &mut Repeated) {
        for (name, p) in schema["properties"].as_object().into_iter().flatten() {
            at.push(name.clone());
            let simple = ["integer", "string", "boolean"]
                .iter()
                .any(|t| p["type"] == *t);
            match p["x-mcp-header"].as_str() {
                Some(h) if simple && token(h) => out.push((format!("Mcp-Param-{h}"), at.clone())),
                _ => walk(p, at, out),
            }
            at.pop();
        }
    }
    fn token(h: &str) -> bool {
        !h.is_empty()
            && h.chars()
                .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
    }
    let mut out = vec![];
    walk(schema, &mut vec![], &mut out);
    out
}

/// The headers a call repeats its arguments in.
pub fn repeating(of: &[(String, Vec<String>)], args: &Value) -> Vec<(String, String)> {
    of.iter()
        .filter_map(|(name, at)| {
            let v = at.iter().try_fold(args, |v, k| v.get(k))?;
            let text = match v {
                Value::Null | Value::Object(_) | Value::Array(_) => return None,
                Value::String(t) => t.clone(),
                other => other.to_string(),
            };
            Some((name.clone(), in_header(&text)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_is_described_by_what_stands_above_its_workflow() {
        let said = |label: &str, describe: &str, above: &str| {
            let src = format!(
                "use roles {{ client }}\n{above}workflow price(of: Text) -> Text {{ {label}\n  expose \"/price\" as client {{ {describe}\n key: K  mcp: yes }}\n  return of\n}}\n"
            );
            let p = crate::Program::parse(&src).unwrap();
            let open = crate::endpoint::all(&p.file);
            listed(&p.file, &open)["tools"][0]["description"].clone()
        };
        let (label, describe) = ("label: \"Prices\"", "describe: \"A price\"");
        let above = "/// Prices a lamp.\n";
        assert_eq!(said(label, describe, above), "A price");
        assert_eq!(said(label, "", above), "Prices a lamp.");
        assert_eq!(said(label, "", ""), "Prices");
        assert_eq!(said("", "", ""), "Runs the workflow `price`");
    }

    #[test]
    fn a_header_carries_any_text_and_gives_it_back() {
        assert_eq!(in_header("us-west1"), "us-west1");
        assert_eq!(in_header("Hello, 世界"), "=?base64?SGVsbG8sIOS4lueVjA==?=");
        assert_eq!(in_header(" padded "), "=?base64?IHBhZGRlZCA=?=");
        assert_eq!(in_header("line1\nline2"), "=?base64?bGluZTEKbGluZTI=?=");
        let literal = "=?base64?literal?=";
        assert_eq!(in_header(literal), "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?=");
        for t in ["us-west1", "Hello, 世界", " padded ", literal] {
            assert_eq!(plain(&in_header(t)), t);
        }
    }

    #[test]
    fn only_what_may_be_repeated_in_a_header_is() {
        let schema = json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "deep": {"type": "object", "properties": {"n": {"type": "integer", "x-mcp-header": "N"}}},
            "share": {"type": "number", "x-mcp-header": "Share"},
            "bad": {"type": "string", "x-mcp-header": "a b"},
            "list": {"type": "array", "items": {"properties": {"x": {"type": "string", "x-mcp-header": "X"}}}}}});
        let of = repeated(&schema);
        assert_eq!(
            repeating(&of, &json!({"region": "é", "deep": {"n": 4}, "share": 1})),
            vec![
                ("Mcp-Param-Region".to_string(), "=?base64?w6k=?=".into()),
                ("Mcp-Param-N".to_string(), "4".into()),
            ]
        );
        assert_eq!(repeating(&of, &json!({"region": null})), vec![]);
    }

    #[test]
    fn a_server_is_told_by_what_it_answers() {
        let is = |all: Value| stands(&json!({"result": {"supportedVersions": all}}));
        assert_eq!(is(json!([NOW])), Ok(true));
        assert_eq!(is(json!(["2025-11-25"])), Ok(false));
        assert_eq!(is(Value::Null), Ok(false));
        assert!(is(json!(["2031-01-01"]))
            .unwrap_err()
            .contains("in 2031-01-01, and Leash in 2026-07-28"));
        let not = |e: Value| stands(&json!({"error": e}));
        assert_eq!(not(json!({"code": -32601, "message": "what?"})), Ok(false));
        let says = |all: Value| not(json!({"code": UNSUPPORTED, "data": {"supported": all}}));
        assert_eq!(says(json!(["2025-11-25"])), Ok(false));
        assert_eq!(says(json!([NOW, "2031-01-01"])), Ok(true));
        assert!(says(json!(["2031-01-01"])).is_err());
    }

    #[test]
    fn to_decline_is_to_say_no_and_to_put_away_is_nothing() {
        let yes = json!({"ask": "1.1", "n": 0, "choices": ["approve", "reject"], "message": "Fine?", "context": {"show": {"total": 3}}});
        let said = |a: &str, c: Value| answered(&yes, &json!({"action": a, "content": c}));
        assert_eq!(
            said("accept", json!({"answer": "approve"})).unwrap()["answer"],
            "approve"
        );
        assert_eq!(said("decline", Value::Null).unwrap()["answer"], "reject");
        assert_eq!(said("cancel", Value::Null), None);
        let n = json!({"ask": "1.2", "n": 1, "choices": ["provide"], "message": "How many?", "context": {"wants": "List<Int>"}});
        assert_eq!(
            answered(
                &n,
                &json!({"action": "accept", "content": {"value": "[1, 2]"}})
            )
            .unwrap(),
            json!({"ask": "1.2", "n": 1, "answer": "provide", "value": [1, 2]})
        );
        assert!(worded(&yes, None).contains("\"total\": 3"));
        // One that starts from a draft is filled in with it, and told once.
        let of = |context: Value| json!({"ask": "1.3", "n": 0, "choices": ["provide"], "message": "Right?", "context": context});
        let kept = of(json!({"wants": "Letter", "draft": {"to": "Bo"}, "in_parts": ["to"]}));
        let filled = &form(&kept)["properties"]["value"]["default"];
        assert_eq!(filled, &json!("{\"to\":\"Bo\"}"));
        assert_eq!(worded(&kept, None), "Right?\n\n{\n  \"to\": \"Bo\"\n}");
        let two = of(json!({"wants": "Int", "show": "an order", "draft": 2}));
        assert_eq!(form(&two)["properties"]["value"]["default"], 2);
        assert_eq!(worded(&two, None), "Right?\n\nan order\n\nIt starts as: 2");
        // Who leads a talk says whom they give the floor to, and why.
        let talk = json!({"ask": "1.1#floor1", "n": 0, "choices": ["ecology", "finish"], "message": "Who speaks next?", "context": {"says": true}});
        assert_eq!(form(&talk)["required"], json!(["answer"]));
        assert_eq!(form(&talk)["properties"]["words"]["type"], "string");
        assert_eq!(worded(&talk, None), "Who speaks next?");
        let said =
            json!({"action": "accept", "content": {"answer": "ecology", "words": "The reeds?"}});
        let got = answered(&talk, &said).unwrap();
        assert_eq!(
            (&got["answer"], &got["value"]),
            (&json!("ecology"), &json!("The reeds?"))
        );
    }
}
