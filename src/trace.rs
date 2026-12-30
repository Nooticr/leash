//! A run read as a trace: the journal, written as OpenTelemetry spans.
//!
//! The journal already holds what an observability backend wants: when each
//! workflow, task, attempt, model turn, tool call, question to a person and
//! `wait` began and ended, what each cost, and what failed and why. This turns
//! it into the OTLP/JSON a collector takes (`POST /v1/traces`), with the
//! attribute names of OpenTelemetry's generative-AI conventions
//! (`gen_ai.operation.name`, `gen_ai.usage.input_tokens`, `gen_ai.tool.name`...)
//! where one exists and `leash.*` where none does.
//!
//! It reads a journal and nothing else: no program, no model, no network
//! unless `--to` is given. Ids come from the run's id and the events' own
//! keys, so the same journal exported twice gives the same trace. What a model
//! was sent and what it answered is exported only where that is asked for: a
//! trace goes to another system than the journal does.

use crate::redact::{self, Kind};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// The events of a span: when, what, and their attributes.
type SpanEvents = Vec<(u64, String, Vec<(String, Value)>)>;

/// One span, before it is written.
struct Span {
    id: String,
    parent: Option<String>,
    name: String,
    /// OTLP's `kind`: 1 internal, 3 client.
    kind: u8,
    start: u64,
    end: Option<u64>,
    attrs: Vec<(String, Value)>,
    events: SpanEvents,
    error: Option<String>,
    /// How many of its attributes were known as it began.
    first: usize,
}

/// What is told of a span as it happens.
#[derive(Clone, Copy)]
enum Told {
    Begun(usize),
    /// One of its events, by its number.
    Event(usize, usize),
    Ended(usize),
}

fn hex(parts: &[&str], bytes: usize) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    h.finalize()
        .iter()
        .take(bytes)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The events of a journal. A line a crash left half written is not one: the
