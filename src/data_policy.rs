//! Data in flight (SPEC §8, *Data in flight*): what a model is sent and what
//! a tool is given.
//!
//! ```text
//! policy {
//!   mask emails, phones before model            // the model reads [email#1]; the engine swaps back
//!   deny cards, ssns to model *                 // never sent to a model
//!   deny pii to tool web.*                      // never given to these tools
//!   allow ibans to tool bank.*                  // an exception to a `deny`
//!   allow pii(iban) to model local              // ... or a door that stays on this machine
//! }
//! ```
//!
//! The detectors are the ones `redact emails, cards after 7d` has: this
//! policy is about the same data, *in flight* as that one is *at rest*.
//!
//! - **`mask`** replaces each value a detector finds, in everything a model
//!   is sent (its words, what it reads, what tools answered), by a stable
//!   placeholder: the first email is `[email#1]` wherever it comes, and so is
//!   it for the model on every turn of the attempt. What the model writes
//!   back is restored where the program needs the real value: in a tool's
//!   arguments (held to the contract, the `require`s and the policy on the
//!   restored value, as the tool receives it) and in the result it hands in
//!   (whose `ensure`s read the real value).
//! - **`deny ... to model`** does not send: a turn whose words hold such a
//!   value is not made, and the attempt fails there as a shut gate does.
//! - **`deny ... to tool`** does not call: a call whose arguments hold such
//!   a value is refused (`tool.denied`, reason `data`).
//! - **`allow`** is an exception to a `deny` written in the same place: a
//!   `policy for` block can narrow the program's policy, never widen it.
//!
//! What is journaled: the count of masked values (`data.masked`), what a
//! refusal was for (`data.denied`, `tool.denied`) by kind and never by
//! value, and the masked prompt of each turn (`agent.turn`, `sent`). The raw
//! values live where `keep` and `redact` already govern.

use crate::ast::*;
use crate::host::{EarlierCall, Msg, ToolResult};
use crate::redact::Kind;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// A kind of data a policy names: personal data the detectors find, or a
/// secret (a value that a key of the machine holds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DataKind {
    Pii(Kind),
    Secret,
}

impl DataKind {
    pub fn parse(word: &str) -> Option<DataKind> {
        if word == "secrets" || word == "secret" {
            return Some(DataKind::Secret);
        }
        Kind::named(word).map(DataKind::Pii)
    }
    pub fn word(self) -> &'static str {
        match self {
            DataKind::Pii(k) => k.single(),
            DataKind::Secret => "secret",
        }
    }
}

fn kinds_of(line: &DataLine) -> Vec<DataKind> {
    line.kinds
        .iter()
        .filter_map(|k| DataKind::parse(k))
        .collect()
}

/// Whether the model of an agent is the door a line speaks of.
fn door_matches(f: &File, door: &Door, agent: &AgentDecl) -> bool {
    match door {
        Door::All => true,
        Door::Local => agent.provider == "local",
        Door::Agent(n) => crate::policy_scope::chain(f, &agent.name).contains(n),
    }
}

/// The lines that hold for an agent (or for none: the engine's own calls),
/// in layers: the program's, then those of the agent's own blocks. A layer's
/// `allow` is an exception to its own `deny` only: what an agent's policy
/// says can narrow the program's, never widen it.
fn layers<'f>(f: &'f File, agent: Option<&str>) -> [Vec<&'f DataLine>; 2] {
    let mut program = vec![];
    let mut own = vec![];
    for l in &f.data_lines {
        match (&l.agent, agent) {
            (None, _) => program.push(l),
            (Some(_), Some(by)) if crate::policy_scope::covers(f, &l.agent, by) => own.push(l),
            _ => {}
        }
    }
    [program, own]
}

