//! What a signal says beside its value: `emit order_placed(order) { id:
//! order.id  subject: order.customer  expires: 30m }`, and `received(order)`,
//! where a run reads it (SPEC §6).
//!
//! A signal has an id, the moment it came and who said it, whoever sends it.
//! The rest is the sender's to say: what it is about, from where it is, when
//! it happened, and until when it is for anybody. A signal of another system
//! (a CloudEvent) has the same.

use crate::ast::{Due, Emit, Expr, File, Type, TypeDecl};
use serde_json::{json, Value};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a signal says of itself, beside its value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct About {
    /// The sender's own id for it, where the one it is kept under says more
    /// (which signal it is, which service sent it).
    pub id: Option<String>,
    /// What its sender calls such an event: the `type` of a CloudEvent,
    /// `issues` of GitHub.
    pub kind: Option<String>,
    pub subject: Option<String>,
    pub source: Option<String>,
    /// When it happened, where the sender says: in ms since 1970.
    pub time: Option<u64>,
    /// From when on it is for nobody.
    pub until: Option<u64>,
    /// Whatever else its sender says of it, each a short text by its name:
    /// the attributes a CloudEvent may have beside those above.
    pub more: BTreeMap<String, String>,
    /// Where it has been: every signal and item that led to it, and itself
    /// last. The engine's own, and nobody's to say (`hops`).
    pub trail: Vec<Value>,
}

/// The longest a subject or a source may be.
const LONGEST: usize = 1_000;

impl About {
    pub fn none(&self) -> bool {
        let own = About {
            trail: self.trail.clone(),
            ..About::default()
        };
        *self == own
    }

    /// Writes it beside the id of a signal.
    pub fn write(&self, v: &mut Value) {
        let own = ("own", &self.id);
        let all = [
            own,
            ("type", &self.kind),
            ("subject", &self.subject),
            ("source", &self.source),
        ];
        for (k, x) in all {
            if let Some(x) = x {
                v[k] = json!(x);
            }
        }
        for (k, x) in [("time", self.time), ("expires", self.until)] {
            if let Some(x) = x {
                v[k] = json!(x);
            }
        }
        if !self.more.is_empty() {
            v["attributes"] = json!(self.more);
        }
        if !self.trail.is_empty() {
            v["trail"] = json!(self.trail);
        }
    }

    pub fn read(v: &Value) -> About {
        let text = |k: &str| v[k].as_str().map(String::from);
        About {
            id: text("own"),
            kind: text("type"),
            subject: text("subject"),
            source: text("source"),
            time: v["time"].as_u64(),
            until: v["expires"].as_u64(),
            more: texts(&v["attributes"]).unwrap_or_default(),
            trail: v["trail"].as_array().cloned().unwrap_or_default(),
        }
    }

    /// What somebody outside says of a signal, as words: `expires` is a time
    /// it has (`30m`) or a moment, `time` a moment.
    pub fn said(v: &Value, now: u64) -> Result<About, String> {
        let text = |k: &str| match &v[k] {
            Value::Null => Ok(None),
            Value::String(s) if s.is_empty() => Ok(None),
            Value::String(s) => Ok(Some(s.clone())),
            _ => Err(format!("`{k}` of a signal is a text")),
        };
        let moment = |k: &str, s: &str| {
            crate::keep::moment(s, None).ok_or_else(|| {
                format!("`{k}` of a signal is a moment (2027-01-04T09:00:00Z), and is {s:?}")
            })
        };
        let until = match text("expires")? {
            None => None,
            Some(s) => Some(match crate::expr::duration_ms(&s) {
                Some(ms) if ms > 0 => now + ms as u64,
                _ => moment("expires", &s)?,
            }),
        };
        let time = text("time")?.map(|s| moment("time", &s)).transpose()?;
        let about = About {
            id: None,
            kind: text("type")?,
            subject: text("subject")?,
            source: text("source")?,
            time,
            until,
            more: match &v["attributes"] {
                Value::Null => Default::default(),
                a => texts(a).ok_or("`attributes` of a signal holds texts, each by its name")?,
            },
            trail: vec![],
        };
        about.check()?;
        Ok(about)
    }

