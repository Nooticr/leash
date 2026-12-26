//! What a program says itself to an agent that speaks Agent2Agent, one call
//! at a time: `api desk { a2a: yes  tool ask(text: Text) -> RemoteTask rpc
//! "SendMessage" }`. (A whole task is handed over by `provider: remote`,
//! `client.rs`, which makes these calls on its own.)
//!
//! Here: which calls there are, what each is given and what it answers, and
//! how one is written in either version of the protocol. They are sent from
//! `live/a2a.rs`.

use super::{message_down, message_up, status_with, task_with, Version, STATES};
use crate::ast::{ApiTool, Endpoint, File, Place, Type, TypeDecl};
use serde_json::{json, Map, Value};

/// The type of a task on the other side, as a program reads it.
pub const TASK: &str = "RemoteTask";
/// How far it is, in one of a few words.
pub const STATE: &str = "RemoteState";

/// `a2a: yes`, `a2a: "0.3"`: an `api` that is an agent, each of whose tools is
/// a call of the protocol.
#[derive(Debug, Clone, Default)]
pub struct Speaks {
    /// Where the program says it, no card is asked for: the calls go to the
    /// `url` itself.
    pub version: Option<Version>,
    /// `call_back: "/told"`: the `webhook` of this program that is told how
    /// what was begun goes on.
    pub call_back: Option<String>,
    /// `a2a` itself is there, and not `call_back` alone.
    pub said: bool,
    pub line: usize,
}

impl Speaks {
    /// As a plan tells one program from another.
    pub fn shown(&self) -> String {
        let version = self.version.map_or("yes", Version::name);
        let back = self.call_back.as_deref().map(|b| format!(" back {b:?}"));
        format!(" a2a {version}{}", back.unwrap_or_default())
    }
}

/// What a call does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    Send,
    Stream,
    Get,
    List,
    Cancel,
    Follow,
    /// The addresses at which somebody is told how a task goes on.
    SetCall,
    GetCall,
    ListCalls,
    DropCall,
    Card,
}

/// The calls, by their names in 1.0 and in 0.3.
const CALLS: [(&str, &str, Does); 11] = [
    ("SendMessage", "message/send", Does::Send),
    ("SendStreamingMessage", "message/stream", Does::Stream),
    ("GetTask", "tasks/get", Does::Get),
    ("ListTasks", "tasks/list", Does::List),
    ("CancelTask", "tasks/cancel", Does::Cancel),
    ("SubscribeToTask", "tasks/resubscribe", Does::Follow),
    (
        "CreateTaskPushNotificationConfig",
        "tasks/pushNotificationConfig/set",
        Does::SetCall,
    ),
    (
        "GetTaskPushNotificationConfig",
        "tasks/pushNotificationConfig/get",
        Does::GetCall,
    ),
    (
        "ListTaskPushNotificationConfigs",
        "tasks/pushNotificationConfig/list",
        Does::ListCalls,
    ),
    (
        "DeleteTaskPushNotificationConfig",
        "tasks/pushNotificationConfig/delete",
        Does::DropCall,
    ),
    (
        "GetExtendedAgentCard",
        "agent/getAuthenticatedExtendedCard",
        Does::Card,
    ),
];

/// What is given to a call under a name the protocol has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Texts,
    Int,
    Any,
}

impl Does {
    /// The call of this name, in either version.
    pub fn named(name: &str) -> Option<Does> {
        CALLS
            .iter()
            .find(|(new, old, _)| *new == name || *old == name)
            .map(|c| c.2)
    }

    /// What it is called in a version.
    pub fn name(self, version: Version) -> &'static str {
        let (new, old, _) = CALLS.iter().find(|c| c.2 == self).unwrap_or(&CALLS[0]);
        match version {
            Version::V1 => new,
            Version::V03 => old,
        }
    }

    /// Whether it changes nothing there.
    pub fn reads(self) -> bool {
        use Does::*;
        matches!(self, Get | List | Follow | GetCall | ListCalls | Card)
    }

    /// Whether it says something, and so may be given any value by its name.
    pub fn says(self) -> bool {
        matches!(self, Does::Send | Does::Stream)
    }

    /// Whether it answers how one task stands, or what it handed over.
    fn of_a_task(self) -> bool {
        self.says() || matches!(self, Does::Get | Does::Follow)
    }

    /// The names it takes, and which it cannot be made without.
    fn takes(self) -> &'static [(&'static str, Kind, bool)] {
        use Kind::*;
        match self {
            Does::Send | Does::Stream => &[
                ("text", Text, false),
                ("task", Text, false),
                ("context", Text, false),
                ("data", Any, false),
                ("history", Int, false),
                ("accepts", Texts, false),
                ("metadata", Any, false),
                ("refers", Texts, false),
                ("extensions", Texts, false),
                ("message_metadata", Any, false),
            ],
            Does::Get => &[("task", Text, true), ("history", Int, false)],
            Does::List => &[
                ("context", Text, false),
                ("state", Text, false),
                ("since", Text, false),
                ("most", Int, false),
                ("history", Int, false),
            ],
            Does::Cancel => &[("task", Text, true), ("metadata", Any, false)],
            Does::Follow | Does::ListCalls => &[("task", Text, true)],
            Does::SetCall => &[
                ("task", Text, true),
                ("id", Text, false),
                ("url", Text, false),
                ("token", Text, false),
            ],
            Does::GetCall => &[("task", Text, true), ("id", Text, false)],
            Does::DropCall => &[("task", Text, true), ("id", Text, true)],
            Does::Card => &[],
        }
    }
}

/// The names of all calls, for who wrote one that is none.
pub fn names() -> impl Iterator<Item = &'static str> {
    CALLS.iter().flat_map(|(new, old, _)| [*new, *old])
}