/// The kinds the policy masks before a model reads, for an agent.
pub fn masked(f: &File, agent: &str) -> Vec<Kind> {
    let mut out = vec![];
    for layer in layers(f, Some(agent)) {
        for l in layer.iter().filter(|l| l.verb == DataVerb::Mask) {
            for k in kinds_of(l) {
                if let DataKind::Pii(k) = k {
                    if !out.contains(&k) {
                        out.push(k);
                    }
                }
            }
        }
    }
    out
}

/// The kinds it masks for any agent, by their words.
pub fn masked_for_any(f: &File) -> Vec<&'static str> {
    if f.data_lines.iter().all(|l| l.verb != DataVerb::Mask) {
        return vec![];
    }
    let mut out = vec![];
    for k in f.agents.iter().flat_map(|a| masked(f, &a.name)) {
        if !out.contains(&k.word()) {
            out.push(k.word());
        }
    }
    out
}

fn net_denied(layer: &[&DataLine], to: impl Fn(&DataTo) -> bool) -> Vec<DataKind> {
    let mut denied: Vec<DataKind> = vec![];
    for l in layer
        .iter()
        .filter(|l| l.verb == DataVerb::Deny && to(&l.to))
    {
        for k in kinds_of(l) {
            if !denied.contains(&k) {
                denied.push(k);
            }
        }
    }
    for l in layer
        .iter()
        .filter(|l| l.verb == DataVerb::Allow && to(&l.to))
    {
        let ks = kinds_of(l);
        denied.retain(|k| !ks.contains(k));
    }
    denied
}

/// The kinds that may not be sent to an agent's model.
pub fn denied_to_model(f: &File, agent: &AgentDecl) -> Vec<DataKind> {
    let mut out = vec![];
    for layer in layers(f, Some(&agent.name)) {
        for k in net_denied(&layer, |to| match to {
            DataTo::Model(d) => door_matches(f, d, agent),
            DataTo::Tool(_) => false,
        }) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

/// The kinds that may not be given to a tool, by an agent or by the engine's
/// own `call` (`None`).
pub fn denied_to_tool(f: &File, agent: Option<&str>, full: &str) -> Vec<DataKind> {
    let mut out = vec![];
    for layer in layers(f, agent) {
        for k in net_denied(&layer, |to| match to {
            DataTo::Tool(p) => tool_matches(p, full),
            DataTo::Model(_) => false,
        }) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

/// Whether the program says anything of data in flight.
pub fn said(f: &File) -> bool {
    !f.data_lines.is_empty()
}

// ---- looking ----

/// The values of the kinds a text holds: for a refusal, by kind and count.
pub fn find(text: &str, kinds: &[DataKind]) -> Vec<(DataKind, String)> {
    let pii: Vec<Kind> = kinds
        .iter()
        .filter_map(|k| match k {
            DataKind::Pii(k) => Some(*k),
            DataKind::Secret => None,
        })
        .collect();
    let mut out: Vec<(DataKind, String)> = crate::redact::found(text, &pii)
        .into_iter()
        .map(|(k, v)| (DataKind::Pii(k), v))
        .collect();
    if kinds.contains(&DataKind::Secret) {
        for (name, value) in crate::redact::keys() {
            if text.contains(value.as_str()) {
                out.push((DataKind::Secret, name));
            }
        }
    }
    out
}

fn strings<'v>(v: &'v Value, out: &mut Vec<&'v str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k);
                strings(x, out);
            }
        }
        _ => {}
    }
}

/// The denied kinds a value holds, with how many of each.
pub fn count_in_value(v: &Value, kinds: &[DataKind]) -> BTreeMap<DataKind, usize> {
    let mut all = vec![];
    strings(v, &mut all);
    let mut out = BTreeMap::new();
    for s in all {
        for (k, _) in find(s, kinds) {
            *out.entry(k).or_insert(0) += 1;
        }
    }
    out
}

pub fn count_in_text(s: &str, kinds: &[DataKind]) -> BTreeMap<DataKind, usize> {
    let mut out = BTreeMap::new();
    for (k, _) in find(s, kinds) {
        *out.entry(k).or_insert(0) += 1;
    }
    out
}