    /// This, and what another says where this says nothing.
    pub fn over(self, other: About) -> About {
        let mut more = other.more;
        more.extend(self.more);
        About {
            id: self.id.or(other.id),
            kind: self.kind.or(other.kind),
            subject: self.subject.or(other.subject),
            source: self.source.or(other.source),
            time: self.time.or(other.time),
            until: self.until.or(other.until),
            more,
            trail: match self.trail.is_empty() {
                true => other.trail,
                false => self.trail,
            },
        }
    }

    /// The same, as an `emit` would say it: each by its name, as text.
    fn words(&self) -> Vec<(&'static str, String)> {
        let at = |t: &Option<u64>| t.map(crate::keep::stamp);
        let all = [
            ("id", self.id.clone()),
            ("type", self.kind.clone()),
            ("subject", self.subject.clone()),
            ("source", self.source.clone()),
            ("time", at(&self.time)),
            ("expires", at(&self.until)),
        ];
        all.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
    }

    /// As it is written after a signal: ` { id: "A-17" }`.
    pub fn shown(&self) -> String {
        let all = self.words().into_iter();
        let all: Vec<String> = all
            .map(|(k, v)| format!("{k}: {}", line(&v)))
            .chain((!self.more.is_empty()).then(|| {
                let of = |(k, v): (&String, &String)| format!("{}: {}", line(k), line(v));
                let all: Vec<String> = self.more.iter().map(of).collect();
                format!("attributes: Map {{ {} }}", all.join(", "))
            }))
            .collect();
        match all.is_empty() {
            true => String::new(),
            false => format!(" {{ {} }}", all.join("  ")),
        }
    }

    /// What it says beside those, as a value of the language.
    fn others(&self) -> Option<Expr> {
        (!self.more.is_empty()).then(|| Expr::Lit(json!(self.more)))
    }

    /// The same, as it is read back.
    pub fn again(&self) -> Option<Box<Said>> {
        let mut said = Said::default();
        for (k, v) in self.words() {
            let e = Some(Expr::Lit(json!(v)));
            match k {
                "id" => said.id = e,
                "type" => said.kind = e,
                "subject" => said.subject = e,
                "source" => said.source = e,
                "time" => said.time = e,
                _ => said.expires = e.map(Due::At),
            }
        }
        said.attributes = self.others();
        (!self.none()).then(|| Box::new(said))
    }

    /// Whether what it says can be kept, and read back in a line.
    pub fn check(&self) -> Result<(), String> {
        for (k, x) in [
            ("type", &self.kind),
            ("subject", &self.subject),
            ("source", &self.source),
        ] {
            let Some(x) = x else { continue };
            if x.len() > LONGEST || x.chars().any(char::is_control) {
                return Err(format!(
                    "the `{k}` of a signal is a line of {LONGEST} characters at most"
                ));
            }
        }
        for (k, x) in &self.more {
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            if k.is_empty() || k.len() > 40 || !k.chars().all(plain) {
                return Err(format!(
                    "`{k}` among the `attributes` of a signal: a name there is of small letters and digits, 40 at most"
                ));
            }
            if NAMES.contains(&k.as_str()) || k == "own" {
                return Err(format!(
                    "`{k}` among the `attributes` of a signal: it has a place of its own beside them"
                ));
            }
            if x.len() > LONGEST || x.chars().any(char::is_control) {
                return Err(format!(
                    "`{k}` among the `attributes` of a signal: a line of {LONGEST} characters at most"
                ));
            }
        }
        Ok(())
    }
}

/// A text as it is written in a program.
fn line(s: &str) -> String {
    crate::recorded::quoted(s)
}

/// An object of texts; none, where it is no such thing.
fn texts(v: &Value) -> Option<BTreeMap<String, String>> {
    let one = |(k, x): (&String, &Value)| Some((k.clone(), x.as_str()?.to_string()));
    v.as_object()?.iter().map(one).collect()
}

/// `{ id: ...  subject: ...  source: ...  time: ...  expires: 30m }` after an
/// `emit`.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub id: Option<Expr>,
    pub kind: Option<Expr>,
    pub subject: Option<Expr>,
    pub source: Option<Expr>,
    pub time: Option<Expr>,
    pub attributes: Option<Expr>,
    pub expires: Option<Due>,
}

/// The names that stand in it.
pub const NAMES: [&str; 7] = [
    "id",
    "type",
    "subject",
    "source",
    "time",
    "attributes",
    "expires",
];

