//! What a program tells other programs: an `events` block.
//!
//! ```text
//! events shop {
//!   url: EVENTS_URL
//!   key: EVENTS_KEY
//!   source: "https://shop.example"
//!   send order_placed as "com.example.order.placed"
//! }
//! ```
//!
//! Each signal named, when a run emits it, is posted to the address as a
//! CloudEvent. **The journal is the outbox**, as it is between members
//! (`transport.rs`): the run writes `signal.emitted` and goes on, and what is
//! not sent yet is found there again, after a crash or when the other side
//! was down for a day. What has been sent is written beside the journals
//! (`events/<name>.jsonl`), after the other side said it has it: a crash
//! between the two sends the event again under the same id, by which whoever
//! receives it knows it.
//!
//! An event that the other side cannot read (400, 413, 415, 422) is written
//! down as refused, and the next one goes. Anything else that is not a yes
//! says something of the address or the key, not of the event: it waits, in
//! order, and is sent again.

pub mod hear;
mod registry;

use crate::ast::{Endpoint, EventsDecl, Expr, File, Form, Part, Sends};
use crate::broker::{Address, Kind, Out, Sender, Who};
use crate::cloudevents::Sent;
use crate::transport::{emitted, own_id, said_in, Envelope};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long one event may take to be answered.
const ANSWER: Duration = Duration::from_secs(30);

/// The most that is waited between two tries, unless the other side says.
const LONGEST: Duration = Duration::from_secs(60);

/// How often the journals are looked at when nobody says that there is
/// something new.
const LOOK: Duration = Duration::from_secs(5);

pub fn folder(runs: &Path) -> PathBuf {
    runs.join("events")
}

/// What became of a signal that a step waits to see sent.
pub enum Fate {
    Taken,
    /// The other side does not read it, or it was taken back.
    Refused(String),
    /// It could not be handed over in time, and is not sent any more.
    Late(String),
    /// The same, but that another process is sending it: it may yet go.
    Unsure(String),
}

/// The signal that a step waits for: its own id, and who says it.
#[derive(Clone, Copy)]
pub struct Awaited<'a> {
    pub id: &'a str,
    pub run: &'a str,
    pub step: &'a str,
}

/// An event that was not taken: why, and by whose saying.
struct Unsent {
    fate: fn(String) -> Fate,
    why: String,
    run: String,
    step: String,
    back: bool,
}

impl Unsent {
    /// It is what became of the signal as this step said it. (Said again
    /// under the id it has, by a step that is tried again, it is sent again.)
    fn is_of(&self, a: &Awaited) -> bool {
        self.back || (self.run == a.run && self.step == a.step)
    }
}

/// The steps of a program that wait until a signal has gone out.
pub fn waited_for(file: &File) -> impl Iterator<Item = &crate::ast::Emit> {
    let mut all = vec![];
    let mut open: Vec<&[crate::ast::Step]> =
        file.workflows.iter().map(|w| &w.body.steps[..]).collect();
    while let Some(steps) = open.pop() {
        for s in steps {
            open.extend(s.blocks());
            if let crate::ast::Step::Workflow(w) = s {
                open.push(&w.body.steps);
            }
            if let crate::ast::Step::Emit(e) = s {
                all.extend(e.sent.is_some().then_some(e));
            }
        }
    }
    all.into_iter()
}

/// What has been done with each event of a block, on disk.
#[derive(Default)]
struct Ledger {
    path: PathBuf,
    /// Signals said before the block was there are not sent.
    from: u64,
    done: HashSet<String>,
    /// Those that were not taken.
    not: HashMap<String, Unsent>,
    read: u64,
}

impl Ledger {
    /// The one of this block, begun now if there is none.
    fn open(path: PathBuf) -> Result<Ledger, String> {
        let mut l = Ledger {
            path,
            ..Ledger::default()
        };
        l.look()?;
        if l.from == 0 {
            l.add(json!({ "from": crate::inbox::now_ms() }))?;
            l.look()?;
        }
        Ok(l)
    }

    /// Reads what was added since, by whoever added it. Half a line left by a
    /// crash is no line.
    fn look(&mut self) -> Result<(), String> {
        let at = |e: std::io::Error| format!("{}: {e}", self.path.display());
        let mut f = match std::fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(at(e)),
        };
        f.seek(SeekFrom::Start(self.read)).map_err(at)?;
        let mut bytes = vec![];
        f.read_to_end(&mut bytes).map_err(at)?;
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        for line in bytes[..whole].split(|b| *b == b'\n') {
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if let (0, Some(from)) = (self.from, v["from"].as_u64()) {
                self.from = from;
            }
            if let Some(id) = v["id"].as_str() {
                self.not.remove(id);
                if v["again"] == true {
                    self.done.remove(id);
                    continue;
                }
                self.done.insert(id.to_string());
                let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
                let back = v["back"] == true;
                let (fate, why): (fn(String) -> Fate, _) = match () {
                    _ if back => (Fate::Refused, "it was taken back before it went".into()),
                    _ if v["refused"].is_string() => (Fate::Refused, text("refused")),
                    _ if v["late"].is_string() => (Fate::Late, text("late")),
                    _ => continue,
                };
                let (run, step) = (text("run"), text("step"));
                let not = Unsent {
                    fate,
                    why,
                    run,
                    step,
                    back,
                };
                self.not.insert(id.to_string(), not);
            }
        }
        self.read += whole as u64;
        Ok(())
    }

    fn add(&self, line: Value) -> Result<(), String> {
        let at = |e: std::io::Error| format!("{}: {e}", self.path.display());
        if let Some(dir) = self.path.parent() {
            crate::private::create_dir_all(dir).map_err(at)?;
        }
        let mut f = crate::private::options()
            .read(true)
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(at)?;
        // What a crash cut short is left as a line of its own.
        let mut text = format!("{line}\n");
        if f.seek(SeekFrom::End(-1)).is_ok() {
            let mut last = [0u8; 1];
            if f.read_exact(&mut last).is_ok() && last[0] != b'\n' {
                text.insert(0, '\n');
            }
        }
        f.write_all(text.as_bytes()).map_err(at)?;
        f.sync_data().map_err(at)
    }
}