/// The protocol's own names for what a call takes by a shorter one: who
/// writes them means the same.
const ALSO: [(&str, &str); 5] = [
    ("taskId", "task"),
    ("contextId", "context"),
    ("historyLength", "history"),
    ("acceptedOutputModes", "accepts"),
    ("referenceTaskIds", "refers"),
];

/// What the protocol is given under an input's name.
fn called<'t>(t: &'t ApiTool, name: &'t str) -> &'t str {
    let to = match t.sent(name) {
        Some((Place::Own, called)) => called,
        _ => name,
    };
    let own = ALSO.iter().find(|(theirs, _)| *theirs == to);
    own.map_or(to, |(_, ours)| ours)
}

fn is_text(f: &File, ty: &Type) -> bool {
    match f.solid(ty) {
        Type::Text | Type::Url => true,
        Type::Named(n) => f.type_decl(n).is_some_and(|d| !d.choices.is_empty()),
        _ => false,
    }
}

fn fits(f: &File, kind: Kind, ty: &Type) -> bool {
    match kind {
        Kind::Any => true,
        Kind::Int => f.solid(ty) == &Type::Int,
        Kind::Text => is_text(f, ty),
        Kind::Texts => matches!(f.solid(ty), Type::List(of) if is_text(f, of)),
    }
}

fn is(ty: &Type, name: &str) -> bool {
    matches!(ty.solid(), Type::Named(n) if n == name)
}

/// Whether what a call answers is read as the task there, and not as what it
/// handed over.
pub fn gives_the_task(ty: Option<&Type>) -> bool {
    ty.is_some_and(|t| is(t, TASK))
}

/// Whether it is read as the protocol has it.
pub fn gives_it_raw(ty: Option<&Type>) -> bool {
    ty.is_some_and(|t| t.solid() == &Type::Json)
}

/// Whether a call that is answered by a stream gives each event of it: as
/// the protocol has them, or as this program reads one alone.
pub fn gives_events(does: Does, ty: Option<&Type>) -> bool {
    matches!(does, Does::Stream | Does::Follow)
        && matches!(ty.map(Type::solid), Some(Type::List(of)) if **of == Type::Json || is(of, TASK))
}

/// Why a tool of an agent is no call of the protocol.
pub fn misfits(f: &File, e: &Endpoint, t: &ApiTool) -> Vec<String> {
    let Some(does) = Does::named(&t.path) else {
        let near = crate::check::near(&t.path, names());
        let all: Vec<&str> = CALLS.iter().map(|c| c.0).collect();
        return vec![format!(
            "\"{}\" is no call of Agent2Agent{near}. These are, by their names in version 1.0: {}",
            t.path,
            all.join(", ")
        )];
    };
    let mut out = vec![];
    let takes = does.takes();
    let what = &t.path;
    let whole = t.whole.as_deref();
    let has = |n: &str| whole.is_some() || t.inputs.iter().any(|(i, _)| called(t, i) == n);
    if let Some(b) = whole {
        out.extend(whole_misfits(f, does, t, b));
    }
    for (name, ty) in &t.inputs {
        match t.sent(name) {
            Some((Place::Header, _)) => continue,
            // It says at which address the agent is.
            _ if crate::hosts::aside(e, t, name) => continue,
            // It is all that the call is given.
            _ if whole.is_some() => continue,
            Some((Place::Query | Place::Queries | Place::Headers | Place::Cookie, _)) => {
                out.push(format!(
                    "`{name}`: a call of an agent has no query and no headers from a map: `as header \"x-name\"` is one place, and its message the other"
                ));
                continue;
            }
            _ => {}
        }
        let to = called(t, name);
        match takes.iter().find(|(n, ..)| *n == to) {
            Some((_, kind, needed)) => {
                if !fits(f, *kind, ty) {
                    let wants = match kind {
                        Kind::Text => "a `Text`",
                        Kind::Texts => "a list of texts",
                        Kind::Int => "an `Int`",
                        Kind::Any => "any value",
                    };
                    out.push(format!("`{name}`: `{to}` of \"{what}\" is {wants}"));
                } else if *needed && matches!(ty, Type::Optional(_)) {
                    out.push(format!(
                        "`{name}`: \"{what}\" is not made without its `{to}`: it cannot be none"
                    ));
                }
            }
            // Whatever else is said is a value of the message, by its name.
            None if does.says() => {}
            None => {
                let near = crate::check::near(to, takes.iter().map(|(n, ..)| *n));
                let has: Vec<String> = takes.iter().map(|(n, ..)| format!("`{n}`")).collect();
                out.push(match has.is_empty() {
                    true => format!("\"{what}\" is given nothing, and `{name}` has no place in it"),
                    false => format!(
                        "\"{what}\" takes no `{to}`{near}. It takes {}",
                        has.join(", ")
                    ),
                });
            }
        }
    }
    for (n, kind, needed) in takes {
        if *needed && !has(n) {
            let ty = if *kind == Kind::Int { "Int" } else { "Text" };
            out.push(format!(
                "\"{what}\" is of one task, or of one address of it: it needs an input `{n}: {ty}`"
            ));
        }
    }
    let beside = [
        "task",
        "context",
        "history",
        "accepts",
        "metadata",
        "refers",
        "extensions",
        "message_metadata",
    ];
    let says = (t.inputs.iter()).any(|(i, _)| {
        !beside.contains(&called(t, i)) && !matches!(t.sent(i), Some((Place::Header, _)))
    });
    if does.says() && !says && whole.is_none() {
        out.push(format!(
            "\"{what}\" sends a message, and nothing is in it: an input `text: Text` is its words, a file goes with it, and any other is a value sent by its name"
        ));
    }
    if does == Does::SetCall && !has("url") && e.a2a.as_ref().is_some_and(|a| a.call_back.is_none())
    {
        out.push(format!(
            "\"{what}\" says where to call: the `webhook` of this program, `call_back: \"/told\"` in the api, or an input `url: Text`"
        ));
    }
    if t.body_as().is_some() {
        out.push("`as form`, `as parts`, `as json` and `as xml` are ways to write a request of HTTP: here each input has its place in the call, or one is all of it (`body params`)".into());
    }
    if let Some(why) = answers(f, does, t) {
        out.push(why);
    }
    out
}