impl Said {
    /// What is worked out as the signal is said, each with its name.
    pub fn exprs(&self) -> impl Iterator<Item = (&'static str, &Expr)> {
        let expires = self.expires.as_ref().and_then(Due::value);
        let six = [
            &self.id,
            &self.kind,
            &self.subject,
            &self.source,
            &self.time,
            &self.attributes,
        ];
        let all = six.into_iter().map(Option::as_ref).chain([expires]);
        NAMES
            .into_iter()
            .zip(all)
            .filter_map(|(n, e)| Some((n, e?)))
    }

    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let expires = self.expires.as_mut().and_then(Due::value_mut);
        let (a, k, b) = (&mut self.id, &mut self.kind, &mut self.subject);
        let (c, d) = (&mut self.source, &mut self.time);
        [a, k, b, c, d, &mut self.attributes]
            .into_iter()
            .filter_map(Option::as_mut)
            .chain(expires)
    }
}

impl Emit {
    /// All that is worked out as it is said: the value, and what is said of it.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let said = self.said.iter().flat_map(|s| s.exprs());
        let long = self.sent.iter().filter_map(|w| w.how.value());
        [&self.value]
            .into_iter()
            .chain(said.map(|(_, e)| e))
            .chain(long)
    }

    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let said = self.said.iter_mut().flat_map(|s| s.exprs_mut());
        let long = self.sent.iter_mut().filter_map(|w| w.how.value_mut());
        [&mut self.value].into_iter().chain(said).chain(long)
    }

    /// What it says of itself, worked out.
    pub(crate) fn about(
        &self,
        now: u64,
        zone: Option<&str>,
        ev: &mut dyn FnMut(&Expr) -> Result<Value, String>,
    ) -> Result<(Option<String>, About), String> {
        match &self.said {
            None => Ok(Default::default()),
            Some(said) => said.about(&self.signal, now, zone, ev),
        }
    }
}

impl Said {
    /// The id the signal is kept under, if the program gives it one, and what
    /// else it says of itself. `now` and `zone` read a time.
    pub(crate) fn about(
        &self,
        signal: &str,
        now: u64,
        zone: Option<&str>,
        ev: &mut dyn FnMut(&Expr) -> Result<Value, String>,
    ) -> Result<(Option<String>, About), String> {
        let (mut id, mut about) = (None, About::default());
        if let Some(Due::In(d)) = &self.expires {
            about.until = Some(now + crate::expr::duration_ms(d).unwrap_or(0).max(0) as u64);
        }
        for (name, e) in self.exprs() {
            let v = ev(e)?;
            if name == "attributes" {
                about.more = texts(&v).ok_or("`attributes` holds texts, each by its name")?;
                continue;
            }
            if let ("expires", Some(Due::Times(_, unit))) = (name, &self.expires) {
                let long =
                    crate::number::times(&v, unit).map_err(|why| format!("`{name}`: {why}"))?;
                about.until = Some(now + long);
                continue;
            }
            let text = crate::expr::text(&v);
            // `none`, and an empty text, say nothing.
            if v.is_null() || text.is_empty() {
                continue;
            }
            let moment = |s: &str| {
                crate::keep::moment(s, zone).ok_or_else(|| {
                    format!("`{name}` wants a date (2027-01-04) or a moment (2027-01-04T09:00:00Z), and got {s:?}")
                })
            };
            match name {
                "id" => {
                    id = Some(format!("{signal}/{text}"));
                    about.id = Some(text);
                }
                "type" => about.kind = Some(text),
                "subject" => about.subject = Some(text),
                "source" => about.source = Some(text),
                "time" => about.time = Some(moment(&text)?),
                _ => {
                    // A duration: so long from now.
                    let long = crate::span::read(&text)
                        .map(|ms| crate::number::times(&ms.into(), "1ms"))
                        .transpose()
                        .map_err(|why| format!("`{name}`: {why}"))?;
                    about.until = Some(match long {
                        Some(ms) => now + ms,
                        None => moment(&text)?,
                    });
                }
            }
        }
        if let Some(i) = &id {
            crate::inbox::id_ok(i)?;
        }
        about.check()?;
        Ok((id, about))
    }
}

/// The function that reads it: `received(order)`.
pub const RECEIVED: &str = "received";