/// How long a connection to a broker is kept with nothing to send.
const IDLE: Duration = Duration::from_secs(30);

/// Why an event was not taken.
enum Not {
    /// It is not what the other side reads: the next one goes.
    Refused(String),
    /// It is sent again, after this long if the other side said so.
    Yet(String, Option<Duration>),
}

/// An `events` block, with its address and what it has sent.
pub struct Bus {
    file: Arc<File>,
    decl: EventsDecl,
    live: crate::live::LiveHost,
    ledger: Ledger,
    runs: PathBuf,
    member: String,
    tenant: String,
    /// How long each journal was when all it says had been dealt with.
    seen: HashMap<PathBuf, u64>,
    /// The connection to a message broker, by its address and key.
    line: Option<Open>,
    registry: Option<registry::Registry>,
}

struct Open {
    to: (String, Option<String>),
    out: Box<dyn Sender>,
    at: std::time::Instant,
}

/// The blocks of a program, for the runs in this folder. Each begins to count
/// from the first time this is asked: what was said before is not sent. With
/// no folder, for a run that is kept nowhere.
pub fn all(
    file: &Arc<File>,
    runs: Option<&Path>,
    member: &str,
    tenant: &str,
) -> Result<Vec<Bus>, String> {
    let of = |decl: &EventsDecl| {
        let mut live = crate::live::LiveHost::new(file);
        live.of_tenant(tenant, runs);
        Ok(Bus {
            file: file.clone(),
            decl: decl.clone(),
            live,
            ledger: match runs {
                Some(runs) => Ledger::open(folder(runs).join(format!("{}.jsonl", decl.name)))?,
                None => Ledger::default(),
            },
            runs: runs.unwrap_or(Path::new("")).to_path_buf(),
            member: member.to_string(),
            tenant: tenant.to_string(),
            seen: HashMap::new(),
            line: None,
            registry: None,
        })
    };
    file.events.iter().map(of).collect()
}

/// The signals (by their ids) that this block has sent and that were taken.
pub fn sent(runs: &Path, block: &str) -> HashSet<String> {
    let text = std::fs::read_to_string(folder(runs).join(format!("{block}.jsonl")));
    let text = text.unwrap_or_default();
    let lines = (text.lines()).filter_map(|l| serde_json::from_str::<Value>(l).ok());
    lines
        .filter(|l| l["code"].is_u64())
        .filter_map(|l| Some(own_id(l["id"].as_str()?).to_string()))
        .collect()
}

/// The value of a variable, or none where it is empty.
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// The variables a block signs in with, but for those that each tenant has its
/// own of.
pub(crate) fn signs_with(door: &Endpoint) -> Vec<&str> {
    let all = door.signs_in_with();
    let shared = all.filter(|k| !k.per_tenant && !k.var.is_empty() && !door.may_lack(&k.var));
    let at = door.oauth.iter().flat_map(|o| o.shared_vars());
    let at = at.map(String::as_str);
    shared.map(|k| k.var.as_str()).chain(at).collect()
}

/// What a block lacks before it can send or hear: said as a server begins.
pub fn lacks(file: &Arc<File>, d: &EventsDecl) -> Option<String> {
    let names = [&d.url_var, &d.key, &d.registry_var].into_iter().flatten();
    // (A tenant's own is asked for when it is needed.)
    let door = d.door.iter().flat_map(|e| signs_with(e));
    let gone: Vec<String> = names
        .map(String::as_str)
        .chain(door)
        .filter(|n| var(n).is_none())
        .map(|n| format!("`{n}`"))
        .collect();
    let of = |why: String| Some(format!("events {}: {why}", d.name));
    if !gone.is_empty() {
        return of(format!("{} is not set", gone.join(" and ")));
    }
    let url = url(d).ok()?;
    if let Some(why) = misfit(file, d, &url) {
        return of(why);
    }
    crate::broker::kind_of(&url)?;
    let a = address(file, d, &url, None);
    a.and_then(|a| a.fit()).err().and_then(of)
}

/// The address of a block.
fn url(d: &EventsDecl) -> Result<String, String> {
    match (&d.url, &d.url_var) {
        (Some(u), _) => Ok(u.clone()),
        (None, Some(v)) => match var(v) {
            Some(u) => Ok(u.trim().to_string()),
            None => Err(format!("`{v}` is not set")),
        },
        _ => Err("it has no `url`".into()),
    }
}