/// A refusal's words: the kinds, never the values.
pub fn said_kinds(counts: &BTreeMap<DataKind, usize>) -> String {
    counts
        .iter()
        .map(|(k, n)| format!("{n} {}", k.word()))
        .collect::<Vec<_>>()
        .join(", ")
}

// ---- masking ----

/// Stable placeholders for the values of the kinds a policy masks: the
/// first email is `[email#1]`, the same wherever it is read again. One
/// belongs to one attempt, and is built from what the attempt reads, in the
/// order it reads it: played again from the journal, it is the same.
#[derive(Debug, Clone, Default)]
pub struct Masker {
    kinds: Vec<Kind>,
    forward: HashMap<(Kind, String), usize>,
    back: HashMap<String, String>,
    next: HashMap<Kind, usize>,
    /// What was masked since `take`: by kind, occurrences.
    seen: BTreeMap<Kind, usize>,
}

impl Masker {
    pub fn new(kinds: Vec<Kind>) -> Masker {
        Masker {
            kinds,
            ..Default::default()
        }
    }

    pub fn active(&self) -> bool {
        !self.kinds.is_empty()
    }

    fn token(&mut self, k: Kind, value: &str) -> String {
        let n = match self.forward.get(&(k, value.to_string())) {
            Some(n) => *n,
            None => {
                let n = self.next.entry(k).or_insert(0);
                *n += 1;
                let n = *n;
                self.forward.insert((k, value.to_string()), n);
                self.back
                    .insert(format!("[{}#{n}]", k.single()), value.to_string());
                n
            }
        };
        *self.seen.entry(k).or_default() += 1;
        format!("[{}#{n}]", k.single())
    }

    /// A text with its values replaced.
    pub fn text(&mut self, s: &str) -> String {
        if self.kinds.is_empty() {
            return s.to_string();
        }
        let kinds = self.kinds.clone();
        crate::redact::replace_each(s, &kinds, &mut |k, v| self.token(k, v))
    }

    pub fn value(&mut self, v: &Value) -> Value {
        let mut out = v.clone();
        if !self.kinds.is_empty() {
            let kinds = self.kinds.clone();
            walk_values(&mut out, &mut |s| {
                crate::redact::replace_each(s, &kinds, &mut |k, val| self.token(k, val))
            });
        }
        out
    }

    /// What was masked since the last call: by kind, occurrences, and how
    /// many different values of the kind there are so far.
    pub fn take(&mut self) -> Vec<(Kind, usize, usize)> {
        let next = self.next.clone();
        std::mem::take(&mut self.seen)
            .into_iter()
            .map(|(k, n)| (k, n, next.get(&k).copied().unwrap_or(0)))
            .collect()
    }