/// `body params`: why that input is not all that the call is given.
fn whole_misfits(f: &File, does: Does, t: &ApiTool, body: &str) -> Vec<String> {
    let mut out = vec![];
    let Some((_, ty)) = t.inputs.iter().find(|(n, _)| n == body) else {
        return vec![format!("`body {body}`: it has no input `{body}`")];
    };
    let what = &t.path;
    if does.takes().is_empty() {
        out.push(format!("\"{what}\" is given nothing: there is no `body`"));
    }
    let holds_values = matches!(f.solid(ty), Type::Json | Type::Map(_))
        || matches!(f.solid(ty), Type::Named(_)) && !is_text(f, ty);
    if !holds_values || matches!(ty, Type::Optional(_)) {
        out.push(format!(
            "`body {body}` is all that \"{what}\" is given, by the protocol's own names: a `Json`, a map or a record"
        ));
    }
    if crate::sent::holds_a_file(ty, f) {
        out.push(format!(
            "`body {body}` holds a file, which has its place among the inputs of a message: leave out `body`"
        ));
    }
    let more = (t.inputs.iter())
        .filter(|(n, _)| n != body && !matches!(t.sent(n), Some((Place::Header, _))));
    out.extend(more.map(|(n, _)| {
        format!("`{n}`: `body {body}` is all that \"{what}\" is given, and there is no other place for it (`as header \"x-name\"` is one)")
    }));
    out
}

/// Why it does not answer what the tool says that it does.
fn answers(f: &File, does: Does, t: &ApiTool) -> Option<String> {
    let what = &t.path;
    let ty = t.output.as_ref()?;
    let solid = ty.solid();
    let shaped =
        |ty: &Type| matches!(ty, Type::Json) || matches!(ty, Type::Named(_)) && !is_text(f, ty);
    if crate::endpoint::gives_reply(Some(ty)) {
        return Some(format!(
            "\"{what}\" answers no `HttpReply`: read as a `{TASK}`, its `state` says how it went"
        ));
    }
    if does.of_a_task() {
        let tasks = matches!(solid, Type::List(of) if is(of, TASK));
        return (tasks && !gives_events(does, Some(ty))).then(|| {
            format!(
                "\"{what}\" answers one task: `-> {TASK}`. A call that is answered by a stream (\"SendStreamingMessage\", \"SubscribeToTask\") gives each event of it with `-> List<{TASK}>`"
            )
        });
    }
    let fine = match does {
        Does::Cancel => is(ty, TASK) || solid == &Type::Json,
        Does::List => {
            solid == &Type::Json
                || matches!(solid, Type::List(of) if is(of, TASK) || **of == Type::Json)
        }
        Does::ListCalls => {
            solid == &Type::Json || matches!(solid, Type::List(of) if shaped(of) && !is(of, TASK))
        }
        Does::DropCall => false,
        _ => shaped(solid) && !is(ty, TASK),
    };
    (!fine).then(|| {
        let gives = match does {
            Does::Cancel => format!("the task as it stands then: `-> {TASK}`, `-> Json`, or nothing"),
            Does::List => format!("tasks: `-> List<{TASK}>`, or `-> List<Json>` as the protocol has them"),
            Does::ListCalls => "addresses, each with its `id`, its `task` and its `url`: a list of a type with those, or of `Json`".into(),
            Does::DropCall => "nothing".into(),
            Does::Card => "the card of the agent, as the protocol has it: `-> Json`, or a type with the fields you read (`name: Text`, `skills: List<Skill>`)".into(),
            _ => "an address, with its `id`, its `task` and its `url`: a type with those, or `-> Json`".into(),
        };
        format!("\"{what}\" answers {gives}")
    })
}

/// What a call is given, by the protocol's names for it; of one that says
/// something, the values of its message besides.
pub struct Given {
    pub known: Map<String, Value>,
    /// In the order the tool has them, with their types.
    pub rest: Vec<(String, Type, Value)>,
    /// `body params`: all of it as the program says it, of a call that sends
    /// a message; of another, what has no name above.
    pub own: Map<String, Value>,
}

pub fn given(t: &ApiTool, does: Does, args: &mut Map<String, Value>) -> Given {
    let mut out = Given {
        known: Map::new(),
        rest: vec![],
        own: Map::new(),
    };
    if let Some(b) = &t.whole {
        if let Some(Value::Object(said)) = args.remove(b) {
            match does.says() {
                true => out.own = said,
                false => (out.known, out.own) = by_our_names(does, said),
            }
        }
        return out;
    }
    for (name, ty) in &t.inputs {
        if matches!(t.sent(name), Some((Place::Header, _))) {
            continue;
        }
        let v = args.remove(name).unwrap_or(Value::Null);
        let to = called(t, name).to_string();
        // An answer that began no task has a `RemoteTask` with an empty id.
        if v.is_null() || does.says() && to == "task" && v == "" {
            continue;
        }
        match does.takes().iter().any(|(n, ..)| *n == to) {
            true => {
                out.known.insert(to, v);
            }
            false => out.rest.push((to, ty.clone(), v)),
        }
    }
    out
}