/// The address of a broker, with the key it is spoken to with and what the
/// program may speak to.
/// `door`: what `Authorization` says, where the block signs in.
fn address(
    file: &Arc<File>,
    d: &EventsDecl,
    url: &str,
    door: Option<String>,
) -> Result<Address, String> {
    let header = match &door {
        Some(_) => Some("Authorization".to_string()),
        None => d.header.clone(),
    };
    let theirs = crate::broker::kind_of(url);
    let mut token = None;
    let key = match door {
        Some(said) => match (theirs, said.split_once(' ')) {
            // (A WebSocket is told it as it stands.)
            (Some(Kind::Ws), _) => Some(said),
            (_, Some(("Bearer", t))) => {
                token = Some(t.to_string());
                None
            }
            (_, Some(("Basic", b))) => Some(told(b)?),
            _ => Some(said),
        },
        None => hear::key(d)?,
    };
    let mut a = Address::read(url, key.as_deref())?;
    if let Some(t) = token {
        a.signs_in(t);
    }
    a.fence = Some(crate::data_policy::Fence::new(file, None, true));
    a.certs = crate::tls::Certs::of(file);
    // The region a program says, for an address that does not.
    let signed = d.door.as_ref().and_then(|e| e.signed.as_ref());
    if let Some(region) = signed.and_then(|s| crate::clouds::said(s, "region")) {
        if !a.query.split('&').any(|p| p.starts_with("region=")) {
            let and = if a.query.is_empty() { "" } else { "&" };
            a.query.push_str(&format!("{and}region={region}"));
        }
    }
    a.ws = crate::broker::Ws {
        header,
        first: d.subscribe.clone(),
        whole: d.form == Form::Whole,
    };
    Ok(a)
}

/// The name and the password that `Authorization: Basic` says.
fn told(b: &str) -> Result<String, String> {
    use base64::Engine as _;
    let b = base64::engine::general_purpose::STANDARD.decode(b);
    let b = b.ok().and_then(|b| String::from_utf8(b).ok());
    b.ok_or_else(|| "the name and the password are no text".into())
}

/// How a block signs in, in the word that says so.
pub(crate) fn word_of(door: &Endpoint) -> &'static str {
    door.way_in().map_or("oauth", |(word, _)| word)
}

/// The place a line names, if it is the same for every value.
pub fn fixed(to: &Expr) -> Option<String> {
    match to {
        Expr::Lit(Value::String(s)) => Some(s.clone()),
        Expr::Str(parts) => (parts.iter())
            .map(|p| match p {
                Part::Lit(s) => Some(s.as_str()),
                Part::Expr(_) => None,
            })
            .collect(),
        _ => None,
    }
}

/// What a block that signs in says of itself, as it opens a connection.
fn door(live: &crate::live::LiveHost, d: &EventsDecl, url: &str) -> Result<Option<String>, String> {
    let Some(door) = &d.door else { return Ok(None) };
    if door.signed.is_some() {
        return live.keys_of(door).map(Some);
    }
    let said = live.enters(door, ("GET", url), &[], &[])?;
    Ok(said.into_iter().next().map(|(_, v)| v))
}

/// A connection did not open: a token that was not let in is not shown again.
fn turned_away(live: &crate::live::LiveHost, d: &EventsDecl, said: Option<&str>, why: &str) {
    if let (Some(door), true) = (&d.door, crate::broker::kept_out(why)) {
        live.asks_again(door, said, &[]);
    }
}

/// What a block says that the address it has cannot do.
pub fn misfit(file: &File, d: &EventsDecl, url: &str) -> Option<String> {
    let Some(kind) = crate::broker::kind_of(url) else {
        let word = match () {
            _ if d.hears > 0 => "hear",
            _ if d.group.is_some() => "group",
            _ if !d.subscribe.is_empty() => "subscribe",
            _ if d.registry.is_some() || d.registry_var.is_some() => "registry",
            _ => {
                // To the web, a place is a path of the address.
                let own = |s: &Sends| s.to.as_ref().map(|to| (s.signal.clone(), begins(to)));
                let odd = |to: &str| !to.starts_with('/') || to.contains(['?', '#']);
                let (signal, to) = d.sends.iter().filter_map(own).find(|(_, to)| odd(to))?;
                return Some(format!(
                    "`send {signal} to \"{to}...\"`: {} is a web address, and a place there is a path of it, `to \"/orders\"`; a broker's address begins with {}",
                    crate::net::hide(url),
                    crate::broker::NAMES
                ));
            }
        };
        return Some(format!(
            "`{word}` is of a message broker, and {} is none: a broker's address begins with {}",
            crate::net::hide(url),
            crate::broker::NAMES
        ));
    };
    if let (Some(_), Kind::RedisChannel) = (&d.group, kind) {
        return Some("`group`: a channel of Redis gives each message to all who listen, and keeps none. Servers share the messages of a stream: `redis://`".into());
    }
    if let (Some(_), Kind::Amqp1) = (&d.group, kind) {
        return Some("`group`: with AMQP 1.0, servers share the messages of a queue as it is: each of them hears the same one".into());
    }
    if let (Some(_), Kind::Ws) = (&d.group, kind) {
        return Some(
            "`group`: a WebSocket gives each message to all who listen, and keeps none".into(),
        );
    }
    if let (Some(_), Kind::Mercure) = (&d.group, kind) {
        return Some("`group`: a Mercure hub gives each message to all who listen: the servers of a group would each take it".into());
    }
    if let (Some(_), Kind::AnypointMq) = (&d.group, kind) {
        return Some("`group`: servers share the messages of an Anypoint MQ queue as it is: each of them hears the same one".into());
    }
    if !d.subscribe.is_empty() && (kind != Kind::Ws || d.hears == 0) {
        return Some(match kind {
            Kind::Ws => "`subscribe` is what is said first where the program listens, and it hears nothing: `hear \"/feed\" as feed { ... }`".into(),
            _ => format!("`subscribe` is of a WebSocket, `wss://`: of {}, `hear` says it all", kind.name()),
        });
    }
    // (Amazon's own queues and topics are signed for as all it has.)
    let theirs = |e: &Endpoint| {
        let aws = e.signed.as_ref().is_some_and(|s| s.word == "aws");
        aws && matches!(kind, Kind::Sqs | Kind::Sns)
    };
    // A token, or a name and a password, a broker of any kind is told; the
    // rest is written beside a web request.
    let said = |e: &Endpoint| {
        let told = e.oauth.is_some() || word_of(e) == "basic";
        kind == Kind::Ws || (told && !matches!(kind, Kind::Sqs | Kind::Sns))
    };
    if let Some(door) = d.door.as_deref().filter(|e| !said(e) && !theirs(e)) {
        let instead = match kind {
            Kind::Sqs | Kind::Sns => "with keys: `aws { ... }`, or `key: EVENTS_KEY`, a variable that holds `id:secret`",
            _ => "with `oauth { ... }`, or with a name and a password as its `key`: `key: EVENTS_KEY`, a variable that holds `name:password`",
        };
        return Some(format!(
            "`{}`: a broker of {} is no web address, and is signed in to {instead}",
            word_of(door),
            kind.name(),
        ));
    }
    if d.header.is_some() && kind != Kind::Ws {
        return Some(format!(
            "`header` says where the key goes in a web request: to a broker of {} it goes as the name and the password (`{}` holds `name:password`)",
            kind.name(),
            d.key.as_deref().unwrap_or("EVENTS_KEY"),
        ));
    }
    let bare = kind.is_bare();
    if let (Form::Headers, Some(of)) = (d.form, bare) {
        return Some(format!(
            "`form: headers`: {of} has none. Leave `form` out: the event is whole in the message"
        ));
    }
    if let (Some(sort), Kind::Sqs | Kind::Sns, true) = (d.data, kind, d.form != Form::Whole) {
        let word = sort.word();
        return Some(format!("`data: {word}`: a message of {} is a text. Leave `form` out: the value then goes in base64, inside the event", kind.name()));
    }
    if let Some(s) = d.sends.iter().find(|s| !s.headers.is_empty()) {
        if let Some(of) = bare {
            return Some(format!("`send {}`: {of} has no headers", s.signal));
        }
    }
    for s in &d.sends {
        let Some(to) = &s.to else {
            return Some(format!(
                "`send {0}` names no {1}: `send {0} to \"...\"`",
                s.signal,
                kind.place()
            ));
        };
        if let Some(why) = fixed(to).and_then(|p| crate::broker::bad_place(kind, &p, false)) {
            return Some(format!("`send {} to`: {why}", s.signal));
        }
    }
    for h in file.webhooks.iter().filter(|h| h.of(&d.name)) {
        for t in h.heard.iter().flat_map(|x| &x.topics) {
            if let Some(why) = crate::broker::bad_place(kind, t, true) {
                return Some(format!("`hear \"{t}\"`: {why}"));
            }
        }
    }
    None
}