/// Noted where a program reads it.
pub const READS: &str = "received of";

/// Noted where a program reads `received`, of every signal that began its run,
/// and where it reads something that is said of a signal by its name.
pub const READS_ALL: &str = "received of each";
pub const READS_SAID: &str = "said of a signal";

/// Noted where a program reads `.trail`.
pub const READS_TRAIL: &str = "the trail of a signal";

/// The type of one line of a trail.
pub const HOP: &str = "Hop";

/// The attribute of an event that says where it has been.
pub const TRAIL: &str = "trail";

/// The most lines a trail has: of a longer one, the last.
const HOPS: usize = 100;

/// What a workflow played by another reads of the trail around it.
pub const AROUND: &str = "the trail around";

/// Whether runs of this program keep the trail of what they are given, and
/// hand it on: where it is read, and in every member of a workspace that has
/// to do with another, since that one may read it.
pub fn hands_on(file: &File) -> bool {
    file.asked.contains(READS_TRAIL) || of_a_workspace(file) || shares(file)
}

/// Whether other members may hand it signals, or take them.
fn of_a_workspace(file: &File) -> bool {
    !file.uses.is_empty() || !file.public.is_empty()
}

/// Whether its events say where they have been, to others or here.
fn shares(file: &File) -> bool {
    file.events.iter().any(|d| d.trail) || file.webhooks.iter().any(|h| h.trail)
}

/// What the events of this program say they are from: a line of a trail with
/// one of these is the program's own, come back.
pub fn sources(file: &File) -> Vec<&str> {
    let all = file.events.iter().filter(|d| d.trail);
    all.map(|d| d.source.as_str()).collect()
}

/// Whether `received(order)` has a `trail` in this program: not where a type
/// of its own is called `Hop`, and it reads none.
pub fn has_trail(file: &File) -> bool {
    let own = || file.types.iter().any(|t| t.name == HOP && t.line != 0);
    // An `fn` may be given one where nothing reads it yet.
    let named = || file.asked.contains(HOP);
    file.asked.contains(READS_TRAIL) || (hands_on(file) || named()) && !own()
}

/// Whether what came with an item is kept as it is taken.
pub fn comes_with_items(file: &File) -> bool {
    hands_on(file) || reads_one(file)
}

/// Several trails as one, in the order of their moments, each line once, and
/// none before what it came after. `own`: `sources` of the program.
pub fn joined(all: Vec<Value>, own: &[&str]) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    let mut at: HashMap<[String; 3], usize> = HashMap::new();
    for h in all {
        match at.entry(names_it(&h, own)) {
            Entry::Vacant(e) => {
                e.insert(out.len());
                out.push(h);
            }
            // The program knows its own best.
            Entry::Occupied(e) => {
                let there = &mut out[*e.get()];
                if h["source"].is_null() && !there["source"].is_null() {
                    *there = h;
                }
            }
        }
    }
    // (Those of one moment stay as they came.)
    out.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    let mut out = after_all(out);
    let long = out.len().saturating_sub(HOPS);
    out.split_off(long)
}

/// A trail that goes on with this line, which is there once, and last.
pub fn on_to(all: Vec<Value>, last: Value, own: &[&str]) -> Vec<Value> {
    let its = names_it(&last, own);
    let mut out = joined(all, own);
    out.retain(|h| names_it(h, own) != its);
    out.push(last);
    let long = out.len().saturating_sub(HOPS);
    out.split_off(long)
}

/// What tells a line from every other: two programs may give one id.
fn names_it(h: &Value, own: &[&str]) -> [String; 3] {
    let text = |k: &str| h[k].as_str().unwrap_or("").to_string();
    let source = match text("source") {
        s if own.contains(&s.as_str()) => String::new(),
        s => s,
    };
    [text("name"), text("id"), source]
}

