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
use std::collections::BTreeMap;

/// What a signal says of itself, beside its value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct About {
    /// The sender's own id for it, where the one it is kept under says more
    /// (which signal it is, which service sent it).
    pub id: Option<String>,
    pub subject: Option<String>,
    pub source: Option<String>,
    /// When it happened, where the sender says: in ms since 1970.
    pub time: Option<u64>,
    /// From when on it is for nobody.
    pub until: Option<u64>,
    /// Whatever else its sender says of it, each a short text by its name:
    /// the attributes a CloudEvent may have beside those above.
    pub more: BTreeMap<String, String>,
}

/// The longest a subject or a source may be.
const LONGEST: usize = 1_000;

impl About {
    pub fn none(&self) -> bool {
        *self == About::default()
    }

    /// Writes it beside the id of a signal.
    pub fn write(&self, v: &mut Value) {
        let own = ("own", &self.id);
        for (k, x) in [own, ("subject", &self.subject), ("source", &self.source)] {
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
    }

    pub fn read(v: &Value) -> About {
        let text = |k: &str| v[k].as_str().map(String::from);
        About {
            id: text("own"),
            subject: text("subject"),
            source: text("source"),
            time: v["time"].as_u64(),
            until: v["expires"].as_u64(),
            more: texts(&v["attributes"]).unwrap_or_default(),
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
            subject: text("subject")?,
            source: text("source")?,
            time,
            until,
            more: match &v["attributes"] {
                Value::Null => Default::default(),
                a => texts(a).ok_or("`attributes` of a signal holds texts, each by its name")?,
            },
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
            subject: self.subject.or(other.subject),
            source: self.source.or(other.source),
            time: self.time.or(other.time),
            until: self.until.or(other.until),
            more,
        }
    }

    /// The same, as an `emit` would say it: each by its name, as text.
    fn words(&self) -> Vec<(&'static str, String)> {
        let at = |t: &Option<u64>| t.map(crate::keep::stamp);
        let all = [
            ("id", self.id.clone()),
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
        for (k, x) in [("subject", &self.subject), ("source", &self.source)] {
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
    pub subject: Option<Expr>,
    pub source: Option<Expr>,
    pub time: Option<Expr>,
    pub attributes: Option<Expr>,
    pub expires: Option<Due>,
}

/// The names that stand in it.
pub const NAMES: [&str; 6] = ["id", "subject", "source", "time", "attributes", "expires"];

impl Said {
    /// What is worked out as the signal is said, each with its name.
    pub fn exprs(&self) -> impl Iterator<Item = (&'static str, &Expr)> {
        let expires = match &self.expires {
            Some(Due::At(e)) => Some(e),
            _ => None,
        };
        let five = [
            &self.id,
            &self.subject,
            &self.source,
            &self.time,
            &self.attributes,
        ];
        let all = five.into_iter().map(Option::as_ref).chain([expires]);
        NAMES
            .into_iter()
            .zip(all)
            .filter_map(|(n, e)| Some((n, e?)))
    }

    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let expires = match &mut self.expires {
            Some(Due::At(e)) => Some(e),
            _ => None,
        };
        let (a, b) = (&mut self.id, &mut self.subject);
        let (c, d) = (&mut self.source, &mut self.time);
        [a, b, c, d, &mut self.attributes]
            .into_iter()
            .filter_map(Option::as_mut)
            .chain(expires)
    }
}

impl Emit {
    /// All that is worked out as it is said: the value, and what is said of it.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let said = self.said.iter().flat_map(|s| s.exprs());
        [&self.value].into_iter().chain(said.map(|(_, e)| e))
    }

    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let said = self.said.iter_mut().flat_map(|s| s.exprs_mut());
        [&mut self.value].into_iter().chain(said)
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
                "subject" => about.subject = Some(text),
                "source" => about.source = Some(text),
                "time" => about.time = Some(moment(&text)?),
                _ => about.until = Some(moment(&text)?),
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

/// What of it the sender chose the words of, or whoever wrote to them.
pub const OF_THE_SENDER: [&str; 3] = ["subject", "source", "attributes"];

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

/// What `received`, and `received(order)`, hold of a signal.
pub fn declared() -> TypeDecl {
    let text = || Type::Text;
    let maybe = || Type::Optional(Box::new(Type::Text));
    let fields: Vec<(&str, Type, &str)> = vec![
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
    let own = |n: &&str| n.to_string();
    TypeDecl {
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
    json!({
        "id": id.unwrap_or(""), "signal": signal,
        "at": at.map(crate::keep::stamp).unwrap_or_default(),
        "by": brief["by"].as_str().unwrap_or(""),
        "priority": priority.unwrap_or_else(|| "normal".into()), "urgent": urgent,
        "subject": about.subject, "source": about.source,
        "time": about.time.or(at).map(crate::keep::stamp).unwrap_or_default(),
        "expires": about.until.map(crate::keep::stamp),
        "attributes": about.more,
    })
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
    format!("`received({name})` is what came with a signal (its id, who said it, what it is about): `{name}` is no signal here. It is read of the name after `->` in a `wait for signal`, in its `where` and after it; of the name that a `skip` or an `urgent` gives the signal; and of the input that is the signal, in a workflow that listens with `on signal`")
}