/// What a place begins with, before any part of the value.
fn begins(to: &Expr) -> String {
    match to {
        Expr::Str(parts) => match parts.first() {
            Some(Part::Lit(s)) => s.clone(),
            _ => String::new(),
        },
        to => fixed(to).unwrap_or_default(),
    }
}

/// The address of a path under a web address.
fn beneath(url: &str, path: &str) -> String {
    let (at, query) = match url.split_once('?') {
        Some((at, q)) => (at, format!("?{q}")),
        None => (url, String::new()),
    };
    format!("{}{path}{query}", at.trim_end_matches('/'))
}

/// Where a signal goes on this broker, or under this web address. What the value fills in is one word
/// of it: who writes the value does not say to which other topic it goes.
fn place(file: &File, kind: Option<Kind>, s: &Sends, value: &Value) -> Result<String, String> {
    let to = s.to.as_ref().ok_or("it names no place on the broker")?;
    // A path is written as one, of the web and of a WebSocket.
    let path = matches!(kind, None | Some(Kind::Ws));
    let whole = match (fixed(to), to) {
        (Some(p), _) => p,
        (None, Expr::Str(parts)) => {
            let vars = match &s.bind {
                Some(b) => json!({ b.as_str(): value }),
                None => json!({}),
            };
            let mut out = String::new();
            for p in parts {
                match p {
                    Part::Lit(t) => out.push_str(t),
                    Part::Expr(e) => {
                        let v = crate::testing::eval_in(file, e, &vars)?;
                        let text = crate::expr::text(&v);
                        let why = match kind {
                            Some(kind) if !path => crate::broker::bad_part(kind, &text),
                            _ if matches!(text.as_str(), "" | "." | "..") => {
                                Some("is no part of a path".into())
                            }
                            _ => None,
                        };
                        if let Some(why) = why {
                            return Err(format!("{text:?}, which is to stand in it, {why}"));
                        }
                        match path {
                            false => out.push_str(&text),
                            true => out.push_str(&crate::live::encoded(&text)),
                        }
                    }
                }
            }
            out
        }
        _ => return Err("where it goes is one text between quotes".into()),
    };
    match kind.and_then(|k| crate::broker::bad_place(k, &whole, false)) {
        None => Ok(whole),
        Some(why) => Err(format!("{whole:?}: {why}")),
    }
}

/// The headers a line says, worked out from the value.
fn own_headers(file: &File, s: &Sends, value: &Value) -> Result<Vec<(String, String)>, String> {
    let vars = match &s.bind {
        Some(b) => json!({ b.as_str(): value }),
        None => json!({}),
    };
    let one = |(n, e): &(String, Expr)| {
        let v = crate::testing::eval_in(file, e, &vars)?;
        // One that is none is left out.
        if v.is_null() {
            return Ok(None);
        }
        let text = crate::expr::text(&v);
        match text.chars().any(char::is_control) {
            true => Err(format!("its header \"{n}\": {text:?} is not one line")),
            false => Ok(Some((n.clone(), text))),
        }
    };
    let all = s.headers.iter().map(one);
    Ok((all.collect::<Result<Vec<_>, String>>()?.into_iter())
        .flatten()
        .collect())
}