/// A state as the protocol writes it in a version, from the word a program
/// has for it.
fn state_in(version: Version, word: &str) -> String {
    let of = (STATES.iter()).find(|(new, old)| *old == word || *new == word);
    match (of, version) {
        (Some((new, _)), Version::V1) => new.to_string(),
        (Some((_, old)), Version::V03) => old.to_string(),
        _ => word.to_string(),
    }
}

/// The word a program has for a state.
pub fn word_of(state: &str) -> &str {
    let of = STATES.iter().find(|(new, _)| *new == state);
    of.map_or("unknown", |(_, old)| old)
}

/// The words of `RemoteState`.
pub fn states() -> Vec<String> {
    let mut all: Vec<String> = STATES.iter().map(|(_, old)| old.to_string()).collect();
    // What is not known is said last.
    all.rotate_left(1);
    all
}

/// Where the other side is to call, and with what it shows that it is it.
#[derive(Debug, Clone, Default)]
pub struct CallBack {
    pub id: Option<String>,
    pub url: String,
    pub token: Option<String>,
}

impl CallBack {
    /// As the protocol has it. What the key is said with is told in both ways
    /// that agents know: a header of the protocol's own, and
    /// `Authorization`.
    pub fn config(&self, version: Version) -> Value {
        let mut out = json!({"url": self.url});
        if let Some(id) = &self.id {
            out["id"] = json!(id);
        }
        if let Some(token) = &self.token {
            out["token"] = json!(token);
            out["authentication"] = match version {
                Version::V1 => json!({"scheme": "Bearer", "credentials": token}),
                Version::V03 => json!({"schemes": ["Bearer"], "credentials": token}),
            };
        }
        out
    }

    /// The parameters of the call that sets it for a task under way.
    fn set(&self, version: Version, task: &Value) -> Value {
        let mut config = self.config(version);
        match version {
            Version::V1 => {
                config["taskId"] = task.clone();
                config
            }
            Version::V03 => json!({"taskId": task, "pushNotificationConfig": config}),
        }
    }
}

/// Parameters by the protocol's names, of either version, as the inputs of a
/// tool have them; and those that have no place there.
fn by_our_names(
    does: Does,
    mut said: Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    let mut known = Map::new();
    let mut of_address = matches!(does, Does::SetCall | Does::GetCall | Does::DropCall);
    if let Some(Value::Object(config)) = said.remove("pushNotificationConfig") {
        for (n, v) in config {
            said.entry(n).or_insert(v);
        }
    }
    // The address is `id` in 1.0; in 0.3 that is the task.
    if let Some(id) = said.remove("pushNotificationConfigId") {
        known.insert("id".into(), id);
        of_address = false;
    }
    let task = said.remove("taskId").or_else(|| {
        let its = !of_address || does != Does::SetCall;
        its.then(|| said.remove("id")).flatten()
    });
    if let Some(task) = task {
        known.insert("task".into(), task);
    }
    if of_address {
        if let Some(id) = said.remove("id") {
            known.insert("id".into(), id);
        }
    }
    let names: &[(&str, &str)] = match does {
        Does::Get => &[("historyLength", "history")],
        Does::List => &[
            ("contextId", "context"),
            ("status", "state"),
            ("statusTimestampAfter", "since"),
            ("historyLength", "history"),
            ("pageSize", "most"),
        ],
        Does::Cancel => &[("metadata", "metadata")],
        Does::SetCall => &[("url", "url"), ("token", "token")],
        _ => &[],
    };
    for (theirs, ours) in names {
        if let Some(v) = said.remove(*theirs) {
            known.insert(ours.to_string(), v);
        }
    }
    known.retain(|_, v| !v.is_null());
    (known, said)
}

/// With what a program says besides, by names of the protocol that no input
/// has.
pub fn with_its_own(
    does: Does,
    version: Version,
    mut out: Value,
    own: &Map<String, Value>,
) -> Value {
    let at = match (does, version) {
        (Does::SetCall, Version::V03) => &mut out["pushNotificationConfig"],
        _ => &mut out,
    };
    for (n, v) in own {
        at[n] = v.clone();
    }
    out
}

/// The parameters of a call that says nothing: which task, which of them all.
pub fn params(
    does: Does,
    version: Version,
    known: &Map<String, Value>,
    back: Option<&CallBack>,
) -> Value {
    let v1 = version == Version::V1;
    let mut out = Map::new();
    let task = known.get("task").cloned().unwrap_or(Value::Null);
    let mut put = |name: &str, from: &str| {
        if let Some(v) = known.get(from) {
            out.insert(name.into(), v.clone());
        }
    };
    match does {
        Does::Get => {
            put("id", "task");
            put("historyLength", "history");
        }
        Does::Follow => put("id", "task"),
        Does::Cancel => {
            put("id", "task");
            put("metadata", "metadata");
        }
        Does::List => {
            put("contextId", "context");
            put("statusTimestampAfter", "since");
            put("historyLength", "history");
            if let Some(s) = known.get("state").and_then(Value::as_str) {
                out.insert("status".into(), json!(state_in(version, s)));
            }
            out.insert("includeArtifacts".into(), json!(true));
        }
        Does::SetCall => return back.map_or(Value::Null, |b| b.set(version, &task)),
        Does::GetCall | Does::DropCall => {
            put(if v1 { "taskId" } else { "id" }, "task");
            put(if v1 { "id" } else { "pushNotificationConfigId" }, "id");
        }
        Does::ListCalls => put(if v1 { "taskId" } else { "id" }, "task"),
        Does::Send | Does::Stream | Does::Card => {}
    }
    Value::Object(out)
}