/// Lines that stand in the order of their moments, each one after what it came
/// after: the clocks of two machines may say otherwise.
fn after_all(all: Vec<Value>) -> Vec<Value> {
    let mut of: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, h) in all.iter().enumerate() {
        of.entry(h["id"].as_str().unwrap_or(""))
            .or_default()
            .push(i);
    }
    // Those that wait for a line which stands behind them.
    let mut waits = vec![0usize; all.len()];
    let mut then: Vec<Vec<usize>> = vec![vec![]; all.len()];
    for (i, h) in all.iter().enumerate() {
        for a in h["after"].as_array().into_iter().flatten() {
            let its = a.as_str().and_then(|a| of.get(a));
            if let Some(first) = its.and_then(|x| x.first()).filter(|first| **first > i) {
                waits[i] += 1;
                then[*first].push(i);
            }
        }
    }
    if waits.iter().all(|n| *n == 0) {
        return all;
    }
    // (A line waits only for one that stands behind it: none waits in a ring.)
    let mut order = vec![];
    let mut free: BTreeSet<usize> = (0..all.len()).filter(|i| waits[*i] == 0).collect();
    while let Some(i) = free.pop_first() {
        order.push(i);
        for j in &then[i] {
            waits[*j] -= 1;
            if waits[*j] == 0 {
                free.insert(*j);
            }
        }
    }
    let mut all: Vec<Option<Value>> = all.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| all[i].take()).collect()
}

/// A trail as an event says it: JSON in one line, each of its lines with the
/// program it is of. As many of the last ones as there is room for, by `long`.
pub fn written(
    trail: &[Value],
    source: &str,
    most: usize,
    long: impl Fn(&str) -> usize,
) -> Option<String> {
    let line = |h: &Value| {
        let mut out = json!({});
        for (k, v) in h.as_object().into_iter().flatten() {
            let nothing = v.is_null() || v.as_array().is_some_and(Vec::is_empty);
            if !nothing {
                out[k] = v.clone();
            }
        }
        if out["source"].is_null() {
            out["source"] = json!(source);
        }
        out.to_string()
    };
    let mut room = most.saturating_sub(2);
    let mut last = vec![];
    for h in trail.iter().rev() {
        let one = line(h);
        let its = long(&one) + 1;
        if its > room {
            break;
        }
        room -= its;
        last.push(one);
    }
    last.reverse();
    (!last.is_empty()).then(|| format!("[{}]", last.join(",")))
}

/// The trail that an event of this source says it has; none, where what it
/// says is no trail.
pub fn brought(text: &str, source: Option<&str>) -> Option<Vec<Value>> {
    let said: Vec<Value> = serde_json::from_str(text).ok()?;
    let line = |v: &Value| {
        let s = v.as_str()?;
        (s.len() <= LONGEST && !s.chars().any(char::is_control)).then(|| s.to_string())
    };
    let maybe = |v: &Value| match v {
        Value::Null => Some(None),
        v => line(v).map(Some),
    };
    let one = |h: &Value| {
        h.is_object().then_some(())?;
        let at = crate::keep::moment(h["at"].as_str()?, None)?;
        let after = match &h["after"] {
            Value::Null => vec![],
            v => (v.as_array()?.iter().take(HOPS))
                .map(line)
                .collect::<Option<Vec<_>>>()?,
        };
        let from = maybe(&h["source"])?.or(source.map(String::from));
        Some(json!({
            "name": line(&h["name"])?, "id": line(&h["id"])?, "by": line(&h["by"])?,
            "run": maybe(&h["run"])?, "at": crate::keep::stamp(at), "after": after,
            "source": from,
        }))
    };
    let long = said.len().saturating_sub(HOPS);
    let all: Option<Vec<Value>> = said[long..].iter().map(one).collect();
    all.filter(|all| !all.is_empty())
}

/// What an event brought, and that it came here as this signal.
pub fn come(
    file: &File,
    been: Vec<Value>,
    (signal, id): (&str, &str),
    (by, now): (&str, u64),
) -> Vec<Value> {
    let after: Vec<Value> = been.last().map(|h| h["id"].clone()).into_iter().collect();
    let here = hop(signal, id, by, None, now, &after);
    on_to(been, here, &sources(file))
}

/// A line of a trail: a signal, or an item that was put on a queue.
pub fn hop(name: &str, id: &str, by: &str, run: Option<&str>, at: u64, after: &[Value]) -> Value {
    json!({"name": name, "id": id, "by": by, "run": run, "at": crate::keep::stamp(at),
           "after": after, "source": null})
}

/// What of it the sender chose the words of, or whoever wrote to them.
pub const OF_THE_SENDER: [&str; 4] = ["type", "subject", "source", "attributes"];