impl Bus {
    pub fn name(&self) -> &str {
        &self.decl.name
    }

    /// Sends what the journals of the folder say that was not sent yet, or
    /// what one of them says; stops at the first that is not taken yet, so
    /// that they arrive in the order they were said. Answers how many went.
    pub fn send(
        &mut self,
        only: Option<&Path>,
    ) -> Result<usize, (usize, String, Option<Duration>)> {
        let mut n = 0;
        let paths = match only {
            Some(p) => vec![p.to_path_buf()],
            None => self.journals(),
        };
        if paths.is_empty() {
            return Ok(0);
        }
        // One sender at a time: another process may serve the same folder.
        let lock = self.ledger.path.with_extension("lock");
        let wait = Duration::from_secs(if only.is_some() { 10 } else { 0 });
        let held = match crate::durable::hold(&lock, wait, "the sending of events") {
            Ok(held) => held,
            Err(m) if crate::durable::busy(&m) && only.is_none() => return Ok(0),
            Err(m) => return Err((0, m, None)),
        };
        let said = self.send_held(&paths, None, &mut n);
        let _ = held.unlock();
        match said {
            Ok(()) => Ok(n),
            Err((m, wait)) => Err((n, m, wait)),
        }
    }

    /// The journals that may say something new, those written to longest ago
    /// first.
    fn journals(&self) -> Vec<PathBuf> {
        let Ok(dir) = std::fs::read_dir(&self.runs) else {
            return vec![];
        };
        let mut all: Vec<(u64, PathBuf)> = vec![];
        for e in dir.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            // Of the file, not of the list: Windows says there how long a file
            // was when it was last closed, and a run keeps its own open.
            let Ok(meta) = path.metadata() else { continue };
            if self.seen.get(&path) == Some(&meta.len()) {
                continue;
            }
            let at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(u64::MAX, |d| d.as_millis() as u64);
            // (A file system may keep whole seconds only.)
            if at.saturating_add(2000) >= self.ledger.from {
                all.push((at, path));
            }
        }
        all.sort();
        all.into_iter().map(|(_, p)| p).collect()
    }

    fn send_held(
        &mut self,
        paths: &[PathBuf],
        by: Option<&Awaited>,
        n: &mut usize,
    ) -> Result<(), (String, Option<Duration>)> {
        self.ledger.look().map_err(|m| (m, None))?;
        // What several journals say goes in the order it was said.
        let mut out: Vec<Envelope> = vec![];
        let mut read = vec![];
        for path in paths {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            let text = String::from_utf8_lossy(&bytes[..whole]);
            let mut all = said_in(&self.member, &text, by.map(|a| a.step));
            if let Some(a) = by {
                all.retain(|e| e.own_id() != a.id || e.step == a.step);
            }
            out.extend(self.wanted(all));
            if whole == bytes.len() {
                read.push((path.clone(), bytes.len() as u64));
            }
        }
        out.sort_by_key(|e| e.at);
        let kept = crate::inbox::FileInbox(self.runs.join("signals"));
        for env in out {
            // Said twice under one id, it is one event.
            if self.ledger.done.contains(&env.id) {
                continue;
            }
            let mut line = json!({"id": env.id, "signal": env.signal, "run": env.run,
                                  "step": env.step, "at": crate::inbox::now_ms()});
            // Taken back while it waited: it does not go. That is written
            // down, for it is not remembered for ever that it was.
            if kept.is_back(env.own_id()) {
                line["back"] = json!(true);
                self.ledger.add(line).map_err(|m| (m, None))?;
                self.ledger.done.insert(env.id);
                continue;
            }
            match self.one(&env) {
                Ok((code, to)) => {
                    line["code"] = json!(code);
                    if let Some(to) = to {
                        line["to"] = json!(to);
                    }
                    *n += 1;
                }
                Err(Not::Refused(why)) => {
                    eprintln!(
                        "leash: events {}: `{}` of run {} is not taken: {why}",
                        self.decl.name, env.signal, env.run
                    );
                    line["refused"] = json!(why);
                }
                Err(Not::Yet(why, wait)) => return Err((why, wait)),
            }
            self.ledger.add(line).map_err(|m| (m, None))?;
            self.ledger.done.insert(env.id);
        }
        self.seen.extend(read);
        Ok(())
    }

    /// Sends what this journal says, and answers once the signal of this id
    /// is among what was taken, or cannot be. None if it is not to be waited
    /// for any more.
    pub fn see_off(
        &mut self,
        journal: &Path,
        a: Awaited,
        until: std::time::Instant,
        goes_on: &mut dyn FnMut() -> bool,
    ) -> Option<Fate> {
        let lock = self.ledger.path.with_extension("lock");
        let mut pause = SHORTEST;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            // (Whoever else sends what the folder says may be about to send
            // this one.)
            let wait = left.clamp(SHORTEST, Duration::from_secs(1));
            let held = crate::durable::hold(&lock, wait, "the sending of events");
            let why = match held {
                Err(m) => m,
                Ok(held) => {
                    let from = [journal.to_path_buf()];
                    let said = (self.anew(&a).map_err(|m| (m, None)))
                        .and_then(|()| self.send_held(&from, Some(&a), &mut 0));
                    let _ = held.unlock();
                    match said {
                        Err((m, _)) => m,
                        Ok(()) => GONE_BY.into(),
                    }
                }
            };
            if let Some(fate) = self.became(&a) {
                return Some(fate);
            }
            if !goes_on() {
                return None;
            }
            if std::time::Instant::now() >= until {
                return Some(self.let_go(a, why));
            }
            if !rested(&mut pause, until, goes_on) {
                return None;
            }
        }
    }

    /// Nobody sends it from here on. Who sends it at this moment is waited
    /// for: it may have gone.
    pub fn let_go(&mut self, a: Awaited, why: String) -> Fate {
        let lock = self.ledger.path.with_extension("lock");
        let Ok(held) = crate::durable::hold(&lock, ANSWER * 2, "the sending of events") else {
            return Fate::Unsure(why);
        };
        let gone = self.became(&a);
        let kept = match gone {
            None => {
                let line = json!({"id": format!("{}:{}", self.member, a.id), "run": a.run,
                    "step": a.step, "late": why, "at": crate::inbox::now_ms()});
                self.ledger.add(line)
            }
            Some(_) => Ok(()),
        };
        let _ = held.unlock();
        match (gone, kept) {
            (Some(gone), _) => gone,
            (None, Ok(())) => Fate::Late(why),
            (None, Err(m)) => Fate::Unsure(format!("{why} ({m})")),
        }
    }

    /// The same for a run that is kept nowhere: `lines` are the first of what
    /// it says and the one that says the signal.
    pub fn see_said(
        &mut self,
        lines: &[Value],
        a: Awaited,
        until: std::time::Instant,
        goes_on: &mut dyn FnMut() -> bool,
    ) -> Option<Fate> {
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        let all = said_in(&self.member, &text.join("\n"), Some(a.step));
        if all.iter().any(|e| self.ledger.done.contains(&e.id)) {
            return Some(Fate::Taken);
        }
        let Some(env) = self.wanted(all).pop() else {
            return Some(Fate::Late(GONE_BY.into()));
        };
        let mut pause = SHORTEST;
        loop {
            let why = match self.one(&env) {
                Ok(_) => {
                    self.ledger.done.insert(env.id);
                    return Some(Fate::Taken);
                }
                Err(Not::Refused(why)) => return Some(Fate::Refused(why)),
                Err(Not::Yet(why, _)) => why,
            };
            if !goes_on() {
                return None;
            }
            if std::time::Instant::now() >= until {
                return Some(Fate::Late(why));
            }
            if !rested(&mut pause, until, goes_on) {
                return None;
            }
        }
    }

    /// What the record says of one, if anything yet.
    fn became(&mut self, a: &Awaited) -> Option<Fate> {
        let _ = self.ledger.look();
        let id = format!("{}:{}", self.member, a.id);
        if !self.ledger.done.contains(&id) {
            return None;
        }
        match self.ledger.not.get(&id) {
            None => Some(Fate::Taken),
            Some(not) if not.is_of(a) => Some((not.fate)(not.why.clone())),
            Some(_) => None,
        }
    }

    /// One that an earlier saying gave up is sent again.
    fn anew(&mut self, a: &Awaited) -> Result<(), String> {
        self.ledger.look()?;
        let id = format!("{}:{}", self.member, a.id);
        if self.ledger.not.get(&id).is_none_or(|not| not.is_of(a)) {
            return Ok(());
        }
        (self.ledger).add(json!({"id": id, "again": true, "at": crate::inbox::now_ms()}))?;
        self.ledger.look()
    }

    /// Those this block sends and has not sent.
    fn wanted(&self, all: Vec<Envelope>) -> Vec<Envelope> {
        let now = crate::inbox::now_ms();
        let ours = |e: &Envelope| {
            e.at >= self.ledger.from
                && self.decl.kind_of(&e.signal).is_some()
                && !self.ledger.done.contains(&e.id)
                // It is for nobody any more.
                && e.about.until.is_none_or(|t| t > now)
        };
        all.into_iter().filter(ours).collect()
    }

    /// Sends what a run with no journal said, once: nothing holds it for
    /// another time.
    pub fn send_said(&mut self, events: &[Value]) -> Result<usize, String> {
        let text: Vec<String> = events.iter().map(Value::to_string).collect();
        let mut all = self.wanted(emitted(&self.member, &text.join("\n")));
        // (Those that a step waited for have gone, or are not to go.)
        let seen = |e: &&Value| e["kind"] == "signal.sent" || e["kind"] == "signal.unsent";
        let seen: HashSet<&str> = (events.iter().filter(seen))
            .filter_map(|e| e["addr"].as_str())
            .collect();
        let mut ids = HashSet::new();
        all.retain(|env| !seen.contains(env.step.as_str()) && ids.insert(env.id.clone()));
        let n = all.len();
        for env in all {
            self.one(&env).map_err(|not| match not {
                Not::Refused(m) | Not::Yet(m, _) => format!("`{}`: {m}", env.signal),
            })?;
        }
        Ok(n)
    }

    /// Sends one event, and answers with the status it was taken under, and
    /// where on a broker it went.
    fn one(&mut self, env: &Envelope) -> Result<(u16, Option<String>), Not> {
        let yet = |m: String| Not::Yet(crate::redact::text(&m), None);
        let url = url(&self.decl).map_err(yet)?;
        let what = format!("events {}", self.decl.name);
        let denied = crate::data_policy::denied_to_tool(
            &self.file,
            None,
            &format!("{}.{}", self.decl.name, env.signal),
        );
        // What it says of itself is sent too, and where it has been, where
        // that is said to go with it.
        let mut about = env.about.clone();
        if !self.decl.trail {
            about.trail.clear();
        }
        let mut all = json!({"data": env.value});
        about.write(&mut all);
        let held = crate::data_policy::count_in_value(&all, &denied);
        if !held.is_empty() {
            return Err(Not::Refused(format!(
                "it holds {}, which the policy does not let it have",
                crate::data_policy::said_kinds(&held)
            )));
        }
        let broker = crate::broker::kind_of(&url);
        // (To a broker, each connection is held to it.)
        let fence = crate::data_policy::Fence::new(&self.file, None, true);
        let _pin = match broker {
            Some(_) => None,
            None => fence.url(&what, &url).map_err(|r| yet(r.why))?,
        };
        if self.tenant != crate::tenant::DEFAULT {
            about
                .more
                .entry("tenant".into())
                .or_insert_with(|| self.tenant.clone());
        }
        // The member and the tenant are in it: two of them may give one id.
        let id = match (&env.about.id, self.tenant.as_str()) {
            // `ids: own`: as the program says it, whose matter it then is.
            (Some(own), _) if self.decl.own_ids => own.clone(),
            (_, crate::tenant::DEFAULT) => env.id.trim_start_matches(':').to_string(),
            (_, t) => format!("{t}~{}", env.id.trim_start_matches(':')),
        };
        let bytes = match self.decl.data {
            None => None,
            Some(sort) => Some((sort.content(), self.in_bytes(env, sort)?)),
        };
        let trail = Some(&about.trail).filter(|t| !t.is_empty()).and_then(|t| {
            let most = match (self.decl.form, broker) {
                (Form::Headers, Some(Kind::PubSub)) => 1_000,
                (Form::Headers, _) => 4_000,
                _ => 32_000,
            };
            crate::attributes::written(t, &self.decl.source, most, |t| match self.decl.form {
                Form::Headers => crate::cloudevents::in_header(t).len(),
                _ => t.len(),
            })
        });
        let sent = Sent {
            trail,
            bytes,
            id: &id,
            source: &self.decl.source,
            // (The signal says which, where one line sends several sorts.)
            kind: (env.about.kind.as_deref())
                .or(self.decl.kind_of(&env.signal))
                .unwrap_or(&env.signal),
            at: env.at,
            about: &about,
            data: &env.value,
        };
        let (mut headers, body) = match self.decl.form {
            Form::Headers => sent.by_headers().map_err(Not::Refused)?,
            Form::Plain => sent.plain().map_err(Not::Refused)?,
            Form::Whole => {
                let (kind, body) = sent.whole().map_err(Not::Refused)?;
                (vec![("content-type".into(), kind.to_string())], body)
            }
        };
        if let Some(line) = self.decl.sends(&env.signal) {
            headers.extend(own_headers(&self.file, line, &env.value).map_err(Not::Refused)?);
        }
        if let Some(kind) = broker {
            let line =
                (self.decl.sends(&env.signal)).ok_or_else(|| yet("it is not sent".into()))?;
            let to = place(&self.file, Some(kind), line, &env.value)
                .map_err(|m| Not::Refused(format!("where it goes: {m}")))?;
            // A broker that takes an id once is told whose it is.
            let id = match kind {
                Kind::Nats => format!("{} {} {id}", sent.kind, sent.source),
                _ => id.clone(),
            };
            let key = about.more.get("partitionkey").cloned();
            let m = Out {
                to: &to,
                key: key.as_deref(),
                id: &id,
                headers: &headers,
                body: &body,
            };
            self.give(&url, &m)?;
            return Ok((200, Some(to)));
        }
        let under = self.decl.sends(&env.signal).filter(|s| s.to.is_some());
        let url = match under {
            Some(line) => {
                let path = place(&self.file, None, line, &env.value)
                    .map_err(|m| Not::Refused(format!("where it goes: {m}")))?;
                beneath(&url, &path)
            }
            None => url,
        };
        if let Some(name) = &self.decl.key {
            let key = var(name).ok_or_else(|| yet(format!("`{name}` is not set")))?;
            let key = key.trim();
            headers.push(match &self.decl.header {
                Some(h) => (h.clone(), key.to_string()),
                None => ("authorization".into(), format!("Bearer {key}")),
            });
        }
        let said = match &self.decl.door {
            None => {
                let keyed = self.decl.key.is_some();
                let said = self.live.post_bytes(&url, &headers, keyed, &body, ANSWER);
                said.map_err(yet)?
            }
            Some(door) => {
                let mut again = true;
                loop {
                    let mut heads = headers.clone();
                    let more = (self.live)
                        .enters(door, ("POST", &url), &heads, &body)
                        .map_err(yet)?;
                    let who = more.iter().find(|(k, _)| k == "authorization");
                    let who = who.map(|(_, v)| v.clone());
                    heads.extend(more);
                    let said = self.live.post_bytes(&url, &heads, true, &body, ANSWER);
                    let said = said.map_err(yet)?;
                    // Not let in, so nothing was taken: once more, with
                    // another token or with what `digest` was asked.
                    let out = said.code == 401 && std::mem::take(&mut again);
                    if !out || !self.live.asks_again(door, who.as_deref(), &said.asks) {
                        break said;
                    }
                }
            }
        };
        let (code, words, wait) = (said.code, said.words, said.wait);
        let why = || {
            let words: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
            let words: String = words.chars().take(300).collect();
            let at = crate::net::hide(&url);
            crate::redact::text(
                match words.is_empty() {
                    true => format!("{at} answered {code}"),
                    false => format!("{at} answered {code}: {words}"),
                }
                .as_str(),
            )
        };
        match code {
            200..=299 => Ok((code, None)),
            400 | 413 | 415 | 422 => Err(Not::Refused(why())),
            _ => Err(Not::Yet(why(), wait)),
        }
    }

    /// The value of an event in the bytes the block sends, with the number of
    /// its schema where there is a registry.
    fn in_bytes(&mut self, env: &Envelope, sort: crate::coded::Sort) -> Result<Vec<u8>, Not> {
        let file = self.file.clone();
        let ty = file.signal(&env.signal).map(|s| &s.ty);
        let wire = ty.and_then(|t| crate::coded::of(&file, t));
        let wire = wire.filter(|w| w.sort() == sort).ok_or_else(|| {
            Not::Refused(format!(
                "its type is not read from a schema of {}",
                sort.name()
            ))
        })?;
        let bytes = (wire.encoded(&env.value))
            .map_err(|m| Not::Refused(format!("it does not go in {}: {m}", sort.name())))?;
        if self.decl.registry.is_none() && self.decl.registry_var.is_none() {
            return Ok(bytes);
        }
        let yet = |m: String| Not::Yet(crate::redact::text(&m), None);
        if self.registry.is_none() {
            self.registry = registry::Registry::of(&file, &self.decl).map_err(yet)?;
        }
        let kind = url(&self.decl)
            .ok()
            .and_then(|u| crate::broker::kind_of(&u));
        let line = (self.decl.sends(&env.signal)).ok_or_else(|| yet("it is not sent".into()))?;
        let to = place(&file, kind, line, &env.value)
            .map_err(|m| Not::Refused(format!("where it goes: {m}")))?;
        let name = ty.map(crate::expr::type_name).unwrap_or_default();
        let registry = self.registry.as_mut();
        let registry = registry.ok_or_else(|| yet("it has no registry".into()))?;
        let id = registry.id(&to, &name, wire).map_err(yet)?;
        Ok(wire.numbered(id, bytes))
    }

    /// Gives a message to the broker, over the connection there is, or a new
    /// one where that has ended meanwhile.
    fn give(&mut self, url: &str, m: &Out) -> Result<(), Not> {
        let of = |not: crate::broker::Not| match not {
            crate::broker::Not::Refused(m) => Not::Refused(crate::redact::text(&m)),
            crate::broker::Not::Yet(m) => Not::Yet(crate::redact::text(&m), None),
        };
        let yet = |m: String| Not::Yet(crate::redact::text(&m), None);
        let door = door(&self.live, &self.decl, url).map_err(yet)?;
        let key = match &door {
            Some(_) => door.clone(),
            None => hear::key(&self.decl).map_err(yet)?,
        };
        let to = (url.to_string(), key);
        if let Some(mut open) = self.line.take().filter(|o| o.to == to) {
            match open.out.send(m) {
                Err(crate::broker::Not::Yet(_)) => {}
                said => {
                    open.at = std::time::Instant::now();
                    self.line = Some(open);
                    return said.map_err(of);
                }
            }
        }
        let a = address(&self.file, &self.decl, url, door.clone()).map_err(yet)?;
        let who = Who {
            own: match self.runs.as_os_str().is_empty() {
                true => crate::inbox::fresh_id("leash").replace('/', "-"),
                false => hear::own(&self.runs, &self.decl.name, "out").map_err(yet)?,
            },
            group: None,
            keeps: None,
        };
        let mut out = crate::broker::sender(&a, &who).map_err(|why| {
            turned_away(&self.live, &self.decl, door.as_deref(), &why);
            yet(why)
        })?;
        let said = out.send(m);
        if let Err(crate::broker::Not::Yet(why)) = &said {
            turned_away(&self.live, &self.decl, door.as_deref(), why);
        }
        if !matches!(said, Err(crate::broker::Not::Yet(_))) {
            let at = std::time::Instant::now();
            self.line = Some(Open { to, out, at });
        }
        said.map_err(of)
    }

    /// Lets go of a connection that nothing was sent over for a while.
    fn rest(&mut self) {
        if self.line.as_ref().is_some_and(|o| o.at.elapsed() > IDLE) {
            self.line = None;
        }
    }
}