/// The parameters of one that says something: `parts` is what, in the words
/// of 1.0.
pub fn message(
    version: Version,
    id: &str,
    parts: Vec<Value>,
    known: &Map<String, Value>,
    back: Option<&CallBack>,
) -> Value {
    let mut message = json!({"messageId": id, "role": "ROLE_USER", "parts": parts});
    for (to, from) in [
        ("taskId", "task"),
        ("contextId", "context"),
        ("referenceTaskIds", "refers"),
        ("extensions", "extensions"),
        ("metadata", "message_metadata"),
    ] {
        if let Some(v) = known.get(from) {
            message[to] = v.clone();
        }
    }
    let mut how = Map::new();
    if let Some(v) = known.get("accepts") {
        how.insert("acceptedOutputModes".into(), v.clone());
    }
    if let Some(v) = known.get("history") {
        how.insert("historyLength".into(), v.clone());
    }
    let mut out = match version {
        Version::V1 => {
            how.insert("returnImmediately".into(), json!(true));
            if let Some(b) = back {
                how.insert("taskPushNotificationConfig".into(), b.config(version));
            }
            json!({"message": message})
        }
        Version::V03 => {
            how.insert("blocking".into(), json!(false));
            if let Some(b) = back {
                how.insert("pushNotificationConfig".into(), b.config(version));
            }
            json!({"message": message_down(&message)})
        }
    };
    out["configuration"] = Value::Object(how);
    if let Some(v) = known.get("metadata") {
        out["metadata"] = v.clone();
    }
    out
}

/// The same where the program says them itself, whole: in the words of either
/// version, and sent in those of the one that is spoken. What it leaves out
/// that every message has, it is given.
pub fn own(
    version: Version,
    id: &str,
    said: &Map<String, Value>,
    back: Option<&CallBack>,
) -> Result<Value, String> {
    let mut out = Value::Object(said.clone());
    let message = said.get("message").and_then(Value::as_object);
    let parts = message.and_then(|m| m.get("parts")?.as_array().filter(|p| !p.is_empty()));
    let (Some(message), Some(parts)) = (message, parts) else {
        return Err("it holds no message, which is sent: `{\"message\": {\"parts\": [{\"text\": \"...\"}]}}`".into());
    };
    let mut message = message.clone();
    if message.get("messageId").is_none_or(Value::is_null) {
        message.insert("messageId".into(), json!(id));
    }
    let agent = matches!(
        message.get("role").and_then(Value::as_str),
        Some("agent" | "ROLE_AGENT")
    );
    let (role, parts): (_, Vec<Value>) = match version {
        Version::V1 => {
            message.remove("kind");
            let up = |p: &Value| match p["kind"].is_string() {
                true => super::part_up(p),
                false => p.clone(),
            };
            let role = if agent { "ROLE_AGENT" } else { "ROLE_USER" };
            (role, parts.iter().map(up).collect())
        }
        Version::V03 => {
            message.insert("kind".into(), json!("message"));
            let down = |p: &Value| match p["kind"].is_string() {
                true => p.clone(),
                false => super::part_down(p),
            };
            let role = if agent { "agent" } else { "user" };
            (role, parts.iter().map(down).collect())
        }
    };
    message.insert("role".into(), json!(role));
    message.insert("parts".into(), json!(parts));
    out["message"] = Value::Object(message);
    let mut how = (said
        .get("configuration")
        .and_then(Value::as_object)
        .cloned())
    .unwrap_or_default();
    let (now, waits) = (how.remove("returnImmediately"), how.remove("blocking"));
    let now = (now.and_then(|v| v.as_bool())).or(waits.and_then(|v| v.as_bool()).map(|w| !w));
    let (told, other) = ("taskPushNotificationConfig", "pushNotificationConfig");
    let theirs = how.remove(told).or_else(|| how.remove(other));
    let theirs = theirs.or_else(|| back.map(|b| b.config(version)));
    let now = now.unwrap_or(true);
    let to = match version {
        Version::V1 => {
            how.insert("returnImmediately".into(), json!(now));
            told
        }
        Version::V03 => {
            how.insert("blocking".into(), json!(!now));
            other
        }
    };
    if let Some(v) = theirs {
        how.insert(to.into(), v);
    }
    out["configuration"] = Value::Object(how);
    Ok(out)
}

/// The header that says which extensions of the protocol a message uses, as
/// an agent asks for beside the message itself.
pub fn extensions(version: Version, params: &Value) -> Option<(&'static str, String)> {
    let all = params["message"]["extensions"].as_array()?;
    let all: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
    let name = match version {
        Version::V1 => "a2a-extensions",
        Version::V03 => "x-a2a-extensions",
    };
    (!all.is_empty()).then(|| (name, all.join(", ")))
}

/// What came of one address, by a program's names for it. Never the token.
pub fn address(of: &Value) -> Value {
    let inner = match &of["pushNotificationConfig"] {
        Value::Null => of,
        inner => inner,
    };
    json!({"id": inner["id"], "task": of["taskId"], "url": inner["url"]})
}

/// One answer, or one event of a stream, in the words of 1.0: `{"task"}`,
/// `{"message"}`, `{"statusUpdate"}` or `{"artifactUpdate"}`.
pub fn heard(one: &Value) -> Value {
    for k in ["task", "message", "statusUpdate", "artifactUpdate"] {
        if one[k].is_object() {
            return one.clone();
        }
    }
    match one["kind"].as_str() {
        Some("message") => json!({"message": message_up(one)}),
        Some("status-update") => {
            json!({"statusUpdate": {"taskId": one["taskId"], "contextId": one["contextId"],
                "status": status_with(&one["status"], false), "metadata": one["metadata"]}})
        }
        Some("artifact-update") => {
            json!({"artifactUpdate": {"taskId": one["taskId"], "contextId": one["contextId"],
                "artifact": super::artifact_with(&one["artifact"], super::part_up),
                "append": one["append"], "lastChunk": one["lastChunk"], "metadata": one["metadata"]}})
        }
        Some("task") => json!({"task": task_with(one, false)}),
        // A task of 1.0 stands alone in some answers.
        _ if one["id"].is_string() => json!({"task": one}),
        _ => Value::Null,
    }
}