/// The name the engine keeps it under, beside `order`: what the parser makes
/// of `received(order)`.
pub fn key(name: &str) -> String {
    format!("_{name}_received")
}

/// The name it is of, if this is one of those.
pub fn of_key(key: &str) -> Option<&str> {
    key.strip_prefix('_')?.strip_suffix("_received")
}

/// A message, with each such name written as the program writes it.
pub fn in_words(msg: String) -> String {
    if !msg.contains("_received") {
        return msg;
    }
    let of_name = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = msg.as_str();
    while let Some(at) = rest.find(of_name) {
        let long = rest[at..].find(|c| !of_name(c)).unwrap_or(rest.len() - at);
        let (before, word) = (&rest[..at], &rest[at..at + long]);
        out.push_str(before);
        match of_key(word).filter(|n| !n.is_empty()) {
            Some(n) => out.push_str(&format!("{RECEIVED}({n})")),
            None => out.push_str(word),
        }
        rest = &rest[at + long..];
    }
    out + rest
}

/// What `received(order)` is: none where nothing came, or where what is there
/// came with no signal.
pub fn ty(sure: bool) -> Type {
    let t = Type::Named(crate::ast::RECEIVED.into());
    match sure {
        true => t,
        false => Type::Optional(Box::new(t)),
    }
}

/// Whether the program says `received(order)` anywhere.
pub fn reads_one(file: &File) -> bool {
    file.asked.contains(READS)
}

/// Whether the program reads what comes with a signal.
pub fn is_read(file: &File) -> bool {
    file.asked.contains(READS) || file.workflows.iter().any(|w| !w.body.listens.is_empty())
}

/// Whether the program reads words that a sender chose: such text is held to
/// what holds for all that comes from outside. A run that only listens for
/// signals has read nothing of that.
pub fn from_senders(file: &File) -> bool {
    let has = |k: &str| file.asked.contains(k);
    has(READS)
        || has(READS_TRAIL)
        || has(READS_ALL) && has(READS_SAID)
        || has(crate::ast::RECEIVED) && is_named(file) && has(READS_SAID)
}

/// Whether the type of it is the language's: where it is read, and where a
/// program that has none of that name writes it (`fn who(r: Received)`).
pub fn is_named(file: &File) -> bool {
    is_read(file)
        || file.asked.contains(crate::ast::RECEIVED)
            && file.type_decl(crate::ast::RECEIVED).is_none()
}

/// The type of a line of a trail.
pub fn hop_declared(file: &File) -> TypeDecl {
    let maybe = || Type::Optional(Box::new(Type::Text));
    let fields: Vec<(&str, Type, &str)> = vec![
        ("name", Type::Text, "the signal, or the queue it was put on"),
        ("id", Type::Text, "its id, or what names the item"),
        (
            "by",
            Type::Text,
            "the workflow that said it, or put it there; from outside, the role",
        ),
        ("run", maybe(), "the run of that workflow"),
        ("at", Type::Text, "the moment"),
        (
            "after",
            Type::List(Box::new(Type::Text)),
            "the ids of what that run had been given by then",
        ),
        (
            "source",
            maybe(),
            "the program it is of, as that one's events say it; none for this program's own",
        ),
    ];
    // An id may be words that whoever sent it chose. Of a line that another
    // program wrote, so may the rest.
    let mut strange = vec!["id", "after", "source"];
    if shares(file) || of_a_workspace(file) {
        strange.extend(["name", "by", "run"]);
    }
    let own = |n: &&str| n.to_string();
    TypeDecl {
        held: Default::default(),
        name: HOP.into(),
        docs: fields.iter().map(|(n, _, d)| (own(n), own(d))).collect(),
        fields: fields.into_iter().map(|(n, t, _)| (own(&n), t)).collect(),
        untrusted: strange.iter().map(own).collect(),
        ..declared(false)
    }
}

