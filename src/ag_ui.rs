//! Agent User Interaction (<https://docs.ag-ui.com>): the protocol a page and
//! an agent speak, for the front ends that are written to it (CopilotKit and
//! others). `ag_ui: yes` in an `expose` lets such a page talk to the workflow
//! at the endpoint's own address (`serve.rs` holds the door; what is said
//! through it is worded here).
//!
//! What a page sends begins a run, or answers what one asked; what comes back
//! is the run as it goes, in the protocol's events. The page's run ends where
//! the workflow's asks its caller something: the next one goes on with it.

use crate::ast::{Expose, File, Param, Type, Workflow};
use serde_json::{json, Map, Value};

/// Whether a body is what such a page sends.
pub fn is(body: &Value) -> bool {
    body["threadId"].is_string() && body["messages"].is_array()
}

/// What is wrong with `ag_ui: yes` on a workflow.
pub fn wrong(file: &File, wf: &Workflow, e: &Expose) -> Option<String> {
    let known = crate::endpoint::caller_inputs(file, wf, e);
    let hears = known
        .iter()
        .any(|p| is_talk(&p.ty, file) || file.solid(&p.ty) == &Type::Text || p.name == "state");
    (!hears).then(|| {
        format!(
            "`ag_ui: yes`: a page sends what was said to it, and `{}` has no input that takes it: a `Text` for what the person says, a list of `role` and `text` for what was said before, or `state`",
            wf.name
        )
    })
}

/// What is wrong with `page: chat` on a workflow.
pub fn forgets(file: &File, wf: &Workflow, e: &Expose) -> Option<String> {
    let hears = Hears::of(file, wf, e);
    let lacks = match (&hears.message, &hears.thread, &hears.talk) {
        (None, ..) => "takes what the person says: a `Text`",
        // (One that takes it and does not read it is let be: it says so.)
        (_, None, None) => "tells it what was said before: `thread: Text`, the name of the conversation (the key of a `session`), or a list of turns, records of `user` and `assistant`, or of `role` (\"user\" or \"assistant\") and `text`. Where each message is to stand on its own, `thread: Text` says so when nothing reads it",
        _ => return None,
    };
    Some(format!(
        "`page: chat`: each message begins a run, and `{}` has no input that {lacks}",
        wf.name
    ))
}

/// The inputs of a workflow that a conversation is heard by.
pub struct Hears {
    /// What the person said last: the first text that must be given, or else
    /// the first text.
    pub message: Option<String>,
    /// `thread: Text`: the name of the conversation.
    pub thread: Option<String>,
    /// What was said before it: its name, and whether each is a `role` and a
    /// `text` (or a `user` and an `assistant`).
    pub talk: Option<(String, bool)>,
}

impl Hears {
    pub fn of(file: &File, wf: &Workflow, e: &Expose) -> Hears {
        let known = crate::endpoint::caller_inputs(file, wf, e);
        let texts = || {
            known.iter().filter(|p| {
                file.solid(&p.ty) == &Type::Text
                    && !["state", "context", "thread"].contains(&p.name.as_str())
            })
        };
        let must = texts().find(|p| p.default.is_none() && !matches!(p.ty, Type::Optional(_)));
        let talk = known.iter().find(|p| is_talk(&p.ty, file));
        let thread =
            (known.iter()).find(|p| p.name == "thread" && file.solid(&p.ty) == &Type::Text);
        Hears {
            message: must.or_else(|| texts().next()).map(|p| p.name.clone()),
            thread: thread.map(|p| p.name.clone()),
            talk: talk.map(|p| (p.name.clone(), by_role(&p.ty, file))),
        }
    }

    /// The same, for the page.
    pub fn card(&self) -> Value {
        let talk = |(name, by_role): &(String, bool)| json!({"name": name, "by_role": by_role});
        json!({"message": self.message, "thread": self.thread, "talk": self.talk.as_ref().map(talk)})
    }
}

/// Whether a list of turns is one of records with a `role`.
fn by_role(ty: &Type, file: &File) -> bool {
    let Type::List(item) = file.solid(ty) else {
        return false;
    };
    let Type::Named(n) = file.under(item) else {
        return false;
    };
    (file.type_decl(n)).is_some_and(|d| d.fields.iter().any(|(f, _)| f == "role"))
}

fn is_talk(ty: &Type, file: &File) -> bool {
    crate::history::problem(file.solid(ty), file).is_none()
}