    /// A text with its placeholders swapped for the values they stand for.
    pub fn restore(&self, s: &str) -> String {
        if self.back.is_empty() || !s.contains("[") {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find('[') {
            out.push_str(&rest[..i]);
            let tail = &rest[i..];
            match placeholder_at(tail) {
                Some(len) => {
                    let token = &tail[..len];
                    match self.back.get(token) {
                        Some(real) => out.push_str(real),
                        None => out.push_str(token),
                    }
                    rest = &tail[len..];
                }
                None => {
                    out.push('[');
                    rest = &tail[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    pub fn restore_value(&self, v: &Value) -> Value {
        let mut out = v.clone();
        walk_values(&mut out, &mut |s| self.restore(s));
        out
    }

    /// Placeholders in a text that stand for no value this attempt was
    /// shown: a model that wrote `[email#7]` made it up.
    pub fn unknown_in(&self, s: &str) -> Vec<String> {
        let mut out = vec![];
        let mut rest = s;
        while let Some(i) = rest.find('[') {
            let tail = &rest[i..];
            match placeholder_at(tail) {
                Some(len) => {
                    let token = &tail[..len];
                    if !self.back.contains_key(token) && !out.iter().any(|t| t == token) {
                        out.push(token.to_string());
                    }
                    rest = &tail[len..];
                }
                None => rest = &tail[1..],
            }
        }
        out
    }

    pub fn unknown_in_value(&self, v: &Value) -> Vec<String> {
        let mut all = vec![];
        strings(v, &mut all);
        let mut out = vec![];
        for s in all {
            for t in self.unknown_in(s) {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
        out
    }
}

/// The length of a placeholder (`[email#12]`) that begins a text, when one
/// does.
fn placeholder_at(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let mut i = 1;
    while i < b.len() && b[i].is_ascii_lowercase() {
        i += 1;
    }
    if i == 1 || i > 8 || b.get(i) != Some(&b'#') {
        return None;
    }
    let word = &s[1..i];
    if !crate::redact::KINDS.iter().any(|k| k.single() == word) {
        return None;
    }
    i += 1;
    let digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    (i > digits && b.get(i) == Some(&b']')).then_some(i + 1)
}

/// The placeholders written in a value: what an audit looks for in the
/// arguments of a call, where none may be left.
pub fn placeholders_in(v: &Value) -> Vec<String> {
    let mut all = vec![];
    strings(v, &mut all);
    let mut out = vec![];
    for s in all {
        let mut rest = s;
        while let Some(i) = rest.find('[') {
            let tail = &rest[i..];
            match placeholder_at(tail) {
                Some(len) => {
                    out.push(tail[..len].to_string());
                    rest = &tail[len..];
                }
                None => rest = &tail[1..],
            }
        }
    }
    out
}

fn walk_values(v: &mut Value, f: &mut dyn FnMut(&str) -> String) {
    match v {
        Value::String(s) => {
            let t = f(s);
            if t != *s {
                *s = t;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| walk_values(x, f)),
        Value::Object(m) => m.values_mut().for_each(|x| walk_values(x, f)),
        _ => {}
    }
}

// ---- what a model is sent ----

/// What a turn sends a model, once the policy has been through it.
pub struct Sent {
    pub system: String,
    pub goal: String,
    pub inputs: Value,
    pub given: Value,
    pub messages: Vec<Msg>,
}

/// What a turn was held for.
pub struct Denied {
    pub counts: BTreeMap<DataKind, usize>,
}

/// What the policy does to the words of one attempt before a model reads
/// them: masks them, looks for what may not go, spotlights the text that
/// came from outside. Without a policy that says anything of data, nor a
/// spotlight, it does nothing and costs nothing.
pub struct Sieve {
    pub masker: Masker,
    deny: Vec<DataKind>,
    pub spot: crate::hardening::Spotlight,
}

impl Sieve {
    pub fn new(f: &File, agent: &AgentDecl, spot: crate::hardening::Spotlight) -> Sieve {
        let masker = Masker::new(masked(f, &agent.name));
        let mut deny = denied_to_model(f, agent);
        // What is masked is not what is looked for: nothing of it is left.
        deny.retain(|k| match k {
            DataKind::Pii(p) => !masker.kinds.contains(p),
            DataKind::Secret => true,
        });
        Sieve { masker, deny, spot }
    }

    pub fn active(&self) -> bool {
        self.masker.active() || !self.deny.is_empty() || self.spot.active()
    }

    /// The turn as the model is to read it. Refused (`Err`) when it holds
    /// what may not go to this model.
    pub fn outgoing(
        &mut self,
        system: &str,
        goal: &str,
        inputs: &Value,
        given: &Value,
        messages: &[Msg],
    ) -> Result<Sent, Denied> {
        // The pieces that were held back for spotlighting are put in
        // last: masking reads the words as they are, and a mark between
        // the words of a card number would hide it from the detector.
        let text = |sieve: &mut Sieve, s: &str| -> String {
            let masked = sieve.masker.text(s);
            sieve.spot.finish(&masked, &mut |p| sieve.masker.text(p))
        };
        let system = {
            let s = text(self, system);
            match self.spot.note() {
                Some(n) => format!("{s}\n\n{n}"),
                None => s,
            }
        };
        let goal = text(self, goal);
        let inputs = {
            let mut v = self.masker.value(inputs);
            let spot = &self.spot;
            let masker = &mut self.masker;
            walk_values(&mut v, &mut |s| spot.finish(s, &mut |p| masker.text(p)));
            v
        };
        let given = self.masker.value(given);
        let mut out = Vec::with_capacity(messages.len());
        for m in messages {
            out.push(match m {
                Msg::User(t) => Msg::User(text(self, t)),
                Msg::Earlier {
                    agent,
                    text: t,
                    calls,
                } => Msg::Earlier {
                    agent: *agent,
                    text: text(self, t),
                    calls: calls
                        .iter()
                        .map(|c| EarlierCall {
                            tool: c.tool.clone(),
                            args: self.masker.value(&c.args),
                            answer: text(self, &c.answer),
                            failed: c.failed,
                        })
                        .collect(),
                },
                Msg::Assistant { .. } => m.clone(),
                Msg::ToolResults(rs) => Msg::ToolResults(
                    rs.iter()
                        .map(|r| ToolResult {
                            id: r.id.clone(),
                            name: r.name.clone(),
                            content: text(self, &r.content),
                            is_error: r.is_error,
                            // Only where nothing is masked: a picture
                            // cannot be (`seen::reach`).
                            media: r.media.clone(),
                        })
                        .collect(),
                ),
            });
        }
        let sent = Sent {
            system,
            goal,
            inputs,
            given,
            messages: out,
        };
        if !self.deny.is_empty() {
            let mut counts: BTreeMap<DataKind, usize> = BTreeMap::new();
            let mut add = |c: BTreeMap<DataKind, usize>| {
                for (k, n) in c {
                    *counts.entry(k).or_insert(0) += n;
                }
            };
            add(count_in_text(&sent.system, &self.deny));
            add(count_in_text(&sent.goal, &self.deny));
            add(count_in_value(&sent.inputs, &self.deny));
            add(count_in_value(&sent.given, &self.deny));
            for m in &sent.messages {
                match m {
                    Msg::User(t) => add(count_in_text(t, &self.deny)),
                    Msg::Earlier { text, calls, .. } => {
                        add(count_in_text(text, &self.deny));
                        for c in calls {
                            add(count_in_value(&c.args, &self.deny));
                            add(count_in_text(&c.answer, &self.deny));
                        }
                    }
                    Msg::ToolResults(rs) => {
                        for r in rs {
                            add(count_in_text(&r.content, &self.deny));
                        }
                    }
                    Msg::Assistant { .. } => {}
                }
            }
            if !counts.is_empty() {
                return Err(Denied { counts });
            }
        }
        Ok(sent)
    }
}

impl Sieve {
    /// The texts an embedding model is to be sent, held to the same policy
    /// as a turn of a chat: masked, and refused when one holds what may not
    /// go to this agent's model. A recall by meaning sends every subject and
    /// passage it compares, so a hole here would send a whole memory to a
    /// model the policy keeps it from.
    pub fn embedding(&mut self, texts: &[String]) -> Result<Vec<String>, Denied> {
        let out: Vec<String> = texts.iter().map(|t| self.masker.text(t)).collect();
        if !self.deny.is_empty() {
            let mut counts: BTreeMap<DataKind, usize> = BTreeMap::new();
            for t in &out {
                for (k, n) in count_in_text(t, &self.deny) {
                    *counts.entry(k).or_insert(0) += n;
                }
            }
            if !counts.is_empty() {
                return Err(Denied { counts });
            }
        }
        Ok(out)
    }
}

/// The words of the messages a turn adds to the ones sent before it: what
/// the journal keeps as the prompt of the turn.
pub fn prompt_of(messages: &[Msg], from: usize) -> String {
    let mut out = vec![];
    for m in &messages[from.min(messages.len())..] {
        match m {
            Msg::User(t) => out.push(t.clone()),
            Msg::Earlier { agent, text, calls } => out.push(format!(
                "[{}] {}",
                crate::history::side(*agent),
                crate::history::whole(text, calls)
            )),
            Msg::ToolResults(rs) => {
                for r in rs {
                    out.push(format!("[{}] {}", r.name, r.content));
                }
            }
            Msg::Assistant { .. } => {}
        }
    }
    let all = out.join("\n\n");
    all.chars().take(20_000).collect()
}

// ---- what a tool is given ----

/// What holds for a call to a tool: the egress policy and the data
/// policy, together, as the engine asks it before anything goes out.
#[derive(Clone)]
pub struct Fence {
    egress: crate::egress::Rules,
    /// Whether a lookup of names can be made: a host that reaches the
    /// network (not a test's).
    live: bool,
}

/// Why a call may not be made, and what kind of refusal it is.
#[derive(Debug, Clone)]
pub struct Refusal {
    /// `egress` or `data`.
    pub reason: &'static str,
    pub why: String,
    /// The kinds of data, when it is `data`.
    pub kinds: Vec<&'static str>,
}

impl Refusal {
    /// `egress` or `the data policy`, as a refusal says whose it is.
    pub fn by(&self) -> &'static str {
        if self.reason == "egress" {
            "egress"
        } else {
            "the data policy"
        }
    }
}

impl Fence {
    /// Whether an address may be spoken to: the handler of a hook, the
    /// model of an agent. Its resolved address is pinned for the call.
    pub fn url(&self, what: &str, url: &str) -> Result<Option<crate::egress::Pin>, Refusal> {
        if let Some(why) = self.egress.refuses_below(url) {
            return Err(Refusal {
                reason: "egress",
                why: format!("{what} is at {}: {why}", crate::net::hide(url)),
                kinds: vec![],
            });
        }
        if self.live
            && self.egress.deny_private
            && !crate::net::is_local(url)
            && !crate::net::host_of(url).is_empty()
        {
            return match crate::egress::resolve_public(url) {
                Ok(addrs) => Ok(Some(crate::egress::pin(url, addrs))),
                Err(why) => Err(Refusal {
                    reason: "egress",
                    why: format!("{what}: {why}"),
                    kinds: vec![],
                }),
            };
        }
        Ok(None)
    }

    pub fn new(f: &File, agent: Option<&str>, live: bool) -> Fence {
        Fence {
            egress: crate::egress::rules(f, agent),
            live,
        }
    }

    /// The refusal of a call, as far as names and values go.
    pub fn call(
        &self,
        f: &File,
        agent: Option<&str>,
        full: &str,
        args: &Value,
    ) -> Result<Option<crate::egress::Pin>, Refusal> {
        // Where it goes.
        if let Some(why) = crate::egress::tool_refusal(f, agent, full, args) {
            return Err(Refusal {
                reason: "egress",
                why,
                kinds: vec![],
            });
        }
        // The web (`web.rs`): an address a model gave, held harder, and the
        // rules kept for each redirect it meets.
        crate::web::hold(f, full, &self.egress);
        if let Some(why) = crate::web::first_refusal(f, full, args, &self.egress) {
            return Err(Refusal {
                reason: "egress",
                why,
                kinds: vec![],
            });
        }
        // What it is given.
        let denied = denied_to_tool(f, agent, full);
        if !denied.is_empty() {
            let counts = count_in_value(args, &denied);
            if !counts.is_empty() {
                return Err(Refusal {
                    reason: "data",
                    why: format!(
                        "`{full}` is given {}, which the policy does not let it have",
                        said_kinds(&counts)
                    ),
                    kinds: counts.keys().map(|k| k.word()).collect(),
                });
            }
        }
        // The resolved address, pinned for the call.
        if self.live && self.egress.deny_private {
            let mut urls: Vec<String> = vec![];
            urls.extend(crate::egress::tool_url_for(f, full, args));
            urls.extend(
                crate::egress::side_urls(f, full, args)
                    .into_iter()
                    .map(|(_, u)| u),
            );
            urls.extend(
                crate::egress::url_args(f, full, args)
                    .into_iter()
                    .map(|(_, u)| u),
            );
            let mut pin: Option<crate::egress::Pin> = None;
            for u in urls {
                if crate::net::is_local(&u) || crate::net::host_of(&u).is_empty() {
                    continue;
                }
                match crate::egress::resolve_public(&u) {
                    Ok(addrs) => {
                        let to = crate::egress::pin(&u, addrs);
                        pin = Some(match pin.take() {
                            Some(p) => p.and(to),
                            None => to,
                        });
                    }
                    Err(why) => {
                        return Err(Refusal {
                            reason: "egress",
                            why: format!("`{full}`: {why}"),
                            kinds: vec![],
                        })
                    }
                }
            }
            return Ok(pin);
        }
        Ok(None)
    }
}

// ---- what the compiler refuses ----

/// Lines that name an agent that is not declared, a tool that matches
/// nothing, a kind that cannot be masked; and an `allow` with nothing to be
/// an exception to.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    let known_tool = |pattern: &str| pattern == "leash.calc" || crate::whole::speaks_of(f, pattern);
    // What a program says to others goes by the name of its block.
    let told = |pattern: &str| {
        let all = f.events.iter().flat_map(|d| {
            let sends = d.sends.iter();
            sends.map(move |s| format!("{}.{}", d.name, s.signal))
        });
        all.into_iter()
            .any(|n| crate::ast::tool_matches(pattern, &n))
    };
    for l in &f.data_lines {
        let scope = match &l.agent {
            Some(a) => format!("the policy for {a}"),
            None => "the policy".to_string(),
        };
        let say = |m: String| (l.line, format!("{scope}: {m}"));
        if let Some(a) = &l.agent {
            if f.agent(a).is_none() {
                out.push(say(format!(
                    "agent `{a}` is not declared{}",
                    crate::check::near(a, f.agents.iter().map(|x| x.name.as_str()))
                )));
            }
        }
        match &l.to {
            DataTo::Tool(p) if !known_tool(p) && (l.agent.is_some() || !told(p)) => out.push(say(
                format!("`{p}` matches no declared tool (write `set.tool` or `set.*`)"),
            )),
            DataTo::Model(Door::Agent(n)) => {
                if f.agent(n).is_none() {
                    out.push(say(format!(
                        "agent `{n}` is not declared{}",
                        crate::check::near(n, f.agents.iter().map(|x| x.name.as_str()))
                    )));
                }
                if l.agent.is_some() {
                    out.push(say(
                        "a policy for an agent speaks of its own model: write `to model` or `to model local`".into(),
                    ));
                }
            }
            _ => {}
        }
        if l.verb == DataVerb::Mask && l.kinds.iter().any(|k| k == "secrets") {
            out.push(say(
                "a secret is not given back to a tool: `deny secrets to model *` keeps it from a model, and the engine already keeps it out of every journal".into(),
            ));
        }
        if l.verb == DataVerb::Allow {
            // An exception to something said in the same place.
            let same = |o: &&DataLine| {
                o.verb == DataVerb::Deny && o.agent == l.agent && o.to_overlaps(&l.to)
            };
            let covered = |k: &String| {
                f.data_lines
                    .iter()
                    .filter(same)
                    .any(|o| o.kinds.contains(k))
            };
            if let Some(k) = l.kinds.iter().find(|k| !covered(k)) {
                out.push(say(format!(
                    "`allow {k}` is an exception to a `deny`, and nothing {} is denied here: write the `deny` first",
                    match &l.to {
                        DataTo::Tool(p) => format!("to `{p}`"),
                        DataTo::Model(_) => "to such a model".to_string(),
                    }
                )));
            }
        }
    }
    out
}

impl DataLine {
    /// Whether what this line says is denied or allowed to somewhere that
    /// overlaps where `other` says: the same door, or a pattern that
    /// covers the other.
    fn to_overlaps(&self, other: &DataTo) -> bool {
        match (&self.to, other) {
            (DataTo::Tool(a), DataTo::Tool(b)) => {
                a == b
                    || tool_matches(a, b.trim_end_matches('*'))
                    || tool_matches(b, a.trim_end_matches('*'))
            }
            (DataTo::Model(a), DataTo::Model(b)) => a == b || *a == Door::All,
            _ => false,
        }
    }
}

/// `leash policy show` lines for the data policy.
pub fn show(f: &File) -> Vec<String> {
    let mut out = vec![];
    if f.data_lines.is_empty() && f.egress.is_empty() {
        return out;
    }
    out.push("what a model is sent, what a tool is given, where the engine may go:".to_string());
    for l in &f.data_lines {
        let who = l
            .agent
            .as_deref()
            .map(|a| format!("policy for {a}: "))
            .unwrap_or_default();
        let to = match &l.to {
            DataTo::Model(Door::All) => "model *".to_string(),
            DataTo::Model(Door::Local) => "model local".to_string(),
            DataTo::Model(Door::Agent(a)) => format!("model {a}"),
            DataTo::Tool(p) => format!("tool {p}"),
        };
        out.push(match l.verb {
            DataVerb::Mask => format!("  {who}mask {} before model", l.kinds.join(", ")),
            DataVerb::Deny => format!("  {who}deny {} to {to}", l.kinds.join(", ")),
            DataVerb::Allow => format!("  {who}allow {} to {to}", l.kinds.join(", ")),
        });
    }
    for l in &f.egress {
        let who = l
            .agent
            .as_deref()
            .map(|a| format!("policy for {a}: "))
            .unwrap_or_default();
        out.push(if l.deny_private {
            format!("  {who}egress deny private")
        } else {
            format!("  {who}egress allow [{}]", l.allow.join(", "))
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_value_is_the_same_placeholder_and_is_given_back() {
        let mut m = Masker::new(vec![Kind::Emails, Kind::Cards]);
        let said = m.text("Mail ana@example.com, then bo@example.com, then ana@example.com again. Card 4111 1111 1111 1111.");
        assert_eq!(
            said,
            "Mail [email#1], then [email#2], then [email#1] again. Card [card#1]."
        );
        assert_eq!(
            m.restore("write to [email#2] and [email#1]; [email#9] and [x] stay"),
            "write to bo@example.com and ana@example.com; [email#9] and [x] stay"
        );
        assert_eq!(
            m.unknown_in("a [email#1] b [email#9] c [card#1]"),
            vec!["[email#9]"]
        );
        let counts = m.take();
        assert_eq!(counts, vec![(Kind::Emails, 3, 2), (Kind::Cards, 1, 1)]);
        assert!(m.take().is_empty());
    }

    #[test]
    fn a_value_in_json_is_masked_and_restored_in_place() {
        let mut m = Masker::new(vec![Kind::Emails]);
        let v = serde_json::json!({"to": "ana@example.com", "n": 3, "l": ["x ana@example.com"]});
        let masked = m.value(&v);
        assert_eq!(masked["to"], "[email#1]");
        assert_eq!(masked["l"][0], "x [email#1]");
        assert_eq!(masked["n"], 3);
        assert_eq!(m.restore_value(&masked), v);
    }

    #[test]
    fn placeholders_are_read_by_their_shape() {
        assert_eq!(placeholder_at("[email#12] x"), Some(10));
        assert_eq!(placeholder_at("[email#] x"), None);
        assert_eq!(placeholder_at("[name#1]"), None);
        assert_eq!(placeholder_at("[emailx#1]"), None);
    }

    #[test]
    fn denied_kinds_are_found_without_their_values() {
        let c = count_in_text(
            "card 4111 1111 1111 1111 and ana@example.com",
            &[DataKind::Pii(Kind::Cards)],
        );
        assert_eq!(c.len(), 1);
        assert_eq!(said_kinds(&c), "1 card");
    }
}