/// What `received`, and `received(order)`, hold of a signal. `trail`: whether
/// the program reads where it has been.
pub fn declared(trail: bool) -> TypeDecl {
    let text = || Type::Text;
    let maybe = || Type::Optional(Box::new(Type::Text));
    let mut fields: Vec<(&str, Type, &str)> = vec![
        (
            "id",
            text(),
            "the sender's own id, or the one it was given as it came",
        ),
        ("signal", text(), "its name"),
        ("at", text(), "the moment it came"),
        (
            "by",
            text(),
            "who said it: a role, or the run that emitted it",
        ),
        (
            "priority",
            text(),
            "what the signal's declaration says: urgent, high, normal or low",
        ),
        (
            "urgent",
            Type::Bool,
            "whether `urgent` let it begin a run at once",
        ),
        (
            "type",
            maybe(),
            "what its sender calls such an event: the `type` of a CloudEvent, `issues` of GitHub",
        ),
        (
            "subject",
            maybe(),
            "what it is about, in the sender's words",
        ),
        ("source", maybe(), "where it is from, in the sender's words"),
        (
            "time",
            text(),
            "the moment it happened, where the sender says; else when it came",
        ),
        ("expires", maybe(), "the moment from which it is for nobody"),
        (
            "attributes",
            Type::Map(Box::new(Type::Text)),
            "what else its sender says of it, each by its name",
        ),
    ];
    if trail {
        let hops = Type::List(Box::new(Type::Named(HOP.into())));
        let what = "every signal and item that led to it, the first one first, and itself last";
        fields.push(("trail", hops, what));
    }
    let own = |n: &&str| n.to_string();
    TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: crate::ast::RECEIVED.into(),
        params: vec![],
        origin: None,
        docs: fields.iter().map(|(n, _, d)| (own(n), own(d))).collect(),
        fields: fields.into_iter().map(|(n, t, _)| (own(&n), t)).collect(),
        choices: vec![],
        // Whoever wrote to the sender may have written these.
        untrusted: OF_THE_SENDER.iter().map(own).collect(),
        labels: vec![],
        variants: vec![],
        line: 0,
    }
}

/// A signal as a run reads it. `brief`: what the journal has of it beside its
/// value.
pub fn record(file: &File, signal: &str, brief: &Value, urgent: bool) -> Value {
    let priority = file.signal(signal).and_then(|s| s.priority.clone());
    let at = brief["at"].as_u64();
    let about = About::read(brief);
    let id = about.id.as_deref().or(brief["id"].as_str());
    let mut it = json!({
        "id": id.unwrap_or(""), "signal": signal,
        "at": at.map(crate::keep::stamp).unwrap_or_default(),
        "by": brief["by"].as_str().unwrap_or(""),
        "priority": priority.unwrap_or_else(|| "normal".into()), "urgent": urgent,
        "type": about.kind, "subject": about.subject, "source": about.source,
        "time": about.time.or(at).map(crate::keep::stamp).unwrap_or_default(),
        "expires": about.until.map(crate::keep::stamp),
        "attributes": about.more,
    });
    if hands_on(file) {
        // What comes from outside begins a trail.
        let by = brief["by"].as_str().unwrap_or("");
        it["trail"] = match about.trail.is_empty() {
            true => json!([hop(
                signal,
                id.unwrap_or(""),
                by,
                None,
                at.unwrap_or(0),
                &[]
            )]),
            false => json!(about.trail),
        };
    }
    it
}

/// An item of a queue as `received(job)` gives it, in the loop that takes it:
/// as a signal, whose name is the queue's.
pub fn of_item(file: &File, queue: &str, item: &Value) -> Value {
    let at = item["created"].as_u64().unwrap_or(0);
    let by = item["put_by"].as_str().or(item["by"].as_str());
    let (id, by) = (item["id"].as_str().unwrap_or(""), by.unwrap_or(""));
    let mut it = json!({
        "id": id, "signal": queue, "at": crate::keep::stamp(at), "by": by,
        "priority": item["priority"].as_str().unwrap_or("normal"), "urgent": false,
        "type": null, "subject": null, "source": null, "time": crate::keep::stamp(at),
        "expires": item["expires"].as_u64().map(crate::keep::stamp), "attributes": {},
    });
    if hands_on(file) {
        it["trail"] = match item["trail"].as_array() {
            Some(t) if !t.is_empty() => json!(t),
            _ => json!([hop(queue, id, by, None, at, &[])]),
        };
    }
    it
}

/// The queue that a loop takes its items from, if it does: what stands before
/// `·ready` in the name they are taken under.
pub fn queue_over(over: &Expr) -> Option<&str> {
    let Expr::Var(name) = over else { return None };
    name.split_once("\u{b7}ready").map(|(queue, _)| queue)
}