/// Why a signal is not there to be sent.
const GONE_BY: &str = "it is out of date (`expires`), or was said before this block was there";

/// The first pause between two tries of a step that waits.
const SHORTEST: Duration = Duration::from_millis(250);

/// Waits a while, and the next time longer; whether it was let.
fn rested(
    pause: &mut Duration,
    until: std::time::Instant,
    goes_on: &mut dyn FnMut() -> bool,
) -> bool {
    let next = (std::time::Instant::now() + *pause).min(until);
    loop {
        let left = next.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
        if !goes_on() {
            return false;
        }
    }
    *pause = (*pause * 2).min(LOOK);
    true
}

/// Sends, for as long as the server runs: at once when `wake` says that a run
/// said something, and now and then by itself, which finds what a process of
/// another kind (`leash run`) wrote and could not send.
pub fn keep_sending(mut bus: Bus, wake: std::sync::mpsc::Receiver<()>, who: &str) {
    let (mut told, mut tries) = (String::new(), 0u32);
    loop {
        match bus.send(None) {
            Ok(_) => {
                if !told.is_empty() {
                    eprintln!("leash: {who}events {}: sent again", bus.name());
                    told.clear();
                }
                tries = 0;
            }
            Err((n, m, wait)) => {
                if m != told {
                    let name = bus.name();
                    eprintln!("leash: {who}events {name}: {m}; it waits, and is sent again");
                    told = m;
                }
                tries = if n > 0 { 1 } else { tries + 1 };
                let own = Duration::from_secs(1u64 << (tries - 1).min(6)).min(LONGEST);
                std::thread::sleep(wait.map_or(own, |w| w.clamp(own, LONGEST * 10)));
                continue;
            }
        }
        bus.rest();
        // (Nobody left to wake it: the look now and then stays.)
        if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) = wake.recv_timeout(LOOK) {
            std::thread::sleep(LOOK);
        }
    }
}