/// How a task stands, from all that was heard of it, one event after the
/// other.
#[derive(Debug, Default, Clone)]
pub struct Gathered {
    task: Value,
    message: Value,
    /// Every event by itself, where somebody reads them.
    events: Option<Vec<Value>>,
}

/// Events of one stream that are kept, at most.
pub const EVENTS: usize = 10_000;

impl Gathered {
    /// One that keeps each event too, if so.
    pub fn with_events(kept: bool) -> Gathered {
        Gathered {
            events: kept.then(Vec::new),
            ..Default::default()
        }
    }

    /// What it says when it is asked anew: that is how it stands now.
    pub fn again(&mut self, one: &Value) {
        (self.task, self.message) = (Value::Null, Value::Null);
        self.add(one);
    }

    /// The events so far, in their order.
    pub fn events(&self) -> Option<&[Value]> {
        self.events.as_deref()
    }

    pub fn add(&mut self, one: &Value) {
        let one = heard(one);
        // (One that is asked for again and again and stands as it did says
        // nothing new.)
        if let Some(all) = self.events.as_mut().filter(|_| one.is_object()) {
            if all.last() != Some(&one) && all.len() <= EVENTS {
                all.push(one.clone());
            }
        }
        if one["task"].is_object() {
            self.task = one["task"].clone();
        } else if one["message"].is_object() {
            // Of a task, it is what it says as it goes.
            match self.task.is_object() {
                true => self.task["status"]["message"] = one["message"].clone(),
                false => self.message = one["message"].clone(),
            }
        } else if one["statusUpdate"].is_object() {
            let u = &one["statusUpdate"];
            self.is_of(u);
            self.task["status"] = u["status"].clone();
        } else if one["artifactUpdate"].is_object() {
            let u = &one["artifactUpdate"];
            self.is_of(u);
            self.grow(&u["artifact"], u["append"] == true);
        }
    }

    fn is_of(&mut self, u: &Value) {
        if !self.task.is_object() {
            self.task = json!({"id": u["taskId"], "contextId": u["contextId"],
                "status": {"state": "TASK_STATE_WORKING"}});
        }
    }

    /// More of what it hands over: a text goes on where the last one ended.
    fn grow(&mut self, a: &Value, append: bool) {
        if !self.task["artifacts"].is_array() {
            self.task["artifacts"] = json!([]);
        }
        let Some(all) = self.task["artifacts"].as_array_mut() else {
            return;
        };
        let same = |x: &&mut Value| x["artifactId"] == a["artifactId"];
        let Some(had) = all.iter_mut().find(same) else {
            return all.push(a.clone());
        };
        if !append {
            *had = a.clone();
            return;
        }
        let more = a["parts"].as_array().cloned().unwrap_or_default();
        let Some(parts) = had["parts"].as_array_mut() else {
            had["parts"] = json!(more);
            return;
        };
        for p in more {
            let on = p["text"].as_str().zip(parts.last_mut());
            match on.and_then(|(t, last)| Some((t, last["text"].as_str()?.to_string(), last))) {
                Some((t, begun, last)) => last["text"] = json!(begun + t),
                None => parts.push(p),
            }
        }
    }

    /// The name it has there, once it is known.
    pub fn id(&self) -> Option<&str> {
        self.task["id"].as_str().filter(|i| !i.is_empty())
    }

    pub fn state(&self) -> &str {
        self.task["status"]["state"].as_str().unwrap_or("")
    }

    /// The words of what it hands over, as far as they came, and what it
    /// says while it works.
    pub fn said(&self) -> (String, String) {
        let text = super::client::text_of;
        if !self.task.is_object() {
            return (text(&self.message["parts"]), String::new());
        }
        let handed = self.task["artifacts"]
            .as_array()
            .is_some_and(|a| !a.is_empty());
        let words = match handed || self.state() == "TASK_STATE_COMPLETED" {
            true => text(&json!(super::client::handed(&self.task))),
            false => String::new(),
        };
        let works = match at_rest(self.state()) {
            true => String::new(),
            false => text(&self.task["status"]["message"]["parts"]),
        };
        (words, works)
    }

    /// Whether nothing more comes until somebody says something: it is over,
    /// or it asks.
    pub fn rests(&self) -> bool {
        self.message.is_object() && !self.task.is_object() || at_rest(self.state())
    }

    /// `{"task"}` or `{"message"}`; nothing when nothing was heard.
    pub fn whole(self) -> Option<Value> {
        match (self.task.is_object(), self.message.is_object()) {
            (true, _) => Some(json!({"task": self.task})),
            (_, true) => Some(json!({"message": self.message})),
            _ => None,
        }
    }
}

fn at_rest(state: &str) -> bool {
    super::is_over(state) || asks(state)
}

/// Whether it waits for whoever began it.
pub fn asks(state: &str) -> bool {
    matches!(
        state,
        "TASK_STATE_INPUT_REQUIRED" | "TASK_STATE_AUTH_REQUIRED"
    )
}