/// last, or one that a later writer has put a newline after and gone on from.
/// (`leash audit --verify` tells such a line from one that was changed.)
pub fn read(journal: &str) -> Result<Vec<Value>, String> {
    let bytes = std::fs::read(journal).map_err(|e| format!("{journal}: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let whole = text.rfind('\n').map(|i| &text[..i + 1]).unwrap_or("");
    let evs = (whole.lines()).filter_map(|l| serde_json::from_str::<Value>(l).ok());
    Ok(evs.filter(crate::journal::is_event).collect())
}

/// How many whole lines of a journal are not events.
pub fn unread(journal: &str) -> usize {
    crate::journal::Journal::existing(journal).map_or(0, |j| j.unread)
}

/// The address a step's parent has: `1.2.3[1]` is a step of `1.2`, and
/// `1.2[0].1` one of the workflow that was begun at `1.2[0]`.
fn parent_addr(addr: &str) -> Option<String> {
    addr.rsplit_once('.').map(|(up, _)| up.to_string())
}

/// What a path calls a step: `main/reply[1]` is `reply`.
fn name_of(path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path);
    last.split('[').next().unwrap_or(last).to_string()
}

fn attempt_of(ev: &Value) -> u32 {
    // The key is `addr|kind|n|ordinal`; for a turn, n is its attempt.
    ev["k"]
        .as_str()
        .and_then(|k| k.split('|').nth(2))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// What something says of itself, each value under a name of its own.
fn named(facts: &Value) -> Vec<(String, Value)> {
    fn flat(at: &str, v: &Value, out: &mut Vec<(String, Value)>) {
        match v {
            Value::Object(all) => {
                let each = |(k, v): (&String, &Value)| flat(&format!("{at}.{k}"), v, out);
                all.iter().for_each(each)
            }
            v => out.push((at.to_string(), v.clone())),
        }
    }
    let mut out = vec![];
    if facts.is_object() {
        flat("leash.metadata", facts, &mut out);
    }
    out
}

/// Builds the spans of a run.
struct Tracer {
    trace: String,
    spans: Vec<Span>,
    run: usize,
    /// address -> its workflow's span
    workflows: HashMap<String, usize>,
    /// address -> its task's span
    tasks: HashMap<String, usize>,
    /// (address, attempt) -> the attempt's span; the open one of an address
    attempts: HashMap<(String, u32), usize>,
    open_attempt: HashMap<String, usize>,
    /// (address, tool) -> calls not yet answered
    calls: HashMap<(String, String), Vec<usize>>,
    /// ask id -> span
    asks: HashMap<String, usize>,
    /// span -> the address its question was put at
    ask_addrs: HashMap<usize, String>,
    /// address -> its `wait`'s span
    waits: HashMap<String, usize>,
    /// address -> what its step says of itself (`with metadata`)
    noted: HashMap<String, Value>,
    /// address -> the model it was told to use
    models: HashMap<String, String>,
    /// And the provider of each.
    providers: HashMap<String, String>,
    /// What the agent of each task says of how its model writes.
    settings: HashMap<String, Value>,
    /// The place a workflow started as a tool is played at -> its
    /// `workflow.called` line, and once begun, its span.
    called: HashMap<String, Value>,
    offered: HashMap<String, usize>,
    /// The run, where its trace is a caller's and other runs may be in it.
    within: String,
    /// Whether what was said is written too.
    words: bool,
    /// The kinds of personal data that the program's policy masks before a
    /// model reads: masked in whatever is written here.
    masks: Vec<Kind>,
    /// address -> the turns asked there and not answered: what each was asked
    /// under, and its span
    turns: HashMap<String, Vec<(String, usize)>>,
    /// (path, attempt, turn) -> the spans of the turns that had that place
    placed: HashMap<(String, u32, u64), Vec<usize>>,
    /// address -> what its model has not been shown yet: the task, then what
    /// its tools answered.
    unread: HashMap<String, Vec<Value>>,
    /// address -> the calls its model made that are not sent yet: id, name
    asked: HashMap<String, Vec<(String, String)>>,
    /// span of a call -> the id the model gave it
    ids: HashMap<usize, String>,
    last_ts: u64,
    /// The spans of the tasks that say `trace: no`: neither they nor what is
    /// under them are given.
    left_out: HashSet<String>,
    /// address -> the tools that a request of its task offers the model
    offers: HashMap<String, Value>,
    /// What the steps that ended gave, by their paths; and whether a span
    /// says so already.
    state: serde_json::Map<String, Value>,
    /// path -> the address of the first step that has it
    state_of: HashMap<String, String>,
    state_said: bool,
    /// What the run is a turn of: its conversation, or the run.
    conversation: String,
    /// address -> the waits for a signal that are open there
    /// (and whether each is one of those of a `listen`).
    awaited: HashMap<String, Vec<(usize, bool)>>,
    /// Beginnings, events and ends, in the order they were written down.
    told: Vec<(u64, Told)>,
}

/// A text of a trace: a collector takes a few megabytes at once.
fn cut(text: &str) -> String {
    const MOST: usize = 20_000;
    match text.char_indices().nth(MOST) {
        Some((i, _)) => format!(
            "{}... (cut: {} characters)",
            &text[..i],
            text.chars().count()
        ),
        None => text.to_string(),
    }
}

/// A message, as the conventions write one.
fn message(role: &str, part: Value) -> Value {
    json!({"role": role, "parts": [part]})
}

fn text_part(text: &str) -> Value {
    json!({"type": "text", "content": cut(text)})
}

/// The trace a caller says it is in, and the span that calls: W3C's
/// `traceparent`, `00-<trace>-<span>-01`.
pub fn parent_of(header: &str) -> Option<(String, String)> {
    let mut parts = header.trim().split('-');
    let (version, trace, span) = (parts.next()?, parts.next()?, parts.next()?);
    let hex = |s: &str, n: usize| {
        s.len() == n
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && s.bytes().any(|b| b != b'0')
    };
    let known = version.len() == 2 && version != "ff" && parts.next().is_some();
    (known && hex(trace, 32) && hex(span, 16)).then(|| (trace.to_string(), span.to_string()))
}

impl Tracer {
    fn span(
        &mut self,
        key: &[&str],
        parent: Option<usize>,
        name: String,
        kind: u8,
        start: u64,
    ) -> usize {
        let id = match self.within.is_empty() {
            true => hex(&[&[self.trace.as_str()], key].concat(), 8),
            false => hex(&[&[self.trace.as_str(), &self.within], key].concat(), 8),
        };
        let parent = parent.map(|p| self.spans[p].id.clone());
        self.spans.push(Span {
            id,
            parent,
            name,
            kind,
            start,
            end: None,
            attrs: vec![],
            events: vec![],
            error: None,
            first: 0,
        });
        let s = self.spans.len() - 1;
        self.told.push((start, Told::Begun(s)));
        s
    }

    fn attr(&mut self, s: usize, key: &str, v: impl Into<Value>) {
        let v = v.into();
        if !v.is_null() {
            self.spans[s].attrs.push((key.to_string(), v));
        }
    }

    /// What the agent says of how its model writes: `temperature: 0.3`.
    fn asked_with(&mut self, s: usize, settings: &Value) {
        for (k, v) in settings.as_object().into_iter().flatten() {
            let name = match k.as_str() {
                "stop" => "gen_ai.request.stop_sequences".to_string(),
                "temperature" | "top_p" | "top_k" | "seed" | "max_tokens" | "frequency_penalty"
                | "presence_penalty" => format!("gen_ai.request.{k}"),
                _ => format!("leash.request.{k}"),
            };
            let v = match v.is_object() || v.is_array() && k != "stop" {
                true => v.to_string().into(),
                false => v.clone(),
            };
            self.attr(s, &name, v);
        }
    }

    /// `metadata: { team: "payments", desk: { floor: 2 } }`, each value under
    /// a name of its own: `leash.metadata.desk.floor`.
    fn facts(&mut self, s: usize, facts: &Value) {
        for (k, v) in named(facts) {
            self.attr(s, &k, v);
        }
    }

    /// What was said of the step at an address, on the span of that step.
    fn of_step(&mut self, s: usize, addr: &str) {
        if let Some(facts) = self.noted.get(addr).cloned() {
            self.facts(s, &facts);
        }
    }

    /// The span that holds what happened at an address: the attempt in
    /// progress, the task, the nearest workflow above, the run.
    fn owner(&self, addr: &str) -> usize {
        if let Some(&a) = self.open_attempt.get(addr) {
            return a;
        }
        if let Some(&t) = self.tasks.get(addr) {
            return t;
        }
        self.workflow_above(addr)
    }

    fn workflow_above(&self, addr: &str) -> usize {
        let mut at = Some(addr.to_string());
        while let Some(a) = at {
            if let Some(&w) = self.workflows.get(&a) {
                return w;
            }
            at = parent_addr(&a);
        }
        self.run
    }

    /// Why something failed. A reason quotes what a service, a model or a
    /// person wrote: it is written where what was said is, and otherwise what
    /// the failure is called.
    fn why(&self, d: &Value, said: &str) -> String {
        if let (true, Some(why)) = (self.words, d[said].as_str()) {
            return why.to_string();
        }
        let mut out = d["kind"].as_str().unwrap_or("failed").to_string();
        if d["status"].is_i64() {
            out += &format!(", status {}", d["status"]);
        }
        if let Some(code) = d["code"].as_str() {
            out += &format!(", `{code}`");
        }
        out
    }

    /// The reason beside an event: a word of the engine's own (`egress`,
    /// `approval`) says nothing of what was said.
    fn reason(&self, d: &Value) -> Value {
        self.word(&d["reason"])
    }

    fn word(&self, v: &Value) -> Value {
        let plain = |s: &str| {
            let of = |c: char| c.is_ascii_alphanumeric() || "_-. ".contains(c);
            s.len() <= 40 && s.split(' ').count() <= 3 && s.chars().all(of)
        };
        match v.as_str() {
            Some(s) if !self.words && !plain(s) => Value::Null,
            _ => v.clone(),
        }
    }

    /// Whether an address is of a task that says `trace: no`, or under one.
    fn unsaid(&self, addr: &str) -> bool {
        let mut at = Some(addr.to_string());
        while let Some(a) = at {
            let task = self.tasks.get(&a).map(|&s| &self.spans[s].id);
            if task.is_some_and(|id| self.left_out.contains(id)) {
                return true;
            }
            at = parent_addr(&a);
        }
        false
    }

    /// A step gave this: a part of what the run holds from now on.
    fn gave(&mut self, addr: &str, path: &str, v: &Value) {
        if self.words && !self.unsaid(addr) {
            let name = path.split_once('/').map_or(path, |(_, rest)| rest);
            // `run note(a) -> x` and `run note(b) -> y` have one path.
            let first = self.state_of.entry(name.to_string());
            let name = match first.or_insert_with(|| addr.to_string()) == addr {
                true => name.to_string(),
                false => format!("{name} ({addr})"),
            };
            self.state.insert(name, crate::journal::brief(v));
            self.state_said = false;
        }
    }

    /// What the run holds as it stops to wait, or ends: an event of the run.
    fn stands(&mut self, ts: u64) {
        if self.state.is_empty() || std::mem::replace(&mut self.state_said, true) {
            return;
        }
        let state = cut(&Value::Object(self.state.clone()).to_string());
        self.event(
            self.run,
            ts,
            "leash.state",
            vec![
                ("gen_ai.conversation.id", json!(self.conversation)),
                ("leash.state", json!(state)),
            ],
        );
    }

    /// The spans after the first `n` have what is known of them as they begin.
    fn knows(&mut self, n: usize) -> usize {
        for s in &mut self.spans[n..] {
            s.first = s.attrs.len();
        }
        self.spans.len()
    }

    fn if_words(&self, v: &Value) -> Value {
        match self.words {
            true => v.clone(),
            false => Value::Null,
        }
    }

    /// What a person was asked: a question of the program's own is its
    /// `label`, which holds no value. One about a call quotes the call.
    fn question(&self, addr: &str, d: &Value) -> Value {
        if self.words || d["id"] == addr {
            return d["message"].clone();
        }
        match d["context"]["tool"].as_str() {
            Some(tool) => json!(format!("Allow this call to {tool}?")),
            None => Value::Null,
        }
    }

    /// What a turn's model was shown since its last one, and what it said.
    fn said(&mut self, s: usize, addr: &str, d: &Value) {
        let (shown, said) = match d["judge"] == true {
            // A judge is asked once, and what it was asked is on its turn.
            true => (
                vec![message("user", text_part(d["text"].as_str().unwrap_or("")))],
                vec![text_part(d["why"].as_str().unwrap_or(""))],
            ),
            false => {
                let reply = &d["reply"];
                let text = reply["text"].as_str().or(d["text"].as_str()).unwrap_or("");
                let mut said: Vec<Value> = vec![];
                if !text.is_empty() {
                    said.push(text_part(text));
                }
                for c in reply["calls"].as_array().into_iter().flatten() {
                    said.push(json!({"type": "tool_call", "id": c["id"], "name": c["name"], "arguments": c["args"]}));
                    let of = |k: &str| c[k].as_str().unwrap_or("").to_string();
                    let made = self.asked.entry(addr.to_string()).or_default();
                    made.push((of("id"), of("name")));
                }
                (self.unread.remove(addr).unwrap_or_default(), said)
            }
        };
        let (system, shown): (Vec<Value>, Vec<Value>) =
            shown.into_iter().partition(|m| m["system"].is_string());
        if let Some(own) = system.first() {
            let own = json!([{"type": "text", "content": own["system"]}]);
            self.attr(s, "gen_ai.system_instructions", own.to_string());
        }
        if !shown.is_empty() {
            self.attr(s, "gen_ai.input.messages", Value::Array(shown).to_string());
        }
        if !said.is_empty() {
            let stopped = match said.iter().any(|p| p["type"] == "tool_call") {
                true => "tool_call",
                false => "stop",
            };
            let all = json!([{"role": "assistant", "parts": said, "finish_reason": stopped}]);
            self.attr(s, "gen_ai.output.messages", all.to_string());
        }
    }

    /// One log record, of the span it tells of.
    fn record(
        &self,
        of: &Span,
        ts: u64,
        (name, id, body): (&str, &str, String),
        own: Vec<(String, Value)>,
        bad: bool,
    ) -> Value {
        let mut all: Vec<(String, Value)> = vec![("leash.span.name".into(), json!(of.name))];
        all.extend(own);
        // The same one, whenever the journal is read again.
        all.push(("leash.event.id".into(), json!(format!("{}/{id}", of.id))));
        let (number, text) = if bad { (17, "ERROR") } else { (9, "INFO") };
        let at = (ts * 1_000_000).to_string();
        let mut v = json!({
            "timeUnixNano": at,
            "observedTimeUnixNano": at,
            "severityNumber": number,
            "severityText": text,
            "eventName": name,
            "body": {"stringValue": body},
            "attributes": attrs(&all),
            "traceId": self.trace,
            "spanId": of.id,
        });
        if !self.masks.is_empty() {
            for part in ["attributes", "body"] {
                redact::walk(&mut v[part], &mut |s| redact::personal(s, &self.masks));
            }
        }
        v
    }

    /// A piece of a model's answer, under the turn that wrote it. Its words
    /// go where all that is said does, but for what the model thought, and
    /// but where the policy masks: half an address is not seen to be one.
    fn piece(&self, p: &Value) -> Option<(u64, &str, Value)> {
        let (path, ts, n) = (p["path"].as_str()?, p["ts"].as_u64()?, p["n"].as_u64()?);
        let place = |k: &str| p[k].as_u64();
        let at = (path.to_string(), place("attempt")? as u32, place("turn")?);
        let its = self.placed.get(&at)?;
        let began = |s: &&usize| self.spans[**s].start <= ts;
        let of = &self.spans[*its.iter().rev().find(began).or(its.first())?];
        if self.left_out.contains(&of.id) {
            return None;
        }
        let (kind, text) = (p["kind"].as_str()?, p["text"].as_str()?);
        let mut own: Vec<(String, Value)> = vec![
            ("leash.piece".into(), json!(n)),
            ("leash.piece.kind".into(), json!(kind)),
        ];
        if kind == "tool" {
            own.push(("gen_ai.tool.name".into(), json!(text)));
        } else {
            let size = text.chars().count();
            own.push(("leash.piece.characters".into(), json!(size)));
            if self.words && kind != "thinking" && self.masks.is_empty() {
                own.push(("leash.piece.text".into(), json!(text)));
            }
        }
        let body = format!("piece {n}, in {}", of.name);
        let told = ("leash.piece", &*format!("piece{n}"), body);
        Some((ts, &of.id, self.record(of, ts, told, own, false)))
    }

    /// A model is asked: its turn, or what a judge says, begins.
    fn turn(&mut self, ev: &Value, (addr, attempt): (&str, u32), start: u64) -> usize {
        let d = &ev["data"];
        let parent = match self.attempts.get(&(addr.to_string(), attempt)) {
            Some(at) => *at,
            None => self.owner(addr),
        };
        // A judge says its own: it is not the agent it judges.
        let own = |k: &str, of: &HashMap<String, String>| match d[k].as_str() {
            Some(own) => own.to_string(),
            None => of.get(addr).cloned().unwrap_or_default(),
        };
        let model = own("model", &self.models);
        let provider = own("provider", &self.providers);
        let judge = d["judge"] == true || matches!(d["what"].as_str(), Some("judge" | "pick"));
        let name = if judge { "judge" } else { "chat" };
        let n = d["turn"].as_u64().unwrap_or(0).to_string();
        let s = self.span(
            &[
                "turn",
                addr,
                &attempt.to_string(),
                &n,
                ev["kind"].as_str().unwrap_or(""),
                &ev["k"].to_string(),
            ],
            Some(parent),
            if model.is_empty() {
                name.to_string()
            } else {
                format!("{name} {model}")
            },
            3,
            start,
        );
        self.attr(s, "gen_ai.operation.name", "chat");
        self.attr(s, "gen_ai.request.model", model);
        if !provider.is_empty() {
            self.attr(s, "gen_ai.provider.name", provider);
        }
        if let (Some(turn), false) = (d["turn"].as_u64(), judge) {
            let path = ev["path"].as_str().unwrap_or("").to_string();
            let its = self.placed.entry((path, attempt, turn)).or_default();
            its.push(s);
        }
        if judge {
            self.attr(s, "leash.judge", true);
        } else if d["what"].is_null() {
            let its = self.settings.get(addr).cloned().unwrap_or_default();
            self.asked_with(s, &its);
            if let Some(tools) = self.offers.get(addr) {
                let tools = tools.to_string();
                self.attr(s, "gen_ai.tool.definitions", tools);
            }
        }
        s
    }

    /// The turn asked under this key is over: its span, if it was told as it
    /// began.
    fn answered(&mut self, addr: &str, key: &Value) -> Option<usize> {
        let open = self.turns.get_mut(addr)?;
        let i = open.iter().position(|(k, _)| key == k.as_str())?;
        Some(open.remove(i).1)
    }

    /// What was asked there and has no answer has none to come.
    fn unanswered(&mut self, addr: &str, ts: u64, why: &str) {
        for (_, s) in self.turns.remove(addr).unwrap_or_default() {
            self.close(s, ts);
            self.spans[s].error = Some(why.to_string());
        }
    }

    fn close(&mut self, s: usize, ts: u64) {
        if self.spans[s].end.is_none() {
            let end = ts.max(self.spans[s].start);
            self.spans[s].end = Some(end);
            self.told.push((end, Told::Ended(s)));
        }
    }

    fn event(&mut self, s: usize, ts: u64, name: &str, attrs: Vec<(&str, Value)>) {
        self.told
            .push((ts, Told::Event(s, self.spans[s].events.len())));
        self.spans[s].events.push((
            ts,
            name.to_string(),
            attrs
                .into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        ));
    }
}

/// The trace of a run, as an OTLP/JSON `ExportTraceServiceRequest`.
/// `service` names the service the spans come from.
pub fn otlp(events: &[Value], service: &str) -> Result<Value, String> {
    otlp_with(events, service, false)
}

/// The same, with what was said to the models and to the tools, and what they
/// answered, where `words`.
pub fn otlp_with(events: &[Value], service: &str, words: bool) -> Result<Value, String> {
    let (t, resource) = built(events, service, words)?;
    let spans: Vec<Value> = t
        .spans
        .iter()
        .filter(|s| !t.left_out.contains(&s.id))
        .map(|s| {
            let mut v = json!({
                "traceId": t.trace,
                "spanId": s.id,
                "name": s.name,
                "kind": s.kind,
                "startTimeUnixNano": (s.start * 1_000_000).to_string(),
                "endTimeUnixNano": (s.end.unwrap_or(s.start) * 1_000_000).to_string(),
                "attributes": attrs(&s.attrs),
                "events": s.events.iter().map(|(ts, name, a)| json!({
                    "timeUnixNano": (ts * 1_000_000).to_string(),
                    "name": name,
                    "attributes": attrs(a),
                })).collect::<Vec<_>>(),
                "status": match &s.error {
                    Some(m) => json!({"code": 2, "message": m}),
                    None => json!({"code": 1}),
                },
            });
            if let Some(p) = &s.parent {
                v["parentSpanId"] = json!(p);
            }
            if !t.masks.is_empty() {
                mask(&mut v, &t.masks);
            }
            v
        })
        .collect();
    Ok(json!({"resourceSpans": [{
        "resource": resource,
        "scopeSpans": [{"scope": scope(), "spans": spans}],
    }]}))
}

fn scope() -> Value {
    json!({"name": "leash", "version": env!("CARGO_PKG_VERSION")})
}

/// The same run told as it went, in OpenTelemetry's log records: one as each
/// span begins, one for each thing that happens in it, one as it ends, each
/// with the span it is of. A collector has a span only once it is over; this
/// is for whoever must know sooner.
pub fn logs_with(events: &[Value], service: &str, words: bool) -> Result<Value, String> {
    logs_and(events, &[], service, words)
}

/// The same, and after them the pieces of the models' answers as they were
/// written (`<journal>.stream`): one record each, of the span of its turn.
pub fn logs_and(
    events: &[Value],
    pieces: &[Value],
    service: &str,
    words: bool,
) -> Result<Value, String> {
    let (t, resource) = built(events, service, words)?;
    let mut records = vec![];
    // Each where it was written: before what came later, and before the end
    // of its turn.
    let mut pieces: std::collections::VecDeque<(u64, &str, Value)> =
        pieces.iter().filter_map(|p| t.piece(p)).collect();
    for (ts, what) in &t.told {
        let of = match what {
            Told::Begun(s) | Told::Event(s, _) | Told::Ended(s) => &t.spans[*s],
        };
        let ends = |id: &str| matches!(what, Told::Ended(_)) && id == of.id;
        while let Some((_, _, p)) = pieces.pop_front_if(|(at, id, _)| *at < *ts || ends(id)) {
            records.push(p);
        }
        if t.left_out.contains(&of.id) {
            continue;
        }
        let mut own: Vec<(String, Value)> = vec![];
        let (name, id, body) = match what {
            Told::Begun(_) => {
                own.extend(of.attrs.iter().take(of.first).cloned());
                if let Some(p) = &of.parent {
                    own.push(("leash.span.parent".into(), json!(p)));
                }
                ("leash.span.started", "started".to_string(), of.name.clone())
            }
            Told::Event(_, n) => {
                let (_, name, with) = &of.events[*n];
                own.extend(with.iter().cloned());
                (
                    name.as_str(),
                    n.to_string(),
                    format!("{name}, in {}", of.name),
                )
            }
            Told::Ended(_) => {
                own.extend(of.attrs.iter().cloned());
                let took = of.end.unwrap_or(of.start) - of.start;
                own.push(("leash.span.ms".into(), json!(took)));
                let body = match &of.error {
                    Some(why) => format!("{}: {why}", of.name),
                    None => of.name.clone(),
                };
                ("leash.span.ended", "ended".to_string(), body)
            }
        };
        let bad = matches!(what, Told::Ended(_)) && of.error.is_some();
        records.push(t.record(of, *ts, (name, &id, body), own, bad));
    }
    records.extend(pieces.into_iter().map(|(_, _, p)| p));
    Ok(json!({"resourceLogs": [{
        "resource": resource,
        "scopeLogs": [{"scope": scope(), "logRecords": records}],
    }]}))
}

/// The spans of a run, and what the resource they are of says of itself.
fn built(events: &[Value], service: &str, words: bool) -> Result<(Tracer, Value), String> {
    let first = events.first().ok_or("no run here: the journal is empty")?;
    let started = events.iter().find(|e| e["kind"] == "run.started");
    let run_id = started
        .and_then(|e| e["data"]["id"].as_str())
        .map(String::from)
        .unwrap_or_else(|| {
            format!(
                "{}{}",
                first["plan"].as_str().unwrap_or(""),
                first["ts"].as_u64().unwrap_or(0)
            )
        });
    let workflow = started
        .and_then(|e| e["data"]["workflow"].as_str())
        .unwrap_or("run")
        .to_string();
    let t0 = first["ts"].as_u64().unwrap_or(0);
    let origin = started.map_or(&Value::Null, |e| &e["data"]["origin"]);
    // Begun by a call that is part of a trace: the run goes on with it.
    let under = origin["trace"].as_str().and_then(parent_of);
    let mut t = Tracer {
        trace: match &under {
            Some((trace, _)) => trace.clone(),
            None => hex(&[&run_id], 16),
        },
        spans: vec![],
        run: 0,
        workflows: HashMap::new(),
        tasks: HashMap::new(),
        attempts: HashMap::new(),
        open_attempt: HashMap::new(),
        calls: HashMap::new(),
        asks: HashMap::new(),
        ask_addrs: HashMap::new(),
        waits: HashMap::new(),
        noted: HashMap::new(),
        models: HashMap::new(),
        providers: HashMap::new(),
        settings: HashMap::new(),
        called: HashMap::new(),
        offered: HashMap::new(),
        within: String::new(),
        words,
        masks: masks_of(events),
        turns: HashMap::new(),
        placed: HashMap::new(),
        unread: HashMap::new(),
        asked: HashMap::new(),
        ids: HashMap::new(),
        last_ts: t0,
        left_out: HashSet::new(),
        offers: HashMap::new(),
        state: Default::default(),
        state_of: HashMap::new(),
        state_said: false,
        conversation: run_id.clone(),
        awaited: HashMap::new(),
        told: vec![],
    };
    // Two runs may stand under one call: each has spans of its own.
    let key: &[&str] = match under {
        Some(_) => &["run", &run_id],
        None => &["run"],
    };
    let root = t.span(key, None, format!("run {workflow}"), 1, t0);
    if let Some((_, span)) = &under {
        t.spans[root].parent = Some(span.clone());
        t.within = run_id.clone();
    }
    t.run = root;
    for of in [
        "endpoint", "webhook", "schedule", "signal", "run", "step", "ready",
    ] {
        if origin[of].is_string() {
            t.attr(root, &format!("leash.origin.{of}"), origin[of].clone());
        }
    }
    if let (true, Some(e)) = (words, started) {
        t.attr(root, "leash.inputs", cut(&e["data"]["inputs"].to_string()));
    }
    t.attr(root, "leash.run.id", run_id.clone());
    t.attr(root, "leash.workflow", workflow.clone());
    if let Some(e) = started {
        t.attr(root, "leash.run.role", e["data"]["by"].clone());
        let marks = &e["data"]["marks"];
        for (k, from) in [("name", "program"), ("version", "version")] {
            if marks[from].is_string() {
                t.attr(root, &format!("leash.program.{k}"), marks[from].clone());
            }
        }
        if marks["tags"].is_array() {
            t.attr(root, "leash.tags", marks["tags"].clone());
        }
        t.facts(root, &marks["metadata"]);
    }
    let (mut turns, mut tokens_in, mut tokens_out) = (0i64, 0i64, 0i64);
    let mut known = 0;

    for ev in events {
        known = t.knows(known);
        let kind = ev["kind"].as_str().unwrap_or("");
        let addr = ev["addr"].as_str().unwrap_or("");
        let path = ev["path"].as_str().unwrap_or("");
        let ts = ev["ts"].as_u64().unwrap_or(t.last_ts);
        let d = &ev["data"];
        t.last_ts = t.last_ts.max(ts);
        let gave = match kind {
            "task.done" | "call.done" => d.get("output"),
            "workflow.done" => d.get("gave"),
            "ask.answered" | "signal.received" => d.get("value"),
            _ => None,
        };
        if let Some(gave) = gave.filter(|v| !v.is_null()) {
            t.gave(addr, path, gave);
        }
        match kind {
            "workflow.started" => {
                // A workflow an agent started as a tool is a child of the
                // call that started it, inside the task's attempt.
                let call = t.called.get(addr).cloned();
                let parent = if addr == "1" {
                    t.run
                } else if let Some(c) = &call {
                    let task = c["addr"].as_str().unwrap_or("");
                    let tool = c["data"]["tool"].as_str().unwrap_or("");
                    t.calls
                        .get(&(task.to_string(), tool.to_string()))
                        .and_then(|open| open.last().copied())
                        .unwrap_or_else(|| t.owner(task))
                } else {
                    t.workflow_above(&parent_addr(addr).unwrap_or_default())
                };
                let name = name_of(path);
                let s = t.span(
                    &["workflow", addr],
                    Some(parent),
                    format!("workflow {name}"),
                    1,
                    ts,
                );
                t.attr(s, "leash.addr", addr);
                t.attr(s, "leash.label", d["label"].clone());
                t.facts(s, &d["metadata"]);
                // What the run was given is on the run.
                if t.words && d["given"].is_object() {
                    t.attr(s, "leash.inputs", cut(&d["given"].to_string()));
                }
                if let Some(c) = call {
                    let cd = &c["data"];
                    t.attr(s, "leash.workflow", cd["workflow"].clone());
                    t.attr(s, "leash.offered", true);
                    t.attr(s, "leash.call.key", cd["key"].clone());
                    t.attr(s, "leash.call.tool", cd["tool"].clone());
                    t.attr(
                        s,
                        "leash.call.task",
                        name_of(c["path"].as_str().unwrap_or("")),
                    );
                    t.attr(s, "leash.call.task_addr", c["addr"].clone());
                    t.attr(s, "gen_ai.agent.name", cd["agent"].clone());
                    t.offered.insert(addr.to_string(), s);
                }
                t.workflows.insert(addr.to_string(), s);
            }
            "workflow.called" => {
                if let Some(child) = d["child"].as_str() {
                    t.called
                        .entry(child.to_string())
                        .or_insert_with(|| ev.clone());
                }
            }
            "workflow.waiting" => {
                if let Some(&s) = d["child"].as_str().and_then(|c| t.offered.get(c)) {
                    t.event(
                        s,
                        ts,
                        "leash.workflow.waiting",
                        vec![("leash.waiting_on", json!("a person"))],
                    );
                    t.spans[s]
                        .attrs
                        .retain(|(k, _)| k != "leash.call.waiting_on_person");
                    t.attr(s, "leash.call.waiting_on_person", true);
                }
            }
            "workflow.returned" => {
                if let Some(&s) = d["child"].as_str().and_then(|c| t.offered.get(c)) {
                    t.close(s, ts);
                    t.spans[s]
                        .attrs
                        .retain(|(k, _)| k != "leash.call.waiting_on_person");
                    t.attr(
                        s,
                        "leash.call.outcome",
                        if d["ok"] == true { "done" } else { "failed" },
                    );
                    if d["ok"] != true && t.spans[s].error.is_none() {
                        t.spans[s].error = Some(t.why(d, "reason"));
                    }
                }
            }
            "workflow.done" | "workflow.failed" | "workflow.cancelled" => {
                if let Some(&s) = t.workflows.get(addr) {
                    t.close(s, ts);
                    if let (true, Some(gave)) = (t.words, d.get("gave")) {
                        t.attr(s, "leash.result", cut(&crate::expr::text(gave)));
                    }
                    if kind == "workflow.failed" {
                        t.spans[s].error = Some(t.why(d, "reason"));
                    }
                    if kind == "workflow.cancelled" {
                        t.spans[s].error = Some("cancelled".into());
                    }
                }
            }
            "task.started" => {
                let attempt = d["attempt"].as_u64().unwrap_or(1) as u32;
                let task = match t.tasks.get(addr) {
                    Some(&s) => s,
                    None => {
                        let parent = t.workflow_above(&parent_addr(addr).unwrap_or_default());
                        let s = t.span(
                            &["task", addr],
                            Some(parent),
                            format!("invoke_agent {}", name_of(path)),
                            1,
                            ts,
                        );
                        t.attr(s, "gen_ai.operation.name", "invoke_agent");
                        t.attr(s, "gen_ai.agent.name", d["agent"].clone());
                        t.attr(s, "leash.task", name_of(path));
                        t.attr(s, "leash.addr", addr);
                        // Inside a loop: which item it is (`[2]` is the third).
                        if let Some(i) = addr.find('[') {
                            t.attr(s, "leash.item", &addr[i..]);
                        }
                        t.facts(s, &d["metadata"]);
                        if let (true, Some(goal)) = (t.words, d["goal"].as_str()) {
                            if !goal.is_empty() {
                                let its = json!([message("user", text_part(goal))]);
                                t.attr(s, "gen_ai.input.messages", its.to_string());
                            }
                        }
                        t.tasks.insert(addr.to_string(), s);
                        if d["trace"] == false {
                            t.left_out.insert(t.spans[s].id.clone());
                        }
                        s
                    }
                };
                if let Some(m) = d["model"].as_str().filter(|m| !m.is_empty()) {
                    t.models.insert(addr.to_string(), m.to_string());
                    t.attr(task, "gen_ai.request.model", m);
                }
                t.asked_with(task, &d["settings"]);
                t.settings.insert(addr.to_string(), d["settings"].clone());
                if let Some(tools) = d["tools"].as_array().filter(|all| !all.is_empty()) {
                    let one = |n: &Value| json!({"type": "function", "name": n});
                    let all: Vec<Value> = tools.iter().map(one).collect();
                    t.offers.insert(addr.to_string(), json!(all));
                }
                if let Some(who) = d["provider"].as_str() {
                    t.providers.insert(addr.to_string(), who.to_string());
                    t.attr(task, "gen_ai.provider.name", who);
                }
                let at = t.span(
                    &["attempt", addr, &attempt.to_string(), &ts.to_string()],
                    Some(task),
                    format!("attempt {attempt}"),
                    1,
                    ts,
                );
                t.attr(at, "leash.attempt", attempt as i64);
                t.attempts.insert((addr.to_string(), attempt), at);
                t.open_attempt.insert(addr.to_string(), at);
                if t.words {
                    let goal = d["goal"].as_str().unwrap_or("");
                    let mut new = vec![message("user", text_part(goal))];
                    if let Some(own) = d["system"].as_str().filter(|s| !s.is_empty()) {
                        new.insert(0, json!({"system": cut(own)}));
                    }
                    t.unread.insert(addr.to_string(), new);
                    t.asked.remove(addr);
                }
            }
            "turn.asked" => {
                // Asked again under the same key: the first was refused.
                let key = d["key"].as_str().unwrap_or("").to_string();
                if let Some(s) = t.answered(addr, &d["key"]) {
                    t.close(s, ts);
                    t.spans[s].error = Some("it was not answered, and is asked again".into());
                }
                let s = t.turn(ev, (addr, attempt_of(ev)), ts);
                t.turns.entry(addr.to_string()).or_default().push((key, s));
            }
            "turn.dropped" => {
                let ms = d["ms"].as_u64().unwrap_or(0);
                let why = format!("still answering after {ms} ms: not waited for");
                t.unanswered(addr, ts, &why);
            }
            "file.heard" => {
                for (_, s) in t.turns.remove(addr).unwrap_or_default() {
                    t.close(s, ts);
                }
            }
            // The attempt waited on a person and goes on: the part before
            // the wait ends here, with no error.
            "task.attempt_resumed" => {
                if let Some(at) = t.open_attempt.remove(addr) {
                    t.close(at, ts);
                    t.attr(at, "leash.waited", true);
                }
            }
            // Another agent goes on with it: this one's part is over.
            "task.handed" => {
                if let Some(at) = t.open_attempt.remove(addr) {
                    t.close(at, ts);
                    t.attr(at, "leash.handed.to", d["to"].clone());
                    if t.words {
                        t.attr(at, "leash.handed.why", d["why"].clone());
                    }
                }
            }
            "task.attempt_failed" | "task.attempt_interrupted" => {
                let why = match kind == "task.attempt_failed" || d["failed"] == true {
                    true => t.why(d, "reason"),
                    false => "the process died during this turn".into(),
                };
                t.unanswered(addr, ts, &why);
                if let Some(at) = t.open_attempt.remove(addr) {
                    t.close(at, ts);
                    t.attr(at, "leash.failure.kind", d["kind"].clone());
                    t.attr(at, "leash.failure.source", d["source"].clone());
                    t.attr(at, "leash.failure.status", d["status"].clone());
                    t.spans[at].error = Some(match kind {
                        "task.attempt_interrupted" if d["failed"] != true => {
                            "the process died during this attempt".into()
                        }
                        _ => t.why(d, "reason"),
                    });
                }
            }
            "task.done" | "task.failed" => {
                let why = match kind {
                    "task.failed" => t.why(d, "reason"),
                    _ => "it was not answered".into(),
                };
                t.unanswered(addr, ts, &why);
                if let Some(at) = t.open_attempt.remove(addr) {
                    t.close(at, ts);
                    if kind == "task.failed" {
                        t.spans[at].error = Some(t.why(d, "reason"));
                    }
                }
                if let Some(&s) = t.tasks.get(addr) {
                    t.close(s, ts);
                    if kind == "task.done" {
                        t.attr(s, "leash.attempts", d["attempt"].clone());
                        if t.words && d.get("output").is_some() {
                            let gave = crate::journal::brief(&d["output"]);
                            t.attr(s, "leash.result", cut(&crate::expr::text(&gave)));
                        }
                    } else {
                        t.spans[s].error = Some(t.why(d, "reason"));
                    }
                }
            }
            "agent.turn" => {
                let ms = d["ms"].as_u64().unwrap_or(0);
                let judge = d["judge"] == true;
                let asked = match d["replayed"] == true {
                    true => None,
                    false => t.answered(addr, &d["key"]),
                };
                // Of an engine that did not say when it asked, and one read
                // back from the record.
                let s = asked
                    .unwrap_or_else(|| t.turn(ev, (addr, attempt_of(ev)), ts.saturating_sub(ms)));
                if judge {
                    t.asked_with(s, &d["settings"]);
                }
                t.attr(s, "leash.waited_ms", d["waited_ms"].clone());
                if d["resent"].is_object() {
                    t.attr(s, "leash.tries", d["resent"]["times"].clone());
                    t.attr(s, "leash.tried_again_for", d["resent"]["why"].clone());
                }
                t.attr(s, "gen_ai.usage.input_tokens", d["input_tokens"].clone());
                t.attr(s, "gen_ai.usage.output_tokens", d["output_tokens"].clone());
                t.attr(s, "leash.cache_read_tokens", d["cache_read"].clone());
                t.attr(s, "leash.cache_write_tokens", d["cache_write"].clone());
                if !d["money"].is_null() {
                    t.attr(s, "leash.money", d["money"].to_string());
                }
                if d["replayed"] == true {
                    t.attr(s, "leash.replayed", true);
                }
                if t.words {
                    t.said(s, addr, d);
                }
                // Judges are asked one after the other, and what they said is
                // written down together.
                let end = match judge && asked.is_some() {
                    true => ts.min(t.spans[s].start + ms),
                    false => ts,
                };
                t.close(s, end);
                turns += 1;
                tokens_in += d["input_tokens"].as_i64().unwrap_or(0);
                tokens_out += d["output_tokens"].as_i64().unwrap_or(0);
            }
            "tool.called" => {
                let tool = d["tool"].as_str().unwrap_or("").to_string();
                let parent = t.owner(addr);
                let n = t
                    .calls
                    .get(&(addr.to_string(), tool.clone()))
                    .map_or(0, |v| v.len());
                let s = t.span(
                    &["tool", addr, &tool, &ev["k"].to_string(), &n.to_string()],
                    Some(parent),
                    format!("execute_tool {tool}"),
                    3,
                    ts,
                );
                t.attr(s, "gen_ai.operation.name", "execute_tool");
                t.attr(s, "gen_ai.tool.name", tool.clone());
                t.attr(s, "leash.by", d["by"].clone());
                t.facts(s, &d["metadata"]);
                if t.words {
                    t.attr(s, "gen_ai.tool.call.arguments", cut(&d["args"].to_string()));
                    // The first of the calls its model made under that name.
                    let short = tool.rsplit('.').next().unwrap_or("");
                    let made = t.asked.get_mut(addr);
                    let id = made.and_then(|all| {
                        let i = all.iter().position(|(_, n)| n == short || *n == tool)?;
                        Some(all.remove(i).0)
                    });
                    if let Some(id) = id {
                        t.attr(s, "gen_ai.tool.call.id", id.clone());
                        t.ids.insert(s, id);
                    }
                }
                t.calls.entry((addr.to_string(), tool)).or_default().push(s);
            }
            "tool.returned" => {
                let tool = d["tool"].as_str().unwrap_or("").to_string();
                let open = t.calls.entry((addr.to_string(), tool)).or_default();
                if !open.is_empty() {
                    let s = open.remove(0);
                    // One that was sent together with others is on record
                    // when its place comes, and was made before that.
                    let took = d["ms"].as_u64().unwrap_or(0);
                    let parent = t.owner(addr);
                    let from = t.spans[parent].start.max(ts.saturating_sub(took));
                    t.spans[s].start = t.spans[s].start.min(from);
                    t.close(s, ts);
                    if t.words {
                        let said = match &d["result"] {
                            Value::String(s) => cut(s),
                            v => cut(&v.to_string()),
                        };
                        t.attr(s, "gen_ai.tool.call.result", said.clone());
                        if let Some(id) = t.ids.remove(&s) {
                            let part =
                                json!({"type": "tool_call_response", "id": id, "result": said});
                            let new = t.unread.entry(addr.to_string()).or_default();
                            new.push(message("tool", part));
                        }
                    }
                    if d["ok"] == false {
                        t.attr(s, "leash.failure.kind", d["kind"].clone());
                        t.attr(s, "leash.failure.status", d["status"].clone());
                        t.spans[s].error = Some(t.why(d, "result"));
                    }
                }
            }
            "tool.denied" | "data.denied" | "gate.blocked" | "output.rejected"
            | "ensure.failed" | "should.unmet" | "notify.sent" | "item.failed"
            | "budget.exceeded" | "handler.failed" | "run.spawned" | "branch.taken"
            | "loop.broke" | "loop.tripped" | "race.won" | "race.failed" | "loop.enough"
            | "way.failed" | "block.left" | "branch.begun" | "branch.skipped"
            | "branch.stopped" | "stop.said" | "loop.grew" | "loop.closed" | "listen.over"
            | "stage.begun" | "tries.spent" => {
                let s = t.owner(addr);
                let (name, attrs): (&str, Vec<(&str, Value)>) = match kind {
                    "notify.sent" => (
                        "leash.notify",
                        vec![
                            ("leash.to", t.word(&d["to"])),
                            ("leash.message", t.if_words(&d["message"])),
                        ],
                    ),
                    "ensure.failed" => (
                        "leash.ensure.failed",
                        vec![("leash.ensure", d["ensure"].clone())],
                    ),
                    "should.unmet" => (
                        "leash.should.unmet",
                        vec![("leash.should", d["should"].clone())],
                    ),
                    "item.failed" => (
                        "leash.item.failed",
                        vec![
                            ("leash.item", json!(d["item"].as_u64().unwrap_or(0) + 1)),
                            ("leash.reason", t.reason(d)),
                        ],
                    ),
                    "branch.taken" => ("leash.branch", vec![("leash.taken", d["taken"].clone())]),
                    "branch.begun" | "branch.skipped" | "branch.stopped" => (
                        match kind {
                            "branch.begun" => "leash.branch.begun",
                            "branch.stopped" => "leash.branch.stopped",
                            _ => "leash.branch.skipped",
                        },
                        vec![
                            ("leash.branch", json!(d["branch"].as_u64().unwrap_or(0) + 1)),
                            ("leash.name", d["name"].clone()),
                            ("leash.reason", d["why"].clone()),
                        ],
                    ),
                    "stop.said" => ("leash.stop", vec![("leash.names", d["names"].clone())]),
                    "loop.grew" => ("leash.loop.grew", vec![("leash.of", d["count"].clone())]),
                    "stage.begun" => (
                        "leash.stage.begun",
                        vec![
                            ("leash.stage", d["stage"].clone()),
                            ("leash.round", d["round"].clone()),
                        ],
                    ),
                    "listen.over" => (
                        "leash.listen.over",
                        vec![
                            ("leash.reason", d["why"].clone()),
                            ("leash.of", d["rounds"].clone()),
                        ],
                    ),
                    "loop.closed" => (
                        "leash.loop.closed",
                        vec![("leash.reason", d["until"].clone())],
                    ),
                    // The branch or the item that returned, from 1.
                    "block.left" => (
                        "leash.block.left",
                        vec![
                            ("leash.way", json!(d["lane"].as_u64().unwrap_or(0) + 1)),
                            ("leash.of", d["of"].clone()),
                        ],
                    ),
                    // The way that came in first, from 1.
                    "race.won" => (
                        "leash.race.won",
                        vec![
                            ("leash.way", json!(d["won"].as_u64().unwrap_or(0) + 1)),
                            ("leash.of", d["of"].clone()),
                        ],
                    ),
                    "race.failed" | "way.failed" => (
                        if kind == "way.failed" {
                            "leash.way.failed"
                        } else {
                            "leash.race.failed"
                        },
                        vec![
                            (
                                "leash.way",
                                json!(d["way"].as_u64().or(d["lane"].as_u64()).unwrap_or(0) + 1),
                            ),
                            ("leash.reason", t.reason(d)),
                        ],
                    ),
                    "loop.enough" => (
                        "leash.loop.enough",
                        vec![
                            (
                                "leash.items",
                                json!(d["items"].as_array().map_or(0, Vec::len)),
                            ),
                            ("leash.of", d["of"].clone()),
                        ],
                    ),
                    "tries.spent" => (
                        "leash.tries.spent",
                        vec![
                            ("leash.of", d["of"].clone()),
                            ("leash.attempts", d["tries"].clone()),
                            ("leash.skipped", d["skipped"].clone()),
                            ("leash.reason", t.reason(d)),
                        ],
                    ),
                    "loop.tripped" => (
                        "leash.loop.tripped",
                        vec![
                            ("leash.trip", d["trip"].clone()),
                            ("leash.failed", d["failed"].clone()),
                            ("leash.reason", t.reason(d)),
                        ],
                    ),
                    // The item (from 1) or the round a `break` left the loop in.
                    "loop.broke" => (
                        "leash.loop.broke",
                        vec![
                            (
                                "leash.item",
                                match d["item"].as_u64() {
                                    Some(i) => json!(i + 1),
                                    None => Value::Null,
                                },
                            ),
                            ("leash.round", d["round"].clone()),
                        ],
                    ),
                    _ => (
                        match kind {
                            "tool.denied" => "leash.tool.denied",
                            "data.denied" => "leash.data.denied",
                            "gate.blocked" => "leash.gate.blocked",
                            "output.rejected" => "leash.output.rejected",
                            "budget.exceeded" => "leash.budget.exceeded",
                            "handler.failed" => "leash.handler.failed",
                            _ => "leash.run.spawned",
                        },
                        vec![
                            ("leash.reason", t.reason(d)),
                            ("leash.tool", d["tool"].clone()),
                            ("leash.child", d["child"].clone()),
                        ],
                    ),
                };
                t.event(s, ts, name, attrs);
            }
            "ask.waiting" => {
                let id = d["id"].as_str().unwrap_or("").to_string();
                let parent = t.owner(addr);
                let roles: Vec<&str> = d["roles"]
                    .as_array()
                    .map(|r| r.iter().filter_map(|x| x.as_str()).collect())
                    .unwrap_or_default();
                let s = t.span(
                    &["ask", &id],
                    Some(parent),
                    format!("ask {}", roles.join(",")),
                    1,
                    ts,
                );
                t.attr(s, "leash.ask.id", id.clone());
                t.attr(s, "leash.ask.roles", roles.join(","));
                t.attr(s, "leash.ask.message", t.question(addr, d));
                t.asks.insert(id, s);
                t.ask_addrs.insert(s, addr.to_string());
                t.of_step(s, addr);
                t.stands(ts);
            }
            "ask.answered" => {
                // A workflow started as a tool that waited on this answer
                // goes on.
                let went_on: Vec<usize> = t
                    .offered
                    .iter()
                    .filter(|(child, _)| crate::offered::under(addr, child))
                    .map(|(_, s)| *s)
                    .collect();
                for s in went_on {
                    t.spans[s]
                        .attrs
                        .retain(|(k, _)| k != "leash.call.waiting_on_person");
                }
                if let Some(&s) = d["id"].as_str().and_then(|i| t.asks.get(i)) {
                    t.close(s, ts);
                    t.attr(s, "leash.ask.answer", d["answer"].clone());
                    t.attr(s, "leash.ask.by", d["by"].clone());
                    if t.words && !d["value"].is_null() {
                        let gave = crate::journal::brief(&d["value"]);
                        t.attr(s, "leash.result", cut(&crate::expr::text(&gave)));
                    }
                }
            }
            "ask.timeout" | "ask.rejected" => {
                // The question of this address that is still open.
                let open: Vec<usize> = t
                    .asks
                    .values()
                    .copied()
                    .filter(|&s| {
                        t.spans[s].end.is_none() && t.ask_addrs.get(&s).is_some_and(|a| a == addr)
                    })
                    .collect();
                for s in open {
                    t.close(s, ts);
                    t.attr(
                        s,
                        "leash.ask.answer",
                        if kind == "ask.timeout" {
                            "timeout"
                        } else {
                            "rejected"
                        },
                    );
                }
            }
            // Beside the step that says it, and on the span of that step if
            // it has one.
            "step.marked" => {
                if let Some(of) = d["of"].as_str() {
                    t.noted.insert(of.to_string(), d["metadata"].clone());
                }
                let s = t.owner(addr);
                let facts = named(&d["metadata"]);
                let mut attrs = vec![("leash.step", d["step"].clone())];
                attrs.extend(facts.iter().map(|(k, v)| (k.as_str(), v.clone())));
                t.event(s, ts, kind, attrs);
            }
            "wait.started" => {
                let parent = t.owner(addr);
                let s = t.span(
                    &["wait", addr],
                    Some(parent),
                    format!("wait {}", d["for"].as_str().unwrap_or("")),
                    1,
                    ts,
                );
                t.waits.insert(addr.to_string(), s);
                t.of_step(s, addr);
                t.stands(ts);
            }
            "wait.done" => {
                if let Some(&s) = t.waits.get(addr) {
                    t.close(s, ts);
                }
            }
            "signal.waiting" => {
                let Some(signal) = d["signal"].as_str() else {
                    continue;
                };
                let parent = t.owner(addr);
                let key = ev["k"].as_str().unwrap_or(addr);
                let name = format!("wait for signal {signal}");
                let s = t.span(&["signal", key], Some(parent), name, 1, ts);
                t.attr(s, "leash.signal", signal);
                let one_of = d.get("quiet").is_some();
                (t.awaited.entry(addr.to_string()).or_default()).push((s, one_of));
                t.of_step(s, addr);
                t.stands(ts);
            }
            "signal.received" | "signal.timeout" => {
                let its = t.awaited.remove(addr).unwrap_or_default();
                let mut open: Vec<usize> = its.iter().map(|(s, _)| *s).collect();
                // The others of a `listen` are waited for no more.
                let round = addr.rsplit_once('[').map(|(round, _)| format!("{round}["));
                if let (true, Some(round)) = (its.iter().any(|(_, one_of)| *one_of), round) {
                    let of = |a: &str| a.strip_prefix(&round).is_some_and(|k| !k.contains('['));
                    let others: Vec<String> = t.awaited.keys().filter(|a| of(a)).cloned().collect();
                    for a in others {
                        let others = t.awaited.remove(&a).unwrap_or_default();
                        open.extend(others.into_iter().map(|(s, _)| s));
                    }
                }
                let came = kind == "signal.received";
                for s in open {
                    t.close(s, ts);
                    let named = |n: &str| t.spans[s].name.ends_with(&format!(" {n}"));
                    let own = came
                        && its.iter().any(|(i, _)| *i == s)
                        && d["signal"].as_str().is_none_or(named);
                    t.attr(s, "leash.signal.came", own);
                    if own {
                        t.attr(s, "leash.signal.id", d["id"].clone());
                        if t.words && !d["value"].is_null() {
                            let gave = crate::journal::brief(&d["value"]);
                            t.attr(s, "leash.result", cut(&crate::expr::text(&gave)));
                        }
                    }
                }
            }
            "conversation.joined" => {
                let (session, key) = (d["session"].as_str(), d["value"].as_str());
                if let (Some(session), Some(key), true) = (session, key, t.words) {
                    t.conversation = format!("{session}/{key}");
                    let own = t.conversation.clone();
                    t.attr(root, "gen_ai.conversation.id", own);
                }
            }
            // What is kept of a conversation, or of anything else, has grown.
            "memory.written" | "memory.forgotten" => {
                let s = t.owner(addr);
                let mut attrs = vec![
                    ("leash.memory", d["memory"].clone()),
                    ("leash.memory.kind", d["kind"].clone()),
                    ("leash.memory.version", d["version"].clone()),
                ];
                if t.words {
                    attrs.push(("leash.memory.key", d["key"].clone()));
                    let gave = match d["kind"] == "session" {
                        true => (d["value"]["turns"].as_array())
                            .and_then(|all| all.last().cloned())
                            .unwrap_or_default(),
                        false => d["value"].clone(),
                    };
                    if !gave.is_null() {
                        let gave = crate::expr::text(&crate::journal::brief(&gave));
                        attrs.push(("leash.memory.value", cut(&gave).into()));
                    }
                }
                attrs.retain(|(_, v)| !v.is_null());
                t.event(s, ts, kind, attrs);
            }
            "until.waiting" => {
                let parent = t.owner(addr);
                let cond = d["cond"].as_str().unwrap_or("");
                let name = match d["connect"].is_object() {
                    true => format!("sign in to {}", d["connect"]["set"].as_str().unwrap_or("")),
                    false => format!("wait until {cond}"),
                };
                let s = t.span(&["wait", addr], Some(parent), name, 1, ts);
                t.waits.insert(addr.to_string(), s);
                t.of_step(s, addr);
                t.stands(ts);
            }
            "until.held" | "until.timeout" => {
                if let Some(&s) = t.waits.get(addr) {
                    t.close(s, ts);
                    t.attr(s, "leash.wait.held", json!(kind == "until.held"));
                }
            }
            // From when a `hold` found its lock taken to when it had it, or
            // gave up: a step may wait for it more than once.
            "lock.waiting" => {
                let parent = t.owner(addr);
                let locks = d["locks"].as_array().into_iter().flatten();
                let locks: Vec<&str> = locks.filter_map(Value::as_str).collect();
                let round = d["round"].to_string();
                let s = t.span(
                    &["lock", addr, &round],
                    Some(parent),
                    format!("lock {}", locks.join(", ")),
                    1,
                    ts,
                );
                t.attr(s, "leash.lock.held_by", crate::lock::who(&d["by"]));
                t.waits.insert(format!("lock {addr} {round}"), s);
                t.of_step(s, addr);
            }
            "lock.taken" | "lock.timeout" => {
                if let Some(&s) = t.waits.get(&format!("lock {addr} {}", d["round"])) {
                    t.close(s, ts);
                    t.attr(s, "leash.lock.taken", json!(kind == "lock.taken"));
                }
            }
            "run.done" => {
                t.stands(ts);
                t.close(root, ts);
                t.attr(root, "leash.run.status", "done");
                if t.words {
                    let gave = cut(&crate::expr::text(&d["output"]));
                    t.attr(root, "leash.result", gave);
                }
            }
            "run.failed" => {
                t.stands(ts);
                t.close(root, ts);
                t.attr(root, "leash.run.status", "failed");
                t.spans[root].error = Some(t.why(d, "reason"));
            }
            "run.cancelled" => {
                t.close(root, ts);
                t.attr(root, "leash.run.status", "cancelled");
                let by = d["by"].as_str().unwrap_or("");
                t.spans[root].error = Some(match (t.words, d["reason"].as_str()) {
                    (true, Some(why)) => format!("cancelled by {by}: {why}"),
                    _ => format!("cancelled by {by}"),
                });
            }
            _ => {}
        }
    }
    t.knows(known);
    if t.spans[root].end.is_none() {
        t.attr(root, "leash.run.status", "waiting");
    }
    // A workflow started as a tool that has not handed anything back: it
    // waits on a person, runs still, or ended with the run.
    let still: Vec<usize> = t.offered.values().copied().collect();
    for s in still {
        if t.spans[s]
            .attrs
            .iter()
            .any(|(k, _)| k == "leash.call.outcome")
        {
            continue;
        }
        let waiting = t.spans[s]
            .attrs
            .iter()
            .any(|(k, v)| k == "leash.call.waiting_on_person" && *v == json!(true));
        let outcome = match (&t.spans[s].error, waiting) {
            (Some(_), _) => "failed",
            (None, true) => "waiting",
            _ => "running",
        };
        t.attr(s, "leash.call.outcome", outcome);
    }
    t.attr(root, "leash.turns", turns);
    t.attr(root, "gen_ai.usage.input_tokens", tokens_in);
    t.attr(root, "gen_ai.usage.output_tokens", tokens_out);

    // What is still open (a run waiting on a person, a process killed) ends
    // where the journal does, and says so.
    let end = t.last_ts;
    for s in &mut t.spans {
        if s.end.is_none() {
            s.end = Some(end.max(s.start));
            s.attrs.push(("leash.open".into(), json!(true)));
        }
    }
    // A span is made after the one it stands under.
    for s in &t.spans {
        if s.parent.as_ref().is_some_and(|p| t.left_out.contains(p)) {
            t.left_out.insert(s.id.clone());
        }
    }
    let plan = first["plan"].as_str().unwrap_or("");
    let version: String = plan.chars().take(12).collect();
    let resource = json!({"attributes": attrs(&[
        ("service.name".to_string(), json!(service)),
        ("service.version".to_string(), json!(version)),
        ("leash.workflow".to_string(), json!(workflow)),
        ("leash.run.id".to_string(), json!(run_id)),
    ])});
    Ok((t, resource))
}

/// The kinds of personal data that are masked in this trace: those the policy
/// of the run's program masks for any model, and those a model's turn was
/// masked of (the run of an engine that did not write the first down).
fn masks_of(events: &[Value]) -> Vec<Kind> {
    let first = events.iter().find(|e| e["kind"] == "run.started");
    let said = first.and_then(|e| e["data"]["masks"].as_array());
    let said = said.into_iter().flatten();
    let seen = events.iter().filter(|e| e["kind"] == "data.masked");
    let words = said.chain(seen.map(|e| &e["data"]["kind"]));
    let mut out: Vec<Kind> = vec![];
    for k in words.filter_map(|w| Kind::named(w.as_str()?)) {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The texts of a span with those kinds of personal data taken out.
fn mask(span: &mut Value, kinds: &[Kind]) {
    fn attributes(list: &mut Value, kinds: &[Kind]) {
        for a in list.as_array_mut().into_iter().flatten() {
            redact::walk(&mut a["value"], &mut |s| redact::personal(s, kinds));
        }
    }
    attributes(&mut span["attributes"], kinds);
    for e in span["events"].as_array_mut().into_iter().flatten() {
        attributes(&mut e["attributes"], kinds);
    }
    // The name of a lock is worked out in the run: `lock account(who)`.
    redact::walk(&mut span["name"], &mut |s| redact::personal(s, kinds));
    if let Some(m) = span["status"]["message"].as_str() {
        span["status"]["message"] = json!(redact::personal(m, kinds));
    }
}

/// OTLP's `AnyValue` for each attribute.
fn attrs(list: &[(String, Value)]) -> Vec<Value> {
    list.iter()
        .map(|(k, v)| {
            let value = match v {
                Value::String(s) => json!({"stringValue": s}),
                Value::Bool(b) => json!({"boolValue": b}),
                Value::Number(n) if n.is_i64() || n.is_u64() => {
                    json!({"intValue": n.to_string()})
                }
                Value::Number(n) => json!({"doubleValue": n.as_f64()}),
                Value::Array(all) if all.iter().all(Value::is_string) => {
                    let all: Vec<Value> =
                        (all.iter()).map(|t| json!({ "stringValue": t })).collect();
                    json!({"arrayValue": {"values": all}})
                }
                other => json!({"stringValue": other.to_string()}),
            };
            json!({"key": k, "value": value})
        })
        .collect()
}

/// Sends a trace to a collector's OTLP/HTTP endpoint (`http://host:4318`, or
/// the full `…/v1/traces`). Headers come from `OTEL_EXPORTER_OTLP_HEADERS`
/// (`name=value,name=value`), as for any OpenTelemetry exporter.
///
/// `nth`: which of several collectors this is, from 0. What the first is
/// signed in to with is never shown to the others.
///
/// What is told as log records (`logs_with`) goes to `…/v1/logs`.
pub fn send(trace: &Value, to: &str, nth: usize) -> Result<(), String> {
    post(trace, to, nth).map_err(|(_, why)| why)
}

/// The variable that holds the headers of a collector.
fn headers_of(nth: usize) -> String {
    match nth {
        0 => "OTEL_EXPORTER_OTLP_HEADERS".into(),
        n => format!("OTEL_EXPORTER_OTLP_HEADERS_{}", n + 1),
    }
}

/// The same, and of one that was not taken, whether it may be another time.
pub(crate) fn post(trace: &Value, to: &str, nth: usize) -> Result<(), (bool, String)> {
    let logs = trace["resourceLogs"].is_array();
    let base = to.trim_end_matches('/');
    let url = match (base.strip_suffix("/v1/traces"), logs) {
        (Some(_), false) => to.to_string(),
        (own, true) => format!("{}/v1/logs", own.unwrap_or(base)),
        (None, false) => format!("{base}/v1/traces"),
    };
    let mut req = ureq::post(&url)
        .timeout(std::time::Duration::from_secs(30))
        .set("content-type", "application/json");
    if let Ok(headers) = std::env::var(headers_of(nth)) {
        for h in headers.split(',') {
            if let Some((k, v)) = h.split_once('=') {
                // Written as in an address: `Bearer%20...`.
                req = req.set(k.trim(), &crate::db::percent_decoded(v.trim()));
            }
        }
    }
    match req.send_string(&trace.to_string()) {
        Ok(said) => {
            // Read to its end, so that the connection is let go as it should.
            let _ = said.into_string();
            Ok(())
        }
        Err(ureq::Error::Status(code, _)) => Err((
            // What it cannot read it never will, and many take no records.
            !(matches!(code, 400 | 413 | 422) || logs && matches!(code, 404 | 405 | 501)),
            format!("{url} answered {code}"),
        )),
        Err(e) => Err((true, format!("{url}: {e}"))),
    }
}