/// The text of a message: its words, or those among its parts.
fn words(m: &Value) -> String {
    match &m["content"] {
        Value::String(t) => t.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The files of a message, as the parts another agent would send them in.
fn files(m: &Value) -> Vec<Value> {
    let mut out = vec![];
    for p in m["content"].as_array().into_iter().flatten() {
        let named = |k: &str| p[k].as_str().or(p["metadata"][k].as_str());
        let name = named("filename").or(named("name")).unwrap_or("");
        let from = &p["source"];
        let (raw, url) = match from["type"].as_str() {
            Some("data") => (from["value"].as_str(), None),
            Some("url") => (None, from["value"].as_str()),
            // The form before it: a part that holds its bytes itself.
            _ if p["type"] == "binary" => (p["data"].as_str(), p["url"].as_str()),
            _ => continue,
        };
        match (raw, url) {
            (Some(raw), _) => out.push(json!({"raw": raw, "filename": name})),
            (_, Some(url)) => out.push(json!({"url": url, "filename": name})),
            _ => {}
        }
    }
    out
}

/// What was said, in the records the workflow takes it in.
fn talk(ty: &Type, file: &File, said: &[Value]) -> Value {
    let said: Vec<(bool, String)> = said
        .iter()
        .filter(|m| m["role"] == "user" || m["role"] == "assistant")
        .map(|m| (m["role"] == "assistant", words(m)))
        .filter(|(_, t)| !t.trim().is_empty())
        .collect();
    if by_role(ty, file) {
        return said
            .into_iter()
            .map(|(agent, t)| json!({"role": crate::history::side(agent), "text": t}))
            .collect();
    }
    let mut turns: Vec<Value> = vec![];
    for (agent, t) in said {
        match turns.last_mut() {
            Some(last) if agent && last["assistant"] == "" => last["assistant"] = json!(t),
            _ if agent => turns.push(json!({"user": "", "assistant": t})),
            _ => turns.push(json!({"user": t, "assistant": ""})),
        }
    }
    turns.into()
}

/// The inputs of the workflow, from what the page sends: what the person said
/// last goes in its text, what was said before in its list of turns, `state`,
/// `context` and `thread` in the inputs of these names, and what the page
/// forwards (`forwardedProps`) in those it names.
pub fn inputs(file: &File, wf: &Workflow, e: &Expose, body: &Value) -> Result<Value, String> {
    let known = crate::endpoint::caller_inputs(file, wf, e);
    let mut given = Map::new();
    for p in &known {
        let v = &body["forwardedProps"][&p.name];
        if !v.is_null() {
            given.insert(p.name.clone(), v.clone());
        }
    }
    let empty = |v: &Value| match v {
        Value::Null => true,
        Value::Object(m) => m.is_empty(),
        _ => false,
    };
    let may_wait = |p: &Param| p.default.is_some() || matches!(p.ty, Type::Optional(_));
    for p in &known {
        let v = match p.name.as_str() {
            "state" if !(empty(&body["state"]) && may_wait(p)) => body["state"].clone(),
            "context" if body["context"].is_array() => match file.solid(&p.ty) {
                Type::Text => json!(told(&body["context"])),
                _ => body["context"].clone(),
            },
            "thread" if file.solid(&p.ty) == &Type::Text => body["threadId"].clone(),
            _ => continue,
        };
        given.entry(p.name.clone()).or_insert(v);
    }
    let said: Vec<Value> = body["messages"].as_array().cloned().unwrap_or_default();
    let last = said.iter().rposition(|m| m["role"] == "user");
    let free = |p: &&&Param, given: &Map<String, Value>| {
        file.solid(&p.ty) == &Type::Text && !given.contains_key(&p.name)
    };
    let takes = known
        .iter()
        .filter(|p| free(p, &given))
        .find(|p| p.default.is_none())
        .or_else(|| known.iter().find(|p| free(p, &given)));
    let mut before = said.len();
    if let (Some(p), Some(last)) = (takes, last) {
        let text = words(&said[last]);
        if !text.trim().is_empty() {
            given.insert(p.name.clone(), json!(text));
            before = last;
        }
    }
    if let Some(p) = known.iter().find(|p| is_talk(&p.ty, file)) {
        if !given.contains_key(&p.name) {
            given.insert(p.name.clone(), talk(&p.ty, file, &said[..before]));
        }
    }
    let sent = last.map_or(vec![], |i| files(&said[i]));
    if sent.is_empty() {
        return Ok(Value::Object(given));
    }
    let mut parts = sent;
    parts.push(json!({"data": given}));
    crate::a2a::inputs(file, wf, e, &json!({"parts": parts})).map_err(|f| f.why)
}

/// What the page says of itself (`context`), as a text.
fn told(context: &Value) -> String {
    let one = |c: &Value| {
        let value = crate::expr::text(&c["value"]);
        match c["description"].as_str().filter(|d| !d.is_empty()) {
            Some(d) => format!("{d}: {value}"),
            None => value,
        }
    };
    let all: Vec<String> = context.as_array().into_iter().flatten().map(one).collect();
    all.join("\n")
}

// ---- what a run asks ----

/// The name of a question to the page: the run, the question, and which
/// asking of it.
fn name(run: &str, ask: &Value) -> String {
    format!(
        "{run}:{}:{}",
        ask["ask"].as_str().unwrap_or(""),
        ask["n"].as_u64().unwrap_or(0)
    )
}

/// What the page says of one question.
pub struct Said {
    pub ask: String,
    pub n: u64,
    pub how: How,
}

pub enum How {
    /// The person's answer.
    Answer(Value),
    /// The person went away from it.
    Leaves,
    /// What a tool of the page gave, and whether it failed.
    Tool(String, bool),
}

/// What the page answers, of one run: the questions it was left with
/// (`resume`), and the calls it was given to do, the last of its messages.
/// None: it says something new.
pub fn answers(body: &Value) -> Result<Option<(String, Vec<Said>)>, String> {
    let mut out: Vec<(String, Said)> = vec![];
    let mut add = |id: &str, how: How| -> bool {
        let mut parts = id.rsplitn(3, ':');
        let (n, ask, run) = (parts.next(), parts.next(), parts.next());
        let (Some(Ok(n)), Some(ask), Some(run)) = (n.map(str::parse), ask, run) else {
            return false;
        };
        let ask = ask.to_string();
        out.push((run.to_string(), Said { ask, n, how }));
        true
    };
    for r in body["resume"].as_array().into_iter().flatten() {
        let id = r["interruptId"].as_str().unwrap_or("");
        let how = match r["status"].as_str() {
            Some("cancelled") => How::Leaves,
            _ => How::Answer(r["payload"].clone()),
        };
        if !add(id, how) {
            return Err(format!("`resume`: no question is named \"{id}\""));
        }
    }
    let said = body["messages"].as_array().cloned().unwrap_or_default();
    for m in said.iter().rev().take_while(|m| m["role"] == "tool") {
        let id = m["toolCallId"].as_str().unwrap_or("");
        let failed = m["error"].as_str().filter(|t| !t.is_empty());
        let text = failed.map_or_else(|| words(m), str::to_string);
        if !add(id, How::Tool(text, failed.is_some())) {
            return Err(format!("no call is named \"{id}\""));
        }
    }
    let Some(run) = out.first().map(|(run, _)| run.clone()) else {
        return Ok(None);
    };
    if out.iter().any(|(r, _)| *r != run) {
        return Err("these answer questions of several runs: answer one run at a time".into());
    }
    Ok(Some((run, out.into_iter().map(|(_, s)| s).collect())))
}

/// An answer as the endpoint takes it (`{ask, n, answer, value}`), from what
/// the page says of an open question. None: it is left, and nothing of it can
/// be said no to.
pub fn answer(ask: &Value, how: &How) -> Option<Value> {
    let one = |answer: &str, value: Value| {
        Some(json!({"ask": ask["ask"], "n": ask["n"], "answer": answer, "value": value}))
    };
    let offers = |word: &str| {
        let all = ask["choices"].as_array();
        all.is_some_and(|c| c.iter().any(|c| c == word))
    };
    let may_refuse = offers("reject") || ask["context"]["declines"] == true;
    let provides = crate::mcp::provides(ask);
    let wants = ask["context"]["wants"].as_str().unwrap_or("Text");
    let wants = wants.trim_end_matches('?');
    match how {
        How::Leaves => may_refuse.then(|| one("reject", Value::Null)).flatten(),
        How::Tool(_, true) if provides && wants == "Bool" => one("provide", json!(false)),
        How::Tool(why, true) if may_refuse => one("reject", json!(why)),
        How::Tool(text, _) if provides && wants == "Text" => one("provide", json!(text)),
        How::Tool(text, _) => {
            let v = serde_json::from_str::<Value>(text);
            match (provides, wants) {
                // It was done: that is all most of a page's tools say.
                (true, "Bool") => one("provide", v.ok().filter(yes_or_no).unwrap_or(json!(true))),
                _ => answer(ask, &How::Answer(v.unwrap_or_else(|_| json!(text)))),
            }
        }
        How::Answer(v) if provides => {
            let said = if wants == "Bool" { yes(v) } else { None };
            // A value alone, or in the field its form has for it.
            let alone = || match v.as_object() {
                Some(m) if m.len() == 1 && m.contains_key("value") => v["value"].clone(),
                _ => v.clone(),
            };
            one("provide", said.map_or_else(alone, |b| json!(b)))
        }
        How::Answer(v) => {
            if let Some(word) = v.as_str().or(v["answer"].as_str()) {
                return one(word, v["value"].clone());
            }
            match yes(v) {
                Some(true) if offers("approve") => {
                    let mut said = one("approve", Value::Null)?;
                    if v["editedArgs"].is_object() {
                        said["edits"] = v["editedArgs"].clone();
                    }
                    Some(said)
                }
                Some(false) if offers("reject") => one("reject", v["reason"].clone()),
                _ => one("", Value::Null),
            }
        }
    }
}

fn yes_or_no(v: &Value) -> bool {
    v.is_boolean()
}

/// A yes or a no, alone or in one of the fields pages say it in.
fn yes(v: &Value) -> Option<bool> {
    let said = ["approved", "accepted", "confirmed", "value"];
    v.as_bool()
        .or_else(|| said.iter().find_map(|k| v[*k].as_bool()))
}

/// The form of the answer a question takes, as a JSON Schema of an object.
fn form(ask: &Value) -> Value {
    if crate::mcp::provides(ask) {
        let schema = match &ask["schema"] {
            Value::Null => json!({"type": "string"}),
            s => s.clone(),
        };
        return match schema["type"] == "object" {
            true => schema,
            false => {
                json!({"type": "object", "properties": {"value": schema}, "required": ["value"]})
            }
        };
    }
    if ask["choices"] == json!(["approve", "reject"]) {
        let mut form = json!({"type": "object", "required": ["approved"], "properties": {
            "approved": {"type": "boolean"},
            "reason": {"type": "string", "description": "Why not"},
        }});
        if ask["context"]["edits"] == true {
            form["properties"]["editedArgs"] =
                json!({"type": "object", "description": "What the call is to be made with"});
        }
        return form;
    }
    let mut form = json!({"type": "object", "required": ["answer"], "properties": {
        "answer": {"type": "string", "enum": ask["choices"]}}});
    if crate::mcp::with_words(ask) {
        form["properties"]["value"] =
            json!({"type": "string", "description": "What you have to say to them"});
    }
    form
}

// ---- a run, in the protocol's events ----

/// A message that is being written.
struct Writes {
    path: String,
    id: String,
    text: String,
}

/// Turns what a caller is told of a run into the events of the protocol.
pub struct Told {
    /// The page's names for the conversation and for this run of it.
    thread: Value,
    run: Value,
    /// The workflow's run.
    id: String,
    /// The conversation as the page has it, with what was added to it since.
    messages: Vec<Value>,
    /// The tools the page has.
    tools: Vec<String>,
    writes: Vec<Writes>,
    steps: Vec<String>,
    last: Option<String>,
    /// The run is over, or was told to be.
    pub over: bool,
}

impl Told {
    pub fn new(body: &Value, id: &str) -> Told {
        let tools = body["tools"].as_array().into_iter().flatten();
        let named = |v: &Value| match v {
            Value::String(t) if !t.is_empty() => v.clone(),
            _ => json!(id),
        };
        Told {
            thread: named(&body["threadId"]),
            run: named(&body["runId"]),
            id: id.to_string(),
            messages: body["messages"].as_array().cloned().unwrap_or_default(),
            tools: tools
                .filter_map(|t| t["name"].as_str())
                .map(String::from)
                .collect(),
            writes: vec![],
            steps: vec![],
            last: None,
            over: false,
        }
    }

    pub fn begins(&self) -> Value {
        json!({"type": "RUN_STARTED", "threadId": self.thread, "runId": self.run})
    }

    /// The run cannot be, or ended badly.
    pub fn fails(&mut self, why: &str, code: &str) -> Vec<Value> {
        self.over = true;
        let mut out = self.closing();
        out.push(json!({"type": "RUN_ERROR", "message": why, "code": code}));
        out
    }

    /// Ends what is open: a run of the protocol ends with nothing half said.
    fn closing(&mut self) -> Vec<Value> {
        let mut out = vec![];
        while !self.writes.is_empty() {
            out.extend(self.ends(0));
        }
        for s in std::mem::take(&mut self.steps) {
            out.push(json!({"type": "STEP_FINISHED", "stepName": s}));
        }
        out
    }

    /// The message at this place is whole, and part of the conversation.
    fn ends(&mut self, at: usize) -> Vec<Value> {
        let w = self.writes.remove(at);
        let ended = json!({"type": "TEXT_MESSAGE_END", "messageId": w.id});
        self.messages
            .push(json!({"id": w.id, "role": "assistant", "content": w.text}));
        self.last = Some(w.text);
        vec![ended]
    }

    /// A message with all its words at once.
    fn message(&mut self, id: &str, text: &str) -> Vec<Value> {
        if text.is_empty() {
            return vec![];
        }
        let id = format!("{}-{id}", self.id);
        self.messages
            .push(json!({"id": id, "role": "assistant", "content": text}));
        self.last = Some(text.to_string());
        vec![
            json!({"type": "TEXT_MESSAGE_START", "messageId": id, "role": "assistant"}),
            json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": id, "delta": text}),
            json!({"type": "TEXT_MESSAGE_END", "messageId": id}),
        ]
    }

    /// What was written here is no answer: the conversation without it.
    fn dropped(&mut self, at: usize) -> Vec<Value> {
        let w = self.writes.remove(at);
        vec![
            json!({"type": "TEXT_MESSAGE_END", "messageId": w.id}),
            json!({"type": "MESSAGES_SNAPSHOT", "messages": self.messages}),
        ]
    }

    /// One event of the run.
    pub fn event(&mut self, ev: &Value) -> Vec<Value> {
        let path = ev["path"].as_str().unwrap_or("");
        let at = self.writes.iter().position(|w| w.path == path);
        let attempt = ev["attempt"].as_u64().unwrap_or(0);
        match ev["type"].as_str().unwrap_or("") {
            "said" => match ev["name"].as_str() {
                Some(name) => vec![json!({"type": "CUSTOM", "name": name, "value": ev["value"]})],
                None => vec![json!({"type": "CUSTOM", "name": "said", "value": ev["text"]})],
            },
            "shown" => vec![json!({"type": "STATE_SNAPSHOT", "snapshot": ev["value"]})],
            // It goes on by itself once they have signed in there.
            "waiting" if ev["connect"].is_object() => {
                vec![json!({"type": "CUSTOM", "name": "connect", "value": ev["connect"]})]
            }
            "step" => {
                let step = ev["step"].as_str().unwrap_or("").to_string();
                let open = self.steps.iter().position(|s| *s == step);
                if ev["state"] == "started" {
                    if open.is_some() {
                        return vec![];
                    }
                    self.steps.push(step.clone());
                    return vec![json!({"type": "STEP_STARTED", "stepName": step})];
                }
                let mut out = match (&ev["result"], at) {
                    (Value::String(_), Some(at)) => self.ends(at),
                    // Of a model that gives its answer whole.
                    (Value::String(t), None) => self.message(path, t),
                    (Value::Null, _) => vec![],
                    (v, _) => vec![self.activity(ev, v)],
                };
                if let Some(i) = open {
                    self.steps.remove(i);
                    out.push(json!({"type": "STEP_FINISHED", "stepName": step}));
                }
                out
            }
            "token" => {
                let text = ev["text"].as_str().unwrap_or("");
                let mut out = vec![];
                let mut at = at;
                if let (Some(i), true) = (at, ev["begins"] == true) {
                    // The step begins its answer anew: what it wrote before a
                    // tool, or what a check refused, gives way to it.
                    out = self.dropped(i);
                    at = None;
                }
                if text.is_empty() {
                    return out;
                }
                let i = at.unwrap_or_else(|| {
                    let id = format!("{}-{path}-{attempt}-{}", self.id, ev["turn"]);
                    out.push(
                        json!({"type": "TEXT_MESSAGE_START", "messageId": id, "role": "assistant"}),
                    );
                    self.writes.push(Writes {
                        path: path.to_string(),
                        id,
                        text: String::new(),
                    });
                    self.writes.len() - 1
                });
                let w = &mut self.writes[i];
                w.text.push_str(text);
                out.push(json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": w.id, "delta": text}));
                out
            }
            "partial" => vec![self.activity(ev, &ev["value"])],
            "taken_back" => match at {
                Some(at) => self.dropped(at),
                None => vec![],
            },
            "done" => {
                let mut out = self.closing();
                let result = &ev["result"];
                if let Value::String(t) = result {
                    if self.last.as_deref().map(str::trim) != Some(t.trim()) {
                        out.extend(self.message("result", t));
                    }
                }
                out.push(json!({"type": "RUN_FINISHED", "threadId": self.thread,
                    "runId": self.run, "result": result, "outcome": {"type": "success"}}));
                self.over = true;
                out
            }
            "failed" => self.fails(&crate::expr::text(&ev["error"]), "failed"),
            "cancelled" => {
                let why = ev["reason"].as_str().filter(|r| !r.is_empty());
                self.fails(why.unwrap_or("the run was cancelled"), "cancelled")
            }
            _ => vec![],
        }
    }

    /// A result that is no text, as far as it has come: drawn by the page as
    /// what its step makes, each in place of the one before.
    fn activity(&self, ev: &Value, v: &Value) -> Value {
        let content = match v {
            Value::Object(_) => v.clone(),
            v => json!({"value": v}),
        };
        json!({"type": "ACTIVITY_SNAPSHOT", "replace": true, "content": content,
            "messageId": format!("{}-{}", self.id, ev["path"].as_str().unwrap_or("")),
            "activityType": ev["step"].as_str().unwrap_or("").split('[').next()})
    }

    /// Whether a question is a call of one of the page's tools: it has its name.
    fn is_tool(&self, ask: &Value) -> bool {
        self.tools
            .iter()
            .any(|t| ask["message"].as_str() == Some(t.as_str()))
    }

    /// Where the run waits for its caller: what it asks is the person's to
    /// say, or the page's own tools' to do, and the page's run ends there.
    pub fn asks(&mut self, asks: &[Value]) -> Vec<Value> {
        let mut out = self.closing();
        let (calls, asks): (Vec<&Value>, Vec<&Value>) = asks.iter().partition(|a| self.is_tool(a));
        for a in calls {
            let id = name(&self.id, a);
            let with = match crate::people::looked_at(&a["context"]) {
                Value::Null => json!({}),
                v @ Value::Object(_) => v.clone(),
                v => json!({"value": v}),
            };
            out.push(
                json!({"type": "TOOL_CALL_START", "toolCallId": id, "toolCallName": a["message"]}),
            );
            out.push(
                json!({"type": "TOOL_CALL_ARGS", "toolCallId": id, "delta": with.to_string()}),
            );
            out.push(json!({"type": "TOOL_CALL_END", "toolCallId": id}));
        }
        let left: Vec<Value> = asks
            .into_iter()
            .map(|a| {
                let yes = a["choices"] == json!(["approve", "reject"])
                    || a["context"]["wants"].as_str() == Some("Bool");
                json!({"id": name(&self.id, a),
                    "reason": if yes { "confirmation" } else { "input_required" },
                    "message": crate::mcp::worded(a, None), "responseSchema": form(a),
                    "metadata": {"leash": {"message": a["message"], "show": crate::people::looked_at(&a["context"])}}})
            })
            .collect();
        let outcome = match left.is_empty() {
            true => json!({"type": "success"}),
            false => json!({"type": "interrupt", "interrupts": left}),
        };
        out.push(
            json!({"type": "RUN_FINISHED", "threadId": self.thread, "runId": self.run,
            "outcome": outcome}),
        );
        self.over = true;
        out
    }

    /// The questions still open that the page says nothing of: all are to be
    /// answered at once, but for those its own tools do.
    pub fn unanswered<'a>(&self, open: &'a [Value], said: &[Said]) -> Option<&'a str> {
        let is =
            |a: &Value, s: &Said| a["ask"] == s.ask.as_str() && a["n"].as_u64().unwrap_or(0) == s.n;
        // Sent again, an answer is of a question that is not open any more.
        let resumes = said
            .iter()
            .any(|s| !matches!(s.how, How::Tool(..)) && open.iter().any(|a| is(a, s)));
        open.iter()
            .filter(|_| resumes)
            .find(|a| !self.is_tool(a) && !said.iter().any(|s| is(a, s)))
            .and_then(|a| a["message"].as_str())
    }
}