/// The parts that say how it stands: what it handed over, or why it stopped.
fn telling(one: &Value) -> Vec<Value> {
    if let Some(parts) = one["message"]["parts"].as_array() {
        return parts.clone();
    }
    let task = &one["task"];
    let said = task["status"]["message"]["parts"].as_array();
    let state = task["status"]["state"].as_str().unwrap_or("");
    match said {
        Some(said) if at_rest(state) && state != "TASK_STATE_COMPLETED" => said.clone(),
        _ => super::client::handed(task),
    }
}

/// What was heard, as a `RemoteTask`: `keep` gives the path of a file.
pub fn as_task(
    one: &Value,
    keep: impl Fn(&Value) -> Option<Result<Value, String>>,
) -> Result<Value, String> {
    // An event alone, of one who is called back.
    let mut all = Gathered::default();
    all.add(one);
    let whole = all
        .whole()
        .ok_or("it answered with no task and no message")?;
    let parts = telling(&whole);
    let (id, context, state) = match whole["message"].is_object() {
        true => (json!(""), &whole["message"]["contextId"], "completed"),
        false => {
            let t = &whole["task"];
            let state = t["status"]["state"].as_str().unwrap_or("");
            let id = t["id"].as_str().unwrap_or("");
            (json!(id), &t["contextId"], word_of(state))
        }
    };
    let context = context.as_str().filter(|c| !c.is_empty());
    let data: Vec<Value> = parts
        .iter()
        .filter(|p| !p["data"].is_null())
        .map(|p| super::whole(&p["data"]))
        .collect();
    let files = parts
        .iter()
        .filter_map(keep)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"id": id, "context": context, "state": state,
        "text": super::client::text_of(&json!(parts)), "data": data, "files": files}))
}

/// What an agent that calls back says: which event it is (how far the task
/// is, `artifact` for something it hands over, `message` for what it says
/// with no task) and the task, as far as the call says how it stands. A file
/// is there by its address alone: one that is sent whole is read with the
/// task.
pub fn news(body: &Value) -> Result<(String, Value), String> {
    let one = heard(body);
    let task = as_task(&one, |p| p["url"].is_string().then(|| Ok(p["url"].clone())));
    let task =
        task.map_err(|_| "it holds no news of a task, as Agent2Agent has them".to_string())?;
    let name = match () {
        _ if one["artifactUpdate"].is_object() => ARTIFACT,
        _ if one["message"].is_object() => MESSAGE,
        _ => task["state"].as_str().unwrap_or("unknown"),
    };
    Ok((name.to_string(), task))
}

const ARTIFACT: &str = "artifact";
const MESSAGE: &str = "message";

/// The events there are.
pub fn all_news() -> Vec<String> {
    let mut all = states();
    all.extend([ARTIFACT.into(), MESSAGE.into()]);
    all
}

/// What a test says an agent told, as the agent would say it: a `RemoteTask`,
/// or the news as the protocol has them already.
pub fn as_news(event: &str, v: Value) -> Value {
    let theirs = [
        "task",
        "message",
        "statusUpdate",
        "artifactUpdate",
        "status",
        "kind",
    ];
    if !v.is_object() || theirs.iter().any(|k| !v[*k].is_null()) {
        return v;
    }
    let mut parts = vec![];
    if let Some(t) = v["text"].as_str().filter(|t| !t.is_empty()) {
        parts.push(json!({ "text": t }));
    }
    let many = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    parts.extend(many("data").into_iter().map(|d| json!({ "data": d })));
    parts.extend(many("files").into_iter().map(|u| json!({ "url": u })));
    let state = state_in(Version::V1, v["state"].as_str().unwrap_or(event));
    if event == MESSAGE {
        return json!({"message": {"contextId": v["context"], "role": "ROLE_AGENT", "parts": parts}});
    }
    let handed = json!({"artifactId": "1", "parts": parts});
    if event == ARTIFACT {
        return json!({"artifactUpdate": {"taskId": v["id"], "contextId": v["context"], "artifact": handed}});
    }
    let mut task = json!({"id": v["id"], "contextId": v["context"], "status": {"state": state}});
    match parts.is_empty() {
        true => {}
        // As `telling` reads them.
        false if at_rest(&state) && state != "TASK_STATE_COMPLETED" => {
            task["status"]["message"] = json!({"role": "ROLE_AGENT", "parts": parts});
        }
        false => task["artifacts"] = json!([handed]),
    }
    json!({ "task": task })
}

/// The programs this process serves, by their folders, and where each is
/// reached from outside: `https://desk.example/members/claims`.
fn reached() -> std::sync::MutexGuard<'static, std::collections::HashMap<std::path::PathBuf, String>>
{
    use std::sync::{Mutex, OnceLock};
    static ALL: OnceLock<Mutex<std::collections::HashMap<std::path::PathBuf, String>>> =
        OnceLock::new();
    let all = ALL.get_or_init(Default::default).lock();
    all.unwrap_or_else(|e| e.into_inner())
}

pub fn served(root: &std::path::Path, at: String) {
    reached().insert(root.to_path_buf(), at);
}

pub fn served_at(root: Option<&std::path::Path>) -> Option<String> {
    reached().get(root?).cloned()
}

/// Why a call of the protocol gave nothing.
#[derive(Debug)]
pub enum No {
    /// The agent's own word: an error of the protocol, whole.
    Said { code: i64, body: Value },
    /// Nothing of the protocol came: what is told of it.
    Broke(String),
}

impl No {
    pub fn said(error: &Value) -> No {
        No::Said {
            code: error["code"].as_f64().unwrap_or(0.0) as i64,
            body: super::whole(error),
        }
    }

    /// Whether it does no such thing as it was asked to, and so did nothing.
    pub fn unknown(code: i64) -> bool {
        matches!(code, -32004 | -32601)
    }
}

