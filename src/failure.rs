//! What kind of failure it was.
//!
//! A tool or a model that fails says it in words, and in an HTTP status when
//! it speaks HTTP. A program that wants to treat a lapsed credential
//! differently from a service that is briefly down needs those words and
//! numbers read into a short, closed list. This is that list, and the one
//! place that reads them (SPEC §7, "Failure kinds").

use crate::ast::{Action, Jitter, Lasts, Only, Pause};

/// The closed set of failure kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailKind {
    /// Passing: a 5xx, a timeout, a dropped connection. Asked again later, it works.
    Transient,
    /// The credential is missing, expired or refused (401, 403).
    Auth,
    /// A limit is reached (402, 429): there is room again later, not now.
    Quota,
    /// The call was malformed (400, 409, 422): the same call fails the same way.
    Validation,
    /// The tool cannot do this (404, 405, 410, 501): asking again changes nothing.
    Capability,
    /// The tool is not connected, or its server is not there.
    Unavailable,
    /// The model's own result was refused: a type or an `ensure`, or no result.
    Output,
    /// The model will not do it, and said so.
    Declined,
    /// None of the above (a gate, a person's no, a turn limit).
    Other,
}

impl FailKind {
    pub const ALL: [FailKind; 9] = [
        FailKind::Transient,
        FailKind::Auth,
        FailKind::Quota,
        FailKind::Validation,
        FailKind::Capability,
        FailKind::Unavailable,
        FailKind::Output,
        FailKind::Declined,
        FailKind::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FailKind::Transient => "transient",
            FailKind::Auth => "auth",
            FailKind::Quota => "quota",
            FailKind::Validation => "validation",
            FailKind::Capability => "capability",
            FailKind::Unavailable => "unavailable",
            FailKind::Output => "output",
            FailKind::Declined => "declined",
            FailKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<FailKind> {
        FailKind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// Whether it is what a service said, and not of a model's own result,
    /// a person's no or a limit of the program.
    pub fn of_a_service(self) -> bool {
        !matches!(
            self,
            FailKind::Output | FailKind::Declined | FailKind::Other
        )
    }

    /// The names, for a message that lists them.
    pub fn names() -> String {
        FailKind::ALL
            .iter()
            .map(|k| k.name())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// What a tool's own declaration says of one answer: `fails 409 as ok`,
/// `fails "quota exceeded" as quota`.
#[derive(Debug, Clone, PartialEq)]
pub enum FailClass {
    Kind(FailKind),
    /// Not a failure at all: what the service said is the answer.
    Ok,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FailRule {
    pub status: Option<u16>,
    /// Matched without regard to case, anywhere in what the tool said.
    pub text: Option<String>,
    pub class: FailClass,
    pub line: usize,
}

impl FailRule {
    fn matches(&self, status: Option<u16>, msg: &str) -> bool {
        match (&self.status, &self.text) {
            (Some(s), _) => status == Some(*s),
            (None, Some(t)) => msg.to_lowercase().contains(&t.to_lowercase()),
            (None, None) => false,
        }
    }
}

/// A failure as the run holds it.
#[derive(Debug, Clone)]
pub struct Failure {
    pub kind: FailKind,
    /// The full tool name, empty for a model.
    pub tool: String,
    /// The tool set (`crm`), or the agent's provider for a model.
    pub source: String,
    pub status: Option<u16>,
    pub reason: String,
    /// What the service asked us to wait, from `Retry-After`.
    pub wait_ms: Option<u64>,
    /// Where another attempt can go on, and not from the beginning.
    pub goes_on: Option<Box<GoesOn>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GoesOn {
    /// The agent whose model could not be had in the middle of its work: its
    /// next attempt goes on from there.
    Lost(String),
    /// The turn, by its key, whose result was refused: the agent could mend
    /// it there (`retry 2 in place`).
    Refused(String),
}

impl Failure {
    pub fn of_output(reason: &str) -> Failure {
        Failure {
            kind: FailKind::Output,
            tool: String::new(),
            source: String::new(),
            status: None,
            reason: reason.to_string(),
            wait_ms: None,
            goes_on: None,
        }
    }

    /// The call was not one the tool takes, however often it was made.
    pub fn of_call(reason: String) -> Failure {
        Failure {
            kind: FailKind::Validation,
            reason,
            ..Failure::of_output("")
        }
    }

    pub fn of_tool(full: &str, msg: &str, rules: &[FailRule]) -> Failure {
        let source = full.split_once('.').map(|x| x.0).unwrap_or(full);
        let (kind, status) = classify(msg, rules);
        Failure {
            kind,
            tool: full.to_string(),
            source: source.to_string(),
            status,
            reason: msg.to_string(),
            wait_ms: retry_after_ms(msg),
            goes_on: None,
        }
    }

    /// Of a workflow offered as a tool, whose failure has been read already.
    pub fn of_workflow(full: &str, kind: FailKind, why: &str) -> Failure {
        Failure {
            kind,
            ..Failure::of_tool(full, why, &[])
        }
    }

    pub fn of_model(agent: &str, msg: &str) -> Failure {
        let (kind, status) = classify(msg, &[]);
        Failure {
            kind,
            tool: String::new(),
            source: agent.to_string(),
            status,
            reason: msg.to_string(),
            wait_ms: retry_after_ms(msg),
            goes_on: None,
        }
    }

    /// Whether the model was not there to answer, whatever it was asked.
    pub fn unanswered(&self) -> bool {
        matches!(
            self.kind,
            FailKind::Transient | FailKind::Quota | FailKind::Auth | FailKind::Unavailable
        )
    }

    /// The engine's own word for it, where no service gave it one.
    fn own_code(&self) -> Option<&'static str> {
        if let (Some(c), None) = (code_given(&self.reason), self.status) {
            return Some(c);
        }
        match (self.kind, self.status) {
            (_, Some(_)) => None,
            (FailKind::Declined, _) => Some(DECLINED),
            _ if crate::rest::said(&self.reason) => Some(UNREACHABLE),
            (FailKind::Output, _) if self.reason.starts_with("ensure failed: ") => {
                Some(ENSURE_FAILED)
            }
            (FailKind::Output, _) => Some(WRONG_TYPE),
            _ => code_by_words(&self.reason),
        }
    }

    /// As it goes on the `task.attempt_failed` event.
    pub fn data(&self) -> serde_json::Value {
        let mut d = serde_json::json!({"kind": self.kind.name()});
        if !self.tool.is_empty() {
            d["tool"] = self.tool.clone().into();
        }
        if !self.source.is_empty() {
            d["source"] = self.source.clone().into();
        }
        if let Some(s) = self.status {
            d["status"] = s.into();
        }
        if let Some(c) = code_of(&self.reason) {
            d["code"] = c.into();
        } else if let Some(c) = self.own_code() {
            d["code"] = c.into();
        }
        if let Some(t) = title_of(&self.reason) {
            d["title"] = t.into();
        }
        if let Some(w) = self.wait_ms {
            d["wait_ms"] = w.into();
        }
        if let Some(GoesOn::Lost(agent)) = self.goes_on.as_deref() {
            d["goes_on"] = agent.as_str().into();
        }
        d
    }
}

// What the engine calls the failures it finds itself, for a program to tell
// one from another by (SPEC §6, *The engine's own codes*).
pub const WRONG_TYPE: &str = "wrong_type";
pub const ENSURE_FAILED: &str = "ensure_failed";
pub const EXPRESSION: &str = "expression";
pub const TIMED_OUT: &str = "timed_out";
pub const WENT_QUIET: &str = "went_quiet";
pub const UNREACHABLE: &str = "unreachable";
pub const CONNECTION_LOST: &str = "connection_lost";
pub const NO_RESULT: &str = "no_result";
pub const DECLINED: &str = "model_declined";
pub const REJECTED: &str = "rejected";
pub const NOT_ALLOWED: &str = "not_allowed";
pub const LIMIT_REACHED: &str = "limit_reached";
pub const TRIPPED: &str = "tripped";
pub const NOT_SENT: &str = "not_sent";

pub const CODES: [&str; 14] = [
    WRONG_TYPE,
    ENSURE_FAILED,
    EXPRESSION,
    TIMED_OUT,
    WENT_QUIET,
    UNREACHABLE,
    CONNECTION_LOST,
    NO_RESULT,
    DECLINED,
    REJECTED,
    NOT_ALLOWED,
    LIMIT_REACHED,
    TRIPPED,
    NOT_SENT,
];

/// The word of the engine's that this is, if it is one.
pub fn own(code: &str) -> Option<&'static str> {
    CODES.into_iter().find(|c| *c == code)
}

thread_local! {
    /// The last failure the engine found here, and what it calls it.
    static GIVEN: std::cell::RefCell<Option<(&'static str, String)>> =
        const { std::cell::RefCell::new(None) };
}

/// `why`, found by the engine itself: what it calls it is kept beside the
/// words, which go up as they are and may have others put before them.
pub fn coded(code: &'static str, why: String) -> String {
    GIVEN.with(|g| *g.borrow_mut() = Some((code, why.clone())));
    why
}

/// What a call was given cannot be sent, and no request went out. The words
/// are the engine's, of a value that the caller gave: an agent may read them.
pub fn unsent(why: String) -> String {
    coded(NOT_SENT, why)
}

/// The same, unless what stands inside it has a word of its own already.
pub fn coded_if_none(code: &'static str, why: String) -> String {
    match code_given(&why) {
        Some(_) => why,
        None => coded(code, why),
    }
}

/// What the engine called the failure these words tell of.
pub fn code_given(why: &str) -> Option<&'static str> {
    GIVEN.with(|g| {
        let g = g.borrow();
        let (code, said) = g.as_ref()?;
        (!said.is_empty() && why.contains(said.as_str())).then_some(*code)
    })
}

/// For a thread that works in the place of another.
pub fn given() -> Option<(&'static str, String)> {
    GIVEN.with(|g| g.borrow().clone())
}

pub fn take_given(from: Option<(&'static str, String)>) {
    if from.is_some() {
        GIVEN.with(|g| *g.borrow_mut() = from);
    }
}

/// A call that no answer came to: from the words that say why, as its kind.
fn code_by_words(msg: &str) -> Option<&'static str> {
    let low = msg.to_lowercase();
    if low.contains("went quiet") {
        return Some(WENT_QUIET);
    }
    let of = [
        (UNREACHABLE, UNREACHED),
        (TIMED_OUT, LATE),
        (CONNECTION_LOST, LOST),
    ];
    (of.into_iter().find(|(_, words)| has(&low, words))).map(|(c, _)| c)
}

const UNREACHED: &[&str] = &[
    "nothing is listening there",
    "host name is not found",
    "connection refused",
    "no connection within",
];

const LATE: &[&str] = &[
    "timed out",
    "timeout",
    "no answer within",
    "was not done within",
    "was still under way after",
    "deadline_exceeded",
    "deadline exceeded",
];

const LOST: &[&str] = &[
    "connection reset",
    "connection closed",
    "body closed before",
    "the stream broke off",
    "broken pipe",
    "unexpected eof",
];

/// The type of a failure as a value, and of its kind. The program has them
/// where it names one, and where `work(...)` gives one.
pub const FAILURE: &str = "Failure";
pub const KIND: &str = "FailureKind";

/// Among what a program reads (`File::asked`): `isolated as x with failure`.
pub const ASKED: &str = "\u{b7}failure";

/// The two types, where the program reads a failure.
pub fn derive_types(file: &mut crate::ast::File) -> Vec<String> {
    use crate::ast::{Type, TypeDecl};
    // (`work(x)` holds one.)
    let theirs = |t: &&String| **t != crate::staff::WORKED;
    if !file.asked.iter().any(|w| theirs(&w)) {
        return vec![];
    }
    if let Some(own) = (file.types.iter()).find(|t| [FAILURE, KIND].contains(&&*t.name)) {
        return match own.line > 0 && file.asked.contains(ASKED) {
            true => vec![format!(
                "line {}: `{}` is the type of what `isolated ... with failure` gives, and this program has a type of that name: choose another",
                own.line, own.name
            )],
            false => vec![],
        };
    }
    let bare = |name: &str| TypeDecl {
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
    let maybe = |t: Type| Type::Optional(Box::new(t));
    let all = [
        (
            "kind",
            Type::Named(KIND.into()),
            "which of the nine kinds it is",
        ),
        ("reason", Type::Text, "why, in words"),
        (
            "title",
            maybe(Type::Text),
            "what it is in a few words, the same each time: the `title` the service, or a `fail ... title \"...\"`, gave it; none without one",
        ),
        (
            "status",
            maybe(Type::Int),
            "the HTTP status the service gave; none without one",
        ),
        (
            "code",
            maybe(Type::Text),
            "the name the service, or a `fail ... code \"...\"`, gave it, or the engine's own for what it found itself: `timed_out`; none without one",
        ),
        (
            "tool",
            maybe(Type::Text),
            "the tool that failed: `shop.pay`; none for anything else",
        ),
        (
            "step",
            maybe(Type::Text),
            "the step that failed, by the name it gives; none for one that gives none",
        ),
        (
            "path",
            maybe(Type::Text),
            "where in the run it began: `main/pay[2]/charge`, as `leash trace` writes it",
        ),
        (
            "at",
            maybe(Type::Text),
            "where in the program: `main.leash:12`",
        ),
    ];
    file.types.push(TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        choices: FailKind::ALL.iter().map(|k| k.name().into()).collect(),
        ..bare(KIND)
    });
    file.types.push(TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        docs: (all.iter())
            .map(|(n, _, d)| (n.to_string(), d.to_string()))
            .collect(),
        fields: (all.into_iter())
            .map(|(n, t, _)| (n.to_string(), t))
            .collect(),
        ..bare(FAILURE)
    });
    vec![]
}

/// That of a step, from the event that says it failed. `was`: what is known
/// of its last attempt, where the event itself says no more than why.
pub fn of_a_step(
    d: &serde_json::Value,
    e: &serde_json::Value,
    was: &serde_json::Value,
) -> serde_json::Value {
    let mut f = d.clone();
    for k in ["tool", "status", "code", "title", "kind"] {
        if f[k].is_null() && was.is_object() {
            f[k] = was[k].clone();
        }
    }
    let last = e["path"].as_str().unwrap_or("").rsplit('/').next();
    f["step"] = last.unwrap_or("").split('[').next().into();
    f["path"] = e["path"].clone();
    as_value(&f)
}

/// The name a service gives an error, in the answer that says it failed:
/// `{"error": {"code": "card_declined"}}`, `{"code": "over_limit"}`,
/// `{"error": "invalid_grant"}`, `{"type": "https://.../out-of-stock"}`.
pub fn code_of(msg: &str) -> Option<String> {
    use serde_json::Value;
    status_of(msg)?;
    let body = &msg[msg.find('{')?..];
    let name = |v: &Value| match v {
        Value::String(s) if !s.is_empty() && s.len() <= 200 && !s.contains(char::is_whitespace) => {
            Some(s.clone())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let whole = serde_json::Deserializer::from_str(body).into_iter::<Value>();
    if let Some(Ok(v)) = whole.into_iter().next() {
        let first = &v["errors"][0];
        let at = [
            &v["error"]["code"],
            &v["code"],
            &first["code"],
            &v["error"],
            &v["type"],
        ];
        return at.into_iter().find_map(name);
    }
    // Cut short: the first `"code": "..."` of what there is.
    let rest = &body[body.find("\"code\"")? + 6..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    name(&Value::from(&rest[..rest.find('"')?]))
}

/// The `title` a service gives an error beside what it says of this one, as
/// in a problem document (RFC 9457): `{"title": "Out of stock", "detail":
/// "..."}`.
pub fn title_of(msg: &str) -> Option<String> {
    use serde_json::Value;
    status_of(msg)?;
    let body = &msg[msg.find('{')?..];
    let whole = serde_json::Deserializer::from_str(body).into_iter::<Value>();
    let v = whole.into_iter().next()?.ok()?;
    let said = |v: &Value| {
        let t = v.as_str()?.trim();
        (!t.is_empty() && t.len() <= 200 && !t.contains(char::is_control)).then(|| t.to_string())
    };
    (said(&v["title"]))
        .or_else(|| said(&v["error"]["title"]))
        .or_else(|| said(&v["errors"][0]["title"]))
}

/// A failure as the program reads it, from the data a run holds it as.
pub fn as_value(f: &serde_json::Value) -> serde_json::Value {
    let text = |k: &str| match f[k].as_str() {
        Some(s) if !s.is_empty() => serde_json::json!(s),
        _ => serde_json::Value::Null,
    };
    serde_json::json!({
        "kind": f["kind"].as_str().unwrap_or("other"),
        "reason": f["reason"].as_str().unwrap_or(""),
        "title": text("title"),
        "status": f["status"],
        "code": text("code"),
        "tool": text("tool"),
        "step": text("step"),
        "path": text("path"),
        "at": text("at"),
    })
}

/// A failure as `leash status` and the server tell it: its kind, why, and
/// Where it began, for a person: `main.leash:12, in main/pay[2]/charge`.
pub fn place(d: &serde_json::Value) -> Option<String> {
    let at = d["at"].as_str()?;
    Some(match d["path"].as_str() {
        Some(p) => format!("{at}, in {p}"),
        None => at.to_string(),
    })
}

/// what else its event says of it.
pub fn said(d: &serde_json::Value) -> serde_json::Value {
    let mut f = serde_json::json!({
        "kind": d["kind"].as_str().unwrap_or("other"), "reason": d["reason"],
    });
    for k in ["code", "title", "status", "tool", "step", "path", "at"] {
        if !d[k].is_null() && d[k] != "" {
            f[k] = d[k].clone();
        }
    }
    f
}

/// Why something failed, or was stopped, as an `on fail` and an `undo` read it.
pub const REASON: &str = "failure_reason";

/// Whether a workflow that is undone was told to stop, as its `undo`s read
/// it: `false` when it failed.
pub const STOPPED: &str = "stopped";

/// The names an `on fail` message can read, besides the program's own. They
/// give way to a program's own name of the same spelling.
pub const NAMES: [&str; 10] = [
    "failure",
    "source",
    "failed_tool",
    "failure_status",
    "failure_code",
    "failure_title",
    "failure_step",
    "failure_path",
    "failure_at",
    REASON,
];

/// What a hook's message reads of what happened: why the workflow failed or
/// was stopped, once it has. Nothing has failed where the others are played.
pub fn told_to(h: &crate::ast::Hook) -> &'static [&'static str] {
    use crate::ast::Hook;
    match h {
        Hook::OnFail(..) => &NAMES,
        Hook::OnError(_) => &["failure", REASON],
        Hook::OnCancel(_) => &[REASON],
        Hook::OnFinalize(_) => &[REASON, STOPPED],
        _ => &[],
    }
}

/// The HTTP status a message carries: the engine writes `HTTP 429 from ...`.
pub fn status_of(msg: &str) -> Option<u16> {
    let at = msg.find("HTTP ")?;
    let digits: String = msg[at + 5..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let n: u16 = digits.parse().ok()?;
    (100..600).contains(&n).then_some(n)
}

/// Whether the service said no to the request itself: what it was asked for
/// was not done; or it was never sent. A time-out, a conflict or a service
/// that is busy says no such thing.
pub fn refused(msg: &str) -> bool {
    let no = [400, 401, 403, 404, 405, 406, 410, 411, 413, 414, 415, 422];
    status_of(msg).is_some_and(|s| no.contains(&s)) || code_given(msg) == Some(NOT_SENT)
}

/// `(retry after 3600s)`, as the engine writes what a service asked.
pub fn retry_after_ms(msg: &str) -> Option<u64> {
    let at = msg.find("retry after ")?;
    let digits: String = msg[at + 12..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u64>().ok().map(|s| s * 1000)
}

fn has(low: &str, words: &[&str]) -> bool {
    words.iter().any(|w| low.contains(w))
}

/// The kind of a failure from what was said, and the status if there was one.
/// A rule of the tool's own declaration is read first; then the status; then
/// the words; what none of them place is `other`.
pub fn classify(msg: &str, rules: &[FailRule]) -> (FailKind, Option<u16>) {
    let status = status_of(msg).or_else(|| crate::grpc::named(msg));
    for r in rules {
        if r.matches(status, msg) {
            if let FailClass::Kind(k) = r.class {
                return (k, status);
            }
        }
    }
    // A price is no limit that passes: the same call is refused the same way.
    if msg.contains("asks to be paid") {
        return (FailKind::Validation, status);
    }
    // Nor is a card its bank will not take: there is no more room later.
    if status == Some(402) && has(&msg.to_lowercase(), DECLINED_CARD) {
        return (FailKind::Validation, status);
    }
    // Not asked at all, whatever its service said when it last was.
    if crate::rest::said(msg) {
        return (FailKind::Unavailable, None);
    }
    // A sign-in that knows neither the program nor what it showed, or whose
    // token is not one of those that are taken: with 400 as often as 401.
    if let Some((_, said)) = msg.split_once("the sign-in at ") {
        let who = [
            "invalid_client",
            "invalid_grant",
            "unauthorized_client",
            "access_denied",
        ];
        let its = |e: &&str| said.contains(&format!(": {e}"));
        if who.iter().any(its) || said.contains("`issued_by` takes") {
            return (FailKind::Auth, status);
        }
    }
    // The providers' own words for it, as a test may write them.
    let by_agent = msg
        .strip_prefix("agent `")
        .and_then(|m| m.split_once("`: "));
    let word = by_agent.map_or(msg, |x| x.1).trim().to_ascii_lowercase();
    let word = word.strip_prefix("stop_reason: ").unwrap_or(&word);
    // What a tool says of a card that was `declined by the bank` is its own.
    let word = match by_agent {
        Some(_) => word.split([':', ' ']).next().unwrap_or(word),
        None => word,
    };
    if msg.contains("the model declined")
        || ["declined", "refusal", "content_filter"].contains(&word)
    {
        return (FailKind::Declined, status);
    }
    if let Some(s) = status {
        let k = match s {
            401 | 403 | 407 => Some(FailKind::Auth),
            402 | 429 => Some(FailKind::Quota),
            404 | 405 | 410 | 501 => Some(FailKind::Capability),
            408 | 425 | 500..=599 => Some(FailKind::Transient),
            400 | 409 | 413 | 415 | 422 => Some(FailKind::Validation),
            _ => None,
        };
        // A gateway that says "not connected" in a 502 is still not connected.
        let low = msg.to_lowercase();
        if let Some(k) = k {
            if k == FailKind::Transient && has(&low, UNCONNECTED) {
                return (FailKind::Unavailable, Some(s));
            }
            return (k, Some(s));
        }
    }
    (by_words(msg), status)
}

/// What a payment service says with a `402` of the card, and not of what its
/// caller has left.
const DECLINED_CARD: &[&str] = &[
    "card_declined",
    "card_error",
    "expired_card",
    "incorrect_cvc",
    "incorrect_number",
    "do_not_honor",
    "declined",
];

const UNCONNECTED: &[&str] = &[
    "not connected",
    "no connection for",
    "is not available in this run",
    "disconnected",
    "not been connected",
    "nothing is listening there",
    "host name is not found",
    "connection refused",
];

fn by_words(msg: &str) -> FailKind {
    let low = msg.to_lowercase();
    if has(&low, UNCONNECTED) {
        return FailKind::Unavailable;
    }
    if has(
        &low,
        &[
            "service unavailable",
            "temporarily unavailable",
            "timed out",
            "timeout",
            "went quiet",
            "was not done within",
            "was still under way after",
            "connection reset",
            "connection closed",
            "body closed before",
            "the stream broke off",
            "broken pipe",
            "unexpected eof",
            "overloaded",
            "try again",
            "bad gateway",
            "gateway time",
        ],
    ) {
        return FailKind::Transient;
    }
    if has(&low, &["unavailable", "unconnected", "not reachable"]) {
        return FailKind::Unavailable;
    }
    if has(
        &low,
        &[
            "unauthorized",
            "unauthenticated",
            "forbidden",
            "authentication",
            "invalid api key",
            "invalid_api_key",
            "invalid_grant",
            "expired token",
            "token expired",
            "token has expired",
            "invalid token",
            "permission denied",
            "not authorized",
            "reconnect",
        ],
    ) {
        return FailKind::Auth;
    }
    if has(
        &low,
        &[
            "rate limit",
            "rate_limit",
            "quota",
            "too many requests",
            "insufficient_quota",
            "payment required",
            "billing",
        ],
    ) {
        return FailKind::Quota;
    }
    if has(
        &low,
        &[
            "not supported",
            "unsupported",
            "does not support",
            "not implemented",
            "unknown tool",
            "no such tool",
            "cannot do that",
            "not able to",
        ],
    ) {
        return FailKind::Capability;
    }
    if has(
        &low,
        &[
            "invalid argument",
            "invalid_request",
            "invalid request",
            "missing required",
            "validation",
            "malformed",
            "unprocessable",
            "bad request",
            "is required",
        ],
    ) {
        return FailKind::Validation;
    }
    FailKind::Other
}

/// How long to wait before retry number `n` (1 is the first retry), with
/// `base` the first wait: `by` times as long each time (in hundredths; 200
/// is twice), to `most`, or an hour where nothing is said.
pub fn backoff_ms(base: u64, n: u32, by: u32, most: Option<u64>) -> u64 {
    let most = most.unwrap_or(3_600_000);
    let mut ms = u128::from(base);
    for _ in 1..n.min(2_000) {
        if ms >= u128::from(most) || by <= 100 {
            break;
        }
        ms = ms * u128::from(by) / 100;
    }
    (ms as u64).min(most)
}

/// The actions of an `on fail` that play for every failure: all that come
/// before the first `on fail <kind>` section.
pub fn plain(acts: &[Action]) -> &[Action] {
    let end = acts
        .iter()
        .position(|a| matches!(a, Action::Kind(..)))
        .unwrap_or(acts.len());
    &acts[..end]
}

/// One section of an `on fail`: the failures it is for, and what it does.
#[derive(Clone, Copy)]
pub struct Section<'a> {
    pub kinds: &'a [FailKind],
    pub when: Option<&'a Only>,
    pub line: usize,
    pub acts: &'a [Action],
}

impl Section<'_> {
    /// Whether a failure of this kind may be its own: what its `when` says
    /// is asked beside.
    pub fn takes(&self, kind: FailKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    /// `on fail transient when ...`, as it is written.
    pub fn head(&self) -> String {
        let names: Vec<&str> = self.kinds.iter().map(|k| k.name()).collect();
        let mut head = "on fail".to_string();
        if !names.is_empty() {
            head.push_str(&format!(" {}", names.join(", ")));
        }
        if let Some(w) = self.when {
            head.push_str(&format!(" when {}", w.src));
        }
        head
    }
}

/// Each section of the list, as written.
pub fn sections(acts: &[Action]) -> Vec<Section<'_>> {
    let mut out: Vec<Section> = vec![];
    let begins = |a: &Action| matches!(a, Action::Kind(..));
    let mut i = plain(acts).len();
    while let Some(Action::Kind(kinds, line, when)) = acts.get(i) {
        let next = acts[i + 1..].iter().position(begins);
        let end = next.map_or(acts.len(), |p| i + 1 + p);
        out.push(Section {
            kinds,
            when: when.as_ref(),
            line: *line,
            acts: &acts[i + 1..end],
        });
        i = end;
    }
    out
}

/// A word that is no kind of failure.
pub fn no_kind(name: &str, line: usize) -> String {
    let hint = crate::check::near(name, FailKind::ALL.iter().map(|k| k.name()));
    format!(
        "line {line}: `{name}` is not a kind of failure{hint} (the kinds: {})",
        FailKind::names()
    )
}

/// What stands between `on fail` and its block: the kinds it is for, the
/// condition, and the line.
pub type Head = (Vec<FailKind>, usize, Option<Only>);

/// One `on fail`, as it is written.
pub enum Written {
    /// `on fail transient { ... }`; with no head, the plain block.
    One(Option<Head>, Vec<Action>),
    /// `on fail as patient`: all that this one says.
    As(Vec<Action>),
}

/// Joins what an `on fail` says into the list that holds a level's policy.
/// One used by name says what is left to say: what the level says itself, for
/// a kind or for every failure, holds before it.
pub fn join(list: &mut Vec<Action>, w: Written) -> Result<(), String> {
    let named = match w {
        Written::One(head, acts) => return merge(list, head, acts),
        Written::As(named) => named,
    };
    let own = std::mem::take(list);
    match plain(&own).is_empty() {
        true => list.extend(plain(&named).iter().cloned()),
        false => list.extend(plain(&own).iter().cloned()),
    }
    list.extend(own[plain(&own).len()..].iter().cloned());
    for s in sections(&named) {
        let said = |k: &FailKind| {
            let own = sections(&own);
            s.when.is_none() && own.iter().any(|o| o.when.is_none() && o.kinds.contains(k))
        };
        let kinds: Vec<FailKind> = s.kinds.iter().copied().filter(|k| !said(k)).collect();
        if kinds.is_empty() && !s.kinds.is_empty() {
            continue;
        }
        list.push(Action::Kind(kinds, s.line, s.when.cloned()));
        list.extend(s.acts.iter().cloned());
    }
    Ok(())
}

/// Joins an `on fail` block into the list that holds a level's policy.
/// `head` is None for the plain block. Order does not matter between the
/// plain actions, which go first, and the sections; among the sections of
/// one kind, those with a condition are read first, in the order written.
pub fn merge(list: &mut Vec<Action>, head: Option<Head>, acts: Vec<Action>) -> Result<(), String> {
    match head {
        None => {
            if !plain(list).is_empty() {
                return Err("two `on fail`".into());
            }
            let rest = list.split_off(0);
            list.extend(acts);
            list.extend(rest);
        }
        Some((ks, line, when)) => {
            if when.is_none() {
                for k in &ks {
                    if sections(list)
                        .iter()
                        .any(|s| s.when.is_none() && s.kinds.contains(k))
                    {
                        return Err(format!("two `on fail {}`", k.name()));
                    }
                }
            }
            list.push(Action::Kind(ks, line, when));
            list.extend(acts);
        }
    }
    Ok(())
}

/// Gives a list that says nothing of trying again the retries of another,
/// for the kinds it has no section of: how it ends stays its own.
pub fn tries_of(own: &mut Vec<Action>, all: &[Action]) {
    let tries = |a: &&Action| {
        matches!(
            a,
            Action::Retry(_)
                | Action::InPlace
                | Action::For(_)
                | Action::Backoff(..)
                | Action::Wait(_)
        )
    };
    if own.iter().any(|a| tries(&a)) {
        return;
    }
    let mut out: Vec<Action> = plain(all).iter().filter(tries).cloned().collect();
    out.extend(own.iter().cloned());
    for s in sections(all) {
        let kinds: Vec<FailKind> = (s.kinds.iter().copied())
            .filter(|k| !sections(own).iter().any(|o| o.takes(*k)))
            .collect();
        let how: Vec<Action> = s.acts.iter().filter(tries).cloned().collect();
        if !how.is_empty() && !kinds.is_empty() {
            out.push(Action::Kind(kinds, s.line, s.when.cloned()));
            out.extend(how);
        }
    }
    *own = out;
}

/// Whether a list of `on fail` actions has a section for the kind, whatever
/// its condition.
pub fn handles(acts: &[Action], kind: FailKind) -> bool {
    sections(acts).iter().any(|s| s.takes(kind))
}

/// The sections of a list that may take a failure of this kind, in the order
/// they are asked: those with a condition first. Each with its place.
pub fn candidates(acts: &[Action], kind: FailKind) -> Vec<(usize, Section<'_>)> {
    let all = sections(acts).into_iter().enumerate();
    let mut some: Vec<_> = all.filter(|(_, s)| s.takes(kind)).collect();
    some.sort_by_key(|(i, s)| (s.when.is_none(), *i));
    some
}

/// The kind a failure is treated as where nothing is written for its own.
/// Nobody was listening at the address: a service that is started again is
/// back in a moment, and a program that says what it does with a passing
/// failure means this one too.
pub fn read_as(acts: &[Action], kind: FailKind, reason: &str) -> FailKind {
    let refused = || {
        let said = reason.to_ascii_lowercase();
        said.contains("connection refused") || said.contains("nothing is listening")
    };
    let own = || sections(acts).iter().any(|s| s.takes(kind));
    match kind {
        FailKind::Unavailable if refused() && !own() => FailKind::Transient,
        k => k,
    }
}

/// How a section's retries read: the count, the wait before each, and the
/// base of the backoff, in milliseconds.
pub struct Retries {
    pub count: u32,
    pub wait: Option<Option<u64>>,
    pub backoff: Option<u64>,
    /// How many times longer each wait is than the one before, in hundredths.
    pub by: u32,
    /// How much longer (`plus 5s`), where it is said so.
    pub plus: Option<u64>,
    /// The longest one wait of the backoff may be (`up to 30s`).
    pub most: Option<u64>,
    /// How each wait of the backoff is told from those of other runs, where
    /// it is not made longer (`more`).
    pub jitter: Jitter,
    /// Or made longer by one, between these two.
    pub more: Option<(u64, u64)>,
    /// How long after the first wait began a try may still begin.
    pub limit: Option<u64>,
}

impl Retries {
    /// How long the backoff holds retry number `n`. `of`: the step, in its
    /// run: what the jitter is made of, so that a run played again waits as
    /// it did, and a thousand runs that failed together do not come back
    /// together.
    pub fn held_ms(&self, n: u32, of: &str) -> u64 {
        let ms = match (self.backoff, self.plus) {
            (None, _) => return 0,
            (Some(b), None) => backoff_ms(b, n, self.by, self.most),
            (Some(b), Some(plus)) => b
                .saturating_add(plus.saturating_mul(u64::from(n.saturating_sub(1))))
                .min(self.most.unwrap_or(3_600_000)),
        };
        let own = |n: u32| u64::from(crate::journal::key_of(&[of, &n.to_string()]));
        if let Some((least, most)) = self.more {
            // `up to` is the longest of them, with what is added: the wait
            // is cut for it, and what tells the runs apart stays. It is not
            // cut under the first: what is added has the room that is left.
            let up = self.most.unwrap_or(u64::MAX);
            let first = self.backoff.unwrap_or(0).min(up);
            let ms = ms.min(up.saturating_sub(most).max(first));
            let most = most.min(up - ms);
            let least = least.min(most);
            return ms + least + (most - least).saturating_mul(own(n) % 1001) / 1000;
        }
        match self.jitter {
            Jitter::Half => ms / 2 + ms / 2 * (own(n) % 1000) / 1000,
            Jitter::Full => ms.saturating_mul(own(n) % 1001) / 1000,
            Jitter::Loose => {
                let (first, up) = (self.backoff.unwrap_or(0), self.most.unwrap_or(3_600_000));
                let mut ms = first.min(up);
                // (After so many the first of them no longer matters.)
                for n in n.saturating_sub(200).max(1)..=n {
                    let to = ms.saturating_mul(u64::from(self.by)) / 100;
                    let more = to.saturating_sub(first);
                    ms = (first + more.saturating_mul(own(n) % 1001) / 1000).min(up);
                }
                ms
            }
            Jitter::None | Jitter::Between(..) => ms,
        }
    }

    /// How long retry number `n` is held in all. `f`: the failure, which may
    /// say how long the service asked for.
    pub fn waits_ms(&self, f: &serde_json::Value, n: u32, of: &str) -> u64 {
        let asked = || f["wait_ms"].as_u64().unwrap_or(60_000);
        let own = self.wait.map_or(0, |w| w.unwrap_or_else(asked));
        own.saturating_add(self.held_ms(n, of))
    }
}

/// Whether a section says only how to try again: once that is spent, what
/// the plain `on fail` says at its end is played.
pub fn hands_on(sect: &[Action]) -> bool {
    let tries = |a: &Action| {
        matches!(
            a,
            Action::Retry(_)
                | Action::InPlace
                | Action::For(_)
                | Action::Wait(_)
                | Action::Backoff(..)
                | Action::Log(_)
        )
    };
    sect.iter().all(tries)
}

/// Whether what failed is gone on without: `on fail { ... skip }`.
pub fn skips(acts: &[Action]) -> bool {
    acts.iter().any(|a| matches!(a, Action::Skip))
}

/// `retry 2 in place`: whether a refused result is mended in the conversation
/// it was handed in in. `list`: a section, or the plain part of a policy.
pub fn in_place(list: &[Action]) -> bool {
    list.iter().any(|a| matches!(a, Action::InPlace))
}

/// `retry unlimited`: tried again until it works.
pub fn for_ever(a: &Action) -> bool {
    matches!(a, Action::Retry(n) if *n >= crate::ast::UNLIMITED)
}

/// The same, before any run: what is worked out there is not known here.
pub fn retries(sect: &[Action]) -> Retries {
    let known = |p: &Pause| -> Result<Option<u64>, ()> {
        Ok(match p.how {
            Lasts::Fixed => crate::expr::fine_ms(&p.said).map(|ms| ms as u64),
            _ => None,
        })
    };
    retries_by(sect, known).unwrap_or_else(|()| unreachable!("a time written out"))
}

/// `long`: how long each of its times is, in milliseconds.
pub fn retries_by<E>(
    sect: &[Action],
    mut long: impl FnMut(&Pause) -> Result<Option<u64>, E>,
) -> Result<Retries, E> {
    let mut r = Retries {
        count: 0,
        wait: None,
        backoff: None,
        by: 200,
        plus: None,
        most: None,
        jitter: Jitter::None,
        more: None,
        limit: None,
    };
    for a in sect {
        match a {
            Action::Retry(n) => r.count += n,
            Action::Wait(d) => {
                r.wait = Some(match d {
                    Some(d) => long(d)?,
                    None => None,
                })
            }
            Action::Backoff(b) => {
                r.backoff = long(&b.first)?;
                r.by = b.by.unwrap_or(200);
                if let Some(most) = &b.most {
                    r.most = long(most)?;
                }
                if let Some(plus) = &b.plus {
                    r.plus = long(plus)?;
                }
                r.jitter = b.jitter.clone();
                if let Jitter::Between(least, most) = &b.jitter {
                    let (least, most) = (long(least)?, long(most)?);
                    r.more = least.zip(most).map(|(a, b)| (a.min(b), a.max(b)));
                }
            }
            Action::For(d) => r.limit = long(d)?,
            _ => {}
        }
    }
    Ok(r)
}

/// A failure the tool's declaration takes for an answer (`fails 409 as ok`):
/// what the service said, as the value it spells.
pub fn taken_as_done(msg: &str, rules: &[FailRule]) -> Option<serde_json::Value> {
    let status = status_of(msg);
    let body = said_by_the_service(msg)?;
    done(status, body, rules)
        .then(|| serde_json::from_str(body).unwrap_or(serde_json::Value::String(body.to_string())))
}

/// Whether the first of a tool's `fails` lines that speaks of this answer says
/// `as ok`.
pub fn done(status: Option<u16>, body: &str, rules: &[FailRule]) -> bool {
    let first = rules.iter().find(|r| r.matches(status, body));
    first.is_some_and(|r| r.class == FailClass::Ok)
}

/// What the service said, of a failure's words: `HTTP 409 from POST
/// https://host/path: what it said`, or as a test writes it, `HTTP 409 what it
/// said`. None where the words are the engine's own: nothing answered.
fn said_by_the_service(msg: &str) -> Option<&str> {
    let body = match msg.strip_prefix("HTTP ").and_then(|m| m.get(3..)) {
        Some(a) if a.starts_with(" from ") => a.find(": ").map_or("", |i| &a[i + 2..]),
        Some(a) => a.trim_start_matches(':').trim_start(),
        None if NOBODY.iter().any(|w| msg.contains(w)) => return None,
        None => msg,
    };
    // How long it asks to be left alone is written after it.
    let cut = body
        .strip_suffix("s)")
        .map(|b| b.trim_end_matches(|c: char| c.is_ascii_digit()))
        .and_then(|b| b.strip_suffix(" (retry after "));
    Some(cut.unwrap_or(body))
}

/// The engine's words for a service that gave no answer.
const NOBODY: [&str; 4] = [
    " could not be reached (",
    "it went quiet: ",
    " was not done within ",
    "the stream broke off",
];

/// Whether any `on fail` of the program has a section for the kind.
pub fn program_handles(file: &crate::ast::File, kind: FailKind) -> bool {
    use crate::ast::{Hook, Step};
    fn steps(list: &[Step], kind: FailKind) -> bool {
        list.iter().any(|s| {
            let own = match s {
                Step::Task(t) => t.on_fail.as_deref().is_some_and(|a| handles(a, kind)),
                Step::Call(c) => c.on_fail.as_deref().is_some_and(|a| handles(a, kind)),
                Step::For(f) => f.again.as_ref().is_some_and(|a| handles(&a.acts, kind)),
                Step::Workflow(w) => workflow(&w.body, kind),
                _ => false,
            };
            own || s.blocks().into_iter().any(|b| steps(b, kind))
        })
    }
    fn workflow(b: &crate::ast::Body, kind: FailKind) -> bool {
        b.hooks
            .iter()
            .any(|h| matches!(h, Hook::OnFail(a, _) if handles(a, kind)))
            || steps(&b.steps, kind)
    }
    file.agents
        .iter()
        .any(|a| a.on_fail.as_ref().is_some_and(|(l, _)| handles(l, kind)))
        || file.workflows.iter().any(|w| workflow(&w.body, kind))
}

#[cfg(test)]
mod tests {
    use super::backoff_ms;

    #[test]
    fn each_wait_is_so_many_times_the_one_before() {
        let waits =
            |by, most| -> Vec<u64> { (1..=6).map(|n| backoff_ms(2_000, n, by, most)).collect() };
        assert_eq!(
            waits(200, None),
            [2_000, 4_000, 8_000, 16_000, 32_000, 64_000]
        );
        assert_eq!(
            waits(300, Some(30_000)),
            [2_000, 6_000, 18_000, 30_000, 30_000, 30_000]
        );
        assert_eq!(
            waits(150, None),
            [2_000, 3_000, 4_500, 6_750, 10_125, 15_187]
        );
        assert_eq!(waits(100, None), [2_000; 6]);
        assert_eq!(backoff_ms(2_000, u32::MAX, 101, None), 3_600_000);
    }
}
