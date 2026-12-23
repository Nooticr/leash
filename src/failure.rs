//! What kind of failure it was.
//!
//! A tool or a model that fails says it in words, and in an HTTP status when
//! it speaks HTTP. A program that wants to treat a lapsed credential
//! differently from a service that is briefly down needs those words and
//! numbers read into a short, closed list. This is that list, and the one
//! place that reads them (SPEC §7, "Failure kinds").

use crate::ast::Action;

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
    /// None of the above (a gate, a person's no, a turn limit).
    Other,
}

impl FailKind {
    pub const ALL: [FailKind; 8] = [
        FailKind::Transient,
        FailKind::Auth,
        FailKind::Quota,
        FailKind::Validation,
        FailKind::Capability,
        FailKind::Unavailable,
        FailKind::Output,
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
            FailKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<FailKind> {
        FailKind::ALL.into_iter().find(|k| k.name() == s)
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
        if let Some(w) = self.wait_ms {
            d["wait_ms"] = w.into();
        }
        d
    }
}

/// The names an `on fail` message can read, besides the program's own. They
/// give way to a program's own name of the same spelling.
pub const NAMES: [&str; 5] = [
    "failure",
    "source",
    "failed_tool",
    "failure_status",
    "failure_reason",
];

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
    let status = status_of(msg);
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
            "connection reset",
            "connection closed",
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
/// `base` the first wait: doubled each time, at most an hour.
pub fn backoff_ms(base: u64, n: u32) -> u64 {
    let shift = n.saturating_sub(1).min(20);
    base.saturating_mul(1u64 << shift).min(3_600_000)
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

/// The actions written for this kind, if the list has a section for it.
pub fn section(acts: &[Action], kind: FailKind) -> Option<&[Action]> {
    let mut i = 0;
    while i < acts.len() {
        if let Action::Kind(kinds, _) = &acts[i] {
            let end = acts[i + 1..]
                .iter()
                .position(|a| matches!(a, Action::Kind(..)))
                .map(|p| i + 1 + p)
                .unwrap_or(acts.len());
            if kinds.contains(&kind) {
                return Some(&acts[i + 1..end]);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

/// Each section of the list: the kinds it is for, the line, its actions.
pub fn sections(acts: &[Action]) -> Vec<(&[FailKind], usize, &[Action])> {
    let mut out = vec![];
    let mut i = 0;
    while i < acts.len() {
        if let Action::Kind(kinds, line) = &acts[i] {
            let end = acts[i + 1..]
                .iter()
                .position(|a| matches!(a, Action::Kind(..)))
                .map(|p| i + 1 + p)
                .unwrap_or(acts.len());
            out.push((kinds.as_slice(), *line, &acts[i + 1..end]));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Joins an `on fail` block into the list that holds a level's policy.
/// `kinds` is None for the plain block. Order does not matter: the plain
/// actions go first, the sections after.
pub fn merge(
    list: &mut Vec<Action>,
    kinds: Option<(Vec<FailKind>, usize)>,
    acts: Vec<Action>,
) -> Result<(), String> {
    match kinds {
        None => {
            if !plain(list).is_empty() {
                return Err("two `on fail`".into());
            }
            let rest = list.split_off(0);
            list.extend(acts);
            list.extend(rest);
        }
        Some((ks, line)) => {
            for k in &ks {
                if section(list, *k).is_some() {
                    return Err(format!("two `on fail {}`", k.name()));
                }
            }
            list.push(Action::Kind(ks, line));
            list.extend(acts);
        }
    }
    Ok(())
}

/// Whether a list of `on fail` actions has a section for the kind.
pub fn handles(acts: &[Action], kind: FailKind) -> bool {
    section(acts, kind).is_some()
}

/// How a section's retries read: the count, the wait before each, and the
/// base of the backoff, in milliseconds.
pub struct Retries {
    pub count: u32,
    pub wait: Option<Option<u64>>,
    pub backoff: Option<u64>,
}

/// Whether what failed is gone on without: `on fail { ... skip }`.
pub fn skips(acts: &[Action]) -> bool {
    acts.iter().any(|a| matches!(a, Action::Skip))
}

pub fn retries(sect: &[Action]) -> Retries {
    let mut r = Retries {
        count: 0,
        wait: None,
        backoff: None,
    };
    for a in sect {
        match a {
            Action::Retry(n) => r.count += n,
            Action::Wait(d) => {
                r.wait = Some(
                    d.as_deref()
                        .and_then(crate::expr::duration_ms)
                        .map(|m| m as u64),
                )
            }
            Action::Backoff(d) => r.backoff = crate::expr::duration_ms(d).map(|m| m as u64),
            _ => {}
        }
    }
    r
}

/// A failure the tool's declaration takes for an answer (`fails 409 as ok`):
/// what the service said, as the value it spells.
pub fn taken_as_done(msg: &str, rules: &[FailRule]) -> Option<serde_json::Value> {
    let status = status_of(msg);
    rules
        .iter()
        .find(|r| r.class == FailClass::Ok && r.matches(status, msg))?;
    // `HTTP 409 from POST https://host/path: what it said`
    let body = match (msg.starts_with("HTTP "), msg.find(": ")) {
        (true, Some(i)) => &msg[i + 2..],
        _ => msg,
    };
    Some(serde_json::from_str(body).unwrap_or(serde_json::Value::String(body.to_string())))
}

/// Whether any `on fail` of the program has a section for the kind.
pub fn program_handles(file: &crate::ast::File, kind: FailKind) -> bool {
    use crate::ast::{Hook, Step};
    fn steps(list: &[Step], kind: FailKind) -> bool {
        list.iter().any(|s| {
            let own = match s {
                Step::Task(t) => t.on_fail.as_deref().is_some_and(|a| handles(a, kind)),
                Step::Call(c) => c.on_fail.as_deref().is_some_and(|a| handles(a, kind)),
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