/// The status of HTTP that says what an error of the protocol does, so that a
/// program reads it as that of any service.
pub fn http(code: i64) -> u16 {
    match code {
        -32001 | -32007 => 404,
        -32002 => 409,
        -32003 | -32004 | -32601 => 501,
        -32005 => 415,
        -32006 => 502,
        -32600 | -32602 | -32700 | -32009 => 400,
        _ => 500,
    }
}

/// The two types, in a program that names one of them.
pub fn derive_types(file: &mut File) -> Vec<String> {
    if !file.asked.contains(TASK) && !file.asked.contains(STATE) {
        return vec![];
    }
    let some = |t: Type| Type::Optional(Box::new(t));
    let many = |t: Type| Type::List(Box::new(t));
    let fields = vec![
        (
            "id",
            Type::Text,
            "its name there: empty, of an agent that answered at once and began no task",
        ),
        (
            "context",
            some(Type::Text),
            "the conversation it is part of: given to the next message, the agent goes on in it",
        ),
        ("state", Type::Named(STATE.into()), "how far it is"),
        (
            "text",
            Type::Text,
            "in words, what it handed over; of one that asks or failed, what it asks or why",
        ),
        ("data", many(Type::Json), "the values in it"),
        ("files", many(Type::File), "the files in it"),
    ];
    let own = |file: &File, name: &str| file.types.iter().any(|t| t.name == name);
    let made = |name: &str| TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: name.to_string(),
        params: vec![],
        labels: vec![],
        origin: None,
        fields: vec![],
        docs: vec![],
        choices: vec![],
        untrusted: vec![],
        variants: vec![],
        line: 0,
    };
    if own(file, TASK) {
        return vec![];
    }
    if !own(file, STATE) {
        file.types.push(TypeDecl {
            held: Default::default(),
            choices: states(),
            ..made(STATE)
        });
    }
    file.types.push(TypeDecl {
        held: Default::default(),
        docs: (fields.iter())
            .map(|(n, _, d)| (n.to_string(), d.to_string()))
            .collect(),
        fields: fields
            .into_iter()
            .map(|(n, t, _)| (n.to_string(), t))
            .collect(),
        ..made(TASK)
    });
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_comes_in_pieces_is_one() {
        let mut all = Gathered::default();
        let piece = |t: &str, append: bool| {
            json!({"artifactUpdate": {"taskId": "t", "contextId": "c",
            "artifact": {"artifactId": "a", "parts": [{"text": t}]}, "append": append}})
        };
        all.add(&json!({"task": {"id": "t", "contextId": "c", "status": {"state": "TASK_STATE_SUBMITTED"}}}));
        all.add(&piece("Eleven ", false));
        all.add(&piece("cups", true));
        assert!(!all.rests());
        all.add(&json!({"statusUpdate": {"taskId": "t", "contextId": "c", "status": {"state": "TASK_STATE_COMPLETED"}}}));
        assert!(all.rests());
        let t = as_task(&all.whole().unwrap(), |_| None).unwrap();
        assert_eq!(
            t,
            json!({"id": "t", "context": "c", "state": "completed", "text": "Eleven cups", "data": [], "files": []})
        );
    }

    #[test]
    fn an_event_of_the_older_version_is_read() {
        let mut all = Gathered::default();
        all.add(&json!({"kind": "status-update", "taskId": "t", "contextId": "c", "final": true,
            "status": {"state": "input-required", "message": {"kind": "message", "role": "agent", "messageId": "m",
                "parts": [{"kind": "text", "text": "Which size?"}]}}}));
        assert!(all.rests());
        let t = as_task(&all.whole().unwrap(), |_| None).unwrap();
        assert_eq!(
            (&t["state"], &t["text"]),
            (&json!("input-required"), &json!("Which size?"))
        );
        assert_eq!(
            address(
                &json!({"taskId": "t", "pushNotificationConfig": {"id": "x", "url": "u", "token": "s"}})
            ),
            json!({"id": "x", "task": "t", "url": "u"})
        );
    }

    #[test]
    fn what_a_call_is_given_has_its_place_in_each_version() {
        let known = |v: Value| v.as_object().cloned().unwrap();
        let back = CallBack {
            id: None,
            url: "https://desk.example/told".into(),
            token: Some("k".into()),
        };
        let one = known(json!({"task": "t"}));
        assert_eq!(
            params(Does::Get, Version::V1, &one, None),
            json!({"id": "t"})
        );
        assert_eq!(
            params(
                Does::GetCall,
                Version::V1,
                &known(json!({"task": "t", "id": "x"})),
                None
            ),
            json!({"taskId": "t", "id": "x"})
        );
        assert_eq!(
            params(
                Does::GetCall,
                Version::V03,
                &known(json!({"task": "t", "id": "x"})),
                None
            ),
            json!({"id": "t", "pushNotificationConfigId": "x"})
        );
        assert_eq!(
            params(Does::SetCall, Version::V03, &one, Some(&back)),
            json!({"taskId": "t", "pushNotificationConfig": {"url": "https://desk.example/told", "token": "k",
                "authentication": {"schemes": ["Bearer"], "credentials": "k"}}})
        );
        let of = known(json!({"context": "c", "state": "input-required"}));
        assert_eq!(
            params(Does::List, Version::V1, &of, None),
            json!({"contextId": "c", "status": "TASK_STATE_INPUT_REQUIRED", "includeArtifacts": true})
        );
        let said = message(
            Version::V03,
            "m",
            vec![json!({"text": "hi"})],
            &known(json!({"context": "c"})),
            None,
        );
        assert_eq!(said["message"]["contextId"], "c");
        assert_eq!(said["message"]["parts"][0]["kind"], "text");
        assert_eq!(said["configuration"]["blocking"], false);
    }
}