pub fn of_a_queue(over: &Expr) -> bool {
    queue_over(over).is_some()
}

/// The input of a workflow that is a signal, where one begins it: what came
/// with it is `received(order)`. (Of several that were gathered, `received`
/// is the list.)
pub fn given(w: &crate::ast::Workflow) -> Vec<&str> {
    let listens = &w.body.listens;
    if listens.iter().any(|l| l.gather.is_some()) {
        return vec![];
    }
    // Of a listener of several, each is an input.
    let most = listens.iter().map(|l| 1 + l.and.len()).max().unwrap_or(0);
    let all = w.params.iter().take(most);
    all.map(|p| p.name.as_str()).collect()
}

/// Why `received(name)` cannot be read where it stands.
pub fn refused(name: &str) -> String {
    format!("`received({name})` is what came with a signal (its id, who said it, what it is about): `{name}` is no signal here. It is read of the name after `->` in a `wait for signal`, in its `where` and after it; of the name that a `skip` or an `urgent` gives the signal; of the input that is the signal, in a workflow that listens with `on signal`; and of the item of a loop over what is ready in a queue, `for {name} in jobs.ready`")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, id: &str, at: u64, after: &[&str]) -> Value {
        let after: Vec<Value> = after.iter().map(|a| json!(a)).collect();
        hop(name, id, "w", None, at * 1000, &after)
    }

    fn ids(all: &[Value]) -> Vec<&str> {
        all.iter().map(|h| h["id"].as_str().unwrap()).collect()
    }

    /// The clock of one machine is behind: what came after stands after.
    #[test]
    fn a_line_never_stands_before_what_it_came_after() {
        let all = vec![
            line("a", "1", 10, &[]),
            line("b", "2", 5, &["1"]),
            line("c", "3", 4, &["2"]),
            line("d", "4", 7, &[]),
        ];
        assert_eq!(ids(&joined(all, &[])), ["4", "1", "2", "3"]);
        // One id under several names: the order of their moments.
        let all = vec![
            line("placed", "A", 1, &[]),
            line("paid", "A", 2, &["A"]),
            line("sent", "A", 3, &["A"]),
        ];
        assert_eq!(joined(all.clone(), &[]), all);
        // Two that each say the other came first: both are there.
        let ring = vec![line("x", "8", 5, &["9"]), line("y", "9", 6, &["8"])];
        assert_eq!(joined(ring, &[]).len(), 2);
        let last = line("z", "10", 1, &["A"]);
        assert_eq!(ids(&on_to(all, last, &[])).last(), Some(&"10"));
    }

    #[test]
    fn a_line_is_there_once_and_two_programs_may_give_one_id() {
        let of = |source: &str| {
            let mut h = line("a", "1", 1, &[]);
            h["source"] = json!(source);
            h
        };
        let all = vec![of("https://us"), of("https://them"), line("a", "1", 1, &[])];
        let one = joined(all, &["https://us"]);
        assert_eq!(one, [line("a", "1", 1, &[]), of("https://them")]);
    }

    #[test]
    fn many_lines_are_soon_put_in_order() {
        let begun = std::time::Instant::now();
        let all: Vec<Value> = (0..20_000u64)
            .map(|i| {
                let before = (i + 1).to_string();
                line("a", &i.to_string(), 20_000 + i % 7, &[&before])
            })
            .collect();
        assert_eq!(joined(all, &[]).len(), HOPS);
        assert!(begun.elapsed().as_secs() < 20);
    }

    #[test]
    fn as_much_is_written_as_there_is_room_for_and_read_back() {
        let all: Vec<Value> = (0..50u64)
            .map(|i| line("placed", &format!("é{i}"), i, &["x"]))
            .collect();
        let long = |t: &str| t.len();
        let text = written(&all, "https://us", 1_000, long).unwrap();
        assert!(text.len() <= 1_000, "{}", text.len());
        let back = brought(&text, Some("https://no")).unwrap();
        assert!(back.len() > 5 && back.len() < 50, "{}", back.len());
        let mut last = all[49].clone();
        last["source"] = json!("https://us");
        assert_eq!(back.last(), Some(&last));
        assert_eq!(written(&all, "s", 10, long), None);
        assert_eq!(written(&[], "s", 1_000, long), None);
    }
}
