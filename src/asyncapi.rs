//! A document that an `events` block is held to: `asyncapi: "shop.yaml"`.
//!
//! An AsyncAPI document (2.x or 3.x) says of a message broker where it is,
//! which places there are on it, and what a message at each of them holds. A
//! program says where its signals go and what it hears, in its own types. The
//! two are put together when the program is read, and `leash check` holds
//! what the program says to what the document does.
//!
//! A document says which way each message goes, as its service sees it: what
//! the service sends, whoever uses it hears. A program may be the one or the
//! other. It does not say which, and an `events` block cannot be both: once a
//! line of it speaks as the service, each of them does.

use crate::ast::{EventsDecl, Expr, File, Form, Part, Type, Webhook};
use crate::broker::Kind;
use crate::coded::Sort;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a program names of a document, and what was read of it.
#[derive(Debug, Clone, Default)]
pub struct Document {
    /// As the program writes it: from the folder of the file it stands in, or
    /// an address.
    pub path: String,
    /// `server: "production" { region: "eu" }`: which of its servers.
    pub server: Option<(String, Vec<(String, String)>)>,
    /// The lines of the block that name one of its operations, and no place.
    pub operations: Vec<Named>,
    pub read: Option<Arc<Read>>,
    pub line: usize,
}

/// `send order_placed o to operation "placeOrder" { city: o.city }`, or `hear
/// operation "onParcel" as carrier { ... }`.
#[derive(Debug, Clone)]
pub struct Named {
    pub name: String,
    pub of: Line,
    /// The parts of the address that it fills in.
    pub given: Vec<(String, Expr)>,
    pub line: usize,
}

/// Which line of a block: its `send`s and its `hear`s are counted apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Send(usize),
    Hear(usize),
}

impl Named {
    /// As the program writes it.
    fn what(&self, d: &EventsDecl) -> String {
        match self.of {
            Line::Send(i) => format!(
                "`send {} to operation \"{}\"`",
                d.sends[i].signal, self.name
            ),
            Line::Hear(_) => format!("`hear operation \"{}\"`", self.name),
        }
    }
}

/// What the program needs of it.
#[derive(Debug, Default)]
pub struct Read {
    /// The files and their text, which are part of the program.
    pub files: Vec<(PathBuf, String)>,
    servers: Vec<Server>,
    channels: Vec<Channel>,
    operations: Vec<Operation>,
    /// Where the lines that name an operation go.
    pub places: Vec<(Line, Expr)>,
}

/// What the service does at a channel.
#[derive(Debug)]
struct Operation {
    name: Option<String>,
    /// The service sends there; else it receives.
    sends: bool,
    /// The place of its channel among them, and of its messages among those of
    /// the channel; none where it says no more than the channel.
    channel: usize,
    messages: Option<Vec<usize>>,
}

#[derive(Debug)]
struct Server {
    name: String,
    protocol: String,
    /// `mqtts://broker.example:8883`, with its variables as they stand.
    url: Result<String, String>,
    /// Each variable: what it usually is, and what it may be.
    vars: Vec<(String, Option<String>, Vec<String>)>,
    signs_in: bool,
}

#[derive(Debug)]
struct Channel {
    /// How the document calls it, for who reads a message.
    name: String,
    /// `None`: it is known only while the service runs.
    address: Option<String>,
    /// What a parameter of the address may be, where it says.
    params: Vec<(String, Vec<String>)>,
    /// And what one is where nobody says it.
    usual: Vec<(String, String)>,
    exchange: Option<String>,
    /// The queue, or the topic of Kafka or Pulsar, where that is not the
    /// address.
    other: Option<String>,
    messages: Vec<Message>,
}

#[derive(Debug)]
struct Message {
    name: String,
    /// It is a CloudEvent, whole: of these types, where it says which.
    event: Option<Vec<String>>,
    /// The headers it must have.
    headers: Vec<String>,
    /// What it holds, as a type of a file of its own; none, where the document
    /// does not say.
    holds: Result<Option<Arc<File>>, String>,
    /// It is no JSON: in what, and by which schema.
    coded: Option<(Sort, Value)>,
}

const VERSIONS: &str =
    "it says no `asyncapi: 2.x` or `3.x` at its top, which is how an AsyncAPI document begins";

/// Reads the document a program names. `dir` is the folder of the file that
/// names it, and nothing outside `root` is read but what was fetched.
///
/// An error has its line, where that is not the line of the document.
pub fn read(
    d: &EventsDecl,
    ears: &[&Webhook],
    dir: &Path,
    root: &Path,
) -> Result<Read, (Option<usize>, String)> {
    let Some(of) = &d.document else {
        return Ok(Read::default());
    };
    let whole = crate::openapi::held::joined(&of.path, dir, root);
    let (whole, key, files) = whole.map_err(|why| (None, why))?;
    let doc = &whole["files"][&key];
    let version = match &doc["asyncapi"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err((None, VERSIONS.into())),
    };
    let new = match version.split('.').next() {
        Some("2") => false,
        Some("3") => true,
        _ => {
            return Err((
                None,
                format!("it is of AsyncAPI {version}, and 2.x and 3.x are read"),
            ))
        }
    };
    let on = On { whole: &whole };
    let all = |v: &Value| -> Vec<(String, Value)> {
        let each = v.as_object().into_iter().flatten();
        each.map(|(k, v)| (k.clone(), on.at(v).clone())).collect()
    };
    let servers = all(&doc["servers"]);
    // Whose topics they are, on a Pulsar.
    let tenant = (servers.iter())
        .find_map(|(_, s)| on.at(&s["bindings"]["pulsar"])["tenant"].as_str())
        .unwrap_or("public");
    let channels = all(&doc["channels"]);
    let mut out = Read {
        files,
        servers: servers.iter().map(|(k, s)| on.server(k, s)).collect(),
        channels: (channels.iter())
            .map(|(k, c)| on.channel(k, c, new, tenant))
            .collect(),
        ..Read::default()
    };
    let kind = out.kind(d);
    out.operations = match new {
        true => on.operations(doc, &channels),
        false => on.ways(&channels),
    };
    let mut asked = vec![];
    for (i, (_, c)) in channels.iter().enumerate() {
        let channel = &out.channels[i];
        // Of one that the program does not name, nothing more is needed.
        let sent = d.sends.iter().any(|s| {
            (s.to.as_ref().and_then(held_place)).is_some_and(|p| channel.is_at(kind, &p, false))
        });
        let heard = (ears.iter().flat_map(|h| &h.heard).flat_map(|h| &h.topics))
            .any(|t| channel.is_at(kind, t, true));
        let named = (of.operations.iter())
            .filter_map(|n| out.operation(&n.name))
            .any(|o| o.channel == i);
        if sent || heard || named {
            let all = on.messages(c, new).into_iter();
            let all = all.map(|(name, m)| on.message(name, &m, &mut asked));
            out.channels[i].messages = all.collect();
        }
    }
    for n in &of.operations {
        let place = out.place(d, n, kind);
        let place = place.map_err(|why| (Some(n.line), format!("{}: {why}", n.what(d))))?;
        out.places.push((n.of, place));
    }
    // Each kind of message, as the answer of a request of a document that has
    // them all.
    let paths = asked.iter().enumerate().map(|(i, schema)| {
        let answer = json!({"200": {"description": "", "content": {"application/json": {"schema": schema}}}});
        (format!("/m{i}"), json!({"get": {"operationId": format!("m{i}"), "responses": answer}}))
    });
    let paths: serde_json::Map<String, Value> = paths.collect();
    let mut as_api = json!({"openapi": "3.1.0", "info": {}, "paths": paths});
    as_api["files"] = whole["files"].clone();
    for m in out.channels.iter_mut().flat_map(|c| &mut c.messages) {
        // (Until here it is the place among those that were asked for.)
        let Err(i) = &m.holds else { continue };
        if let Ok(i) = i.parse::<usize>() {
            m.holds = crate::openapi::answer_of(&as_api, &format!("GET /m{i}")).map(Some);
        }
    }
    Ok(out)
}

/// The files it is made of, for a copy of the program.
pub fn files(path: &str, dir: &Path, root: &Path) -> Vec<PathBuf> {
    let read = crate::openapi::held::joined(path, dir, root);
    let files = read.map(|(_, _, files)| files).unwrap_or_default();
    files.into_iter().map(|(f, _)| f).collect()
}

/// What stands in a place where the program puts a part of the value.
const HOLE: char = '\u{1}';

/// `"orders/{o.city}"`, with a sign where a part of the value goes.
fn held_place(to: &Expr) -> Option<String> {
    match to {
        Expr::Lit(Value::String(s)) => Some(s.clone()),
        Expr::Str(parts) => Some(
            (parts.iter())
                .map(|p| match p {
                    Part::Lit(s) => s.clone(),
                    Part::Expr(_) => HOLE.to_string(),
                })
                .collect(),
        ),
        _ => None,
    }
}

/// The document and what it names in turn.
struct On<'d> {
    whole: &'d Value,
}

impl<'d> On<'d> {
    /// What a `$ref` stands for.
    fn at(&self, v: &'d Value) -> &'d Value {
        let mut v = v;
        for _ in 0..50 {
            if !v["$ref"].is_string() {
                return v;
            }
            match crate::openapi::held::meant(self.whole, v) {
                Some(to) => v = to,
                None => return v,
            }
        }
        v
    }

    fn server(&self, name: &str, s: &Value) -> Server {
        let protocol = s["protocol"].as_str().unwrap_or("").to_ascii_lowercase();
        // 2.x has it whole, with or without a scheme; 3.x in two parts.
        let at = match s["url"].as_str() {
            Some(url) => url.to_string(),
            None => format!(
                "{}{}",
                s["host"].as_str().unwrap_or(""),
                s["pathname"].as_str().unwrap_or("")
            ),
        };
        let (given, rest) = match at.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest.to_string()),
            None => (None, at),
        };
        let version = &s["protocolVersion"];
        let version = version
            .as_str()
            .map_or_else(|| version.to_string(), String::from);
        let five = protocol.contains("mqtt") && version.starts_with('5');
        let scheme = match protocol.as_str() {
            "mqtt" if five => Some("mqtt5"),
            "mqtts" | "secure-mqtt" if five => Some("mqtt5s"),
            "mqtt" => Some("mqtt"),
            "mqtts" | "secure-mqtt" => Some("mqtts"),
            "mqtt5" => Some("mqtt5"),
            "mqtt5s" | "secure-mqtt5" => Some("mqtt5s"),
            "amqp" => Some("amqp"),
            "amqps" => Some("amqps"),
            "amqp1" => Some("amqp1"),
            "nats" => Some("nats"),
            "kafka" => Some("kafka"),
            "kafka-secure" => Some("kafkas"),
            // (`redis+pubsub` is the address's own to say.)
            "redis" => Some("redis"),
            "rediss" | "redis-secure" => Some("rediss"),
            "sqs" => Some("sqs"),
            "sns" => Some("sns"),
            "googlepubsub" => Some("pubsub"),
            "ws" => Some("ws"),
            "wss" => Some("wss"),
            "stomp" => Some("stomp"),
            "stomps" => Some("stomps"),
            "pulsar" => Some("pulsar"),
            "pulsar+ssl" => Some("pulsar+ssl"),
            // (Two web services, which a document may say with `https://`.)
            "mercure" if given.as_deref() == Some("http") => Some("mercure+http"),
            "mercure" => Some("mercure"),
            "anypointmq" => Some("anypointmq"),
            "http" => Some("http"),
            "https" => Some("https"),
            _ => None,
        };
        // `mqtts://` of a server that says `protocol: mqtt`.
        let of = |s: &str| crate::broker::kind_of(&format!("{s}://x"));
        let scheme = match (scheme, given.as_deref()) {
            (Some("mqtt5"), Some(g)) if g.ends_with('s') => Some("mqtt5s".into()),
            (Some("amqp1"), Some(g)) if g.ends_with('s') => Some("amqp1s".into()),
            (Some(p), Some(g))
                if of(p) == of(g)
                    && (g.ends_with('s') || g.contains("+http") || g.contains("+ssl")) =>
            {
                Some(g.to_string())
            }
            (Some("nats"), Some("tls")) => Some("tls".into()),
            (Some("redis" | "rediss"), Some(g)) if g.starts_with("redis") && of(g).is_some() => {
                Some(g.to_string())
            }
            (p, _) => p.map(String::from),
        };
        let url = match scheme {
            _ if rest.is_empty() => Err("the document does not say where it is".to_string()),
            Some(s) => Ok(format!("{s}://{rest}")),
            None if ["jms", "ibmmq", "ibmmq-secure", "solace"].contains(&protocol.as_str()) => Err(format!(
                "`{protocol}` does not say how it is spoken to: `url:` of the block does, with a protocol that the broker takes, as `\"amqp1s://{rest}\"`"
            )),
            None => Err(format!(
                "it speaks `{protocol}`, which an `events` block does not: {} and `https`",
                crate::broker::NAMES,
            )),
        };
        let vars = s["variables"].as_object().into_iter().flatten();
        let vars = vars.map(|(k, v)| {
            let v = self.at(v);
            let may = texts(&v["enum"]);
            (k.clone(), v["default"].as_str().map(String::from), may)
        });
        Server {
            name: name.to_string(),
            protocol,
            url,
            vars: vars.collect(),
            signs_in: s["security"].as_array().is_some_and(|a| !a.is_empty()),
        }
    }

    fn channel(&self, name: &str, c: &Value, new: bool, tenant: &str) -> Channel {
        let bind = |of: &str| self.at(&c["bindings"][of]).clone();
        let (amqp, kafka, pulsar) = (bind("amqp"), bind("kafka"), bind("pulsar"));
        let word = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
        let address = match new {
            true => word(&c["address"]),
            false => Some(name.to_string()),
        };
        // `persistent://shop/desk/orders`, of which it says the last word.
        let whole = |at: &String| {
            let space = pulsar["namespace"].as_str()?;
            let kept = pulsar["persistence"].as_str().unwrap_or("persistent");
            (!at.contains("://")).then(|| format!("{kept}://{tenant}/{space}/{at}"))
        };
        let topic = address.as_ref().and_then(whole);
        let params = c["parameters"].as_object().into_iter().flatten();
        let params = params.map(|(k, p)| {
            let p = self.at(p);
            let of = match new {
                true => p,
                false => self.at(&p["schema"]),
            };
            (k.clone(), texts(&of["enum"]), word(&of["default"]))
        });
        let params: Vec<_> = params.collect();
        Channel {
            name: name.to_string(),
            address,
            usual: (params.iter())
                .filter_map(|(k, _, d)| Some((k.clone(), d.clone()?)))
                .collect(),
            params: params.into_iter().map(|(k, may, _)| (k, may)).collect(),
            exchange: word(&amqp["exchange"]["name"]),
            other: word(&amqp["queue"]["name"])
                .or(word(&kafka["topic"]))
                .or(topic),
            messages: vec![],
        }
    }

    /// The operations of 3.x, which stand by themselves.
    fn operations(&self, doc: &'d Value, channels: &[(String, Value)]) -> Vec<Operation> {
        let all = doc["operations"].as_object().into_iter().flatten();
        let all = all.filter_map(|(k, o)| {
            let o = self.at(o);
            // (By what it is: a channel may be named by way of another file.)
            let its = self.at(&o["channel"]);
            let last = o["channel"]["$ref"].as_str()?.rsplit('/').next()?;
            let last = last.replace("~1", "/").replace("~0", "~");
            let same = |c: &(String, Value)| c.1 == *its;
            let named = channels.iter().position(|c| c.0 == last && same(c));
            let channel = named.or_else(|| channels.iter().position(same))?;
            let held = self.messages(&channels[channel].1, true);
            let own = o["messages"].as_array().map(|all| {
                let all = all.iter().map(|m| self.at(m));
                all.filter_map(|m| held.iter().position(|(_, h)| h == m))
                    .collect()
            });
            Some(Operation {
                name: Some(k.clone()),
                sends: o["action"] == "send",
                channel,
                messages: own,
            })
        });
        all.collect()
    }

    /// Those of 2.x, each under its channel. `publish` is what others may do
    /// there, and so what the service receives.
    fn ways(&self, channels: &'d [(String, Value)]) -> Vec<Operation> {
        let mut all = vec![];
        for (i, (_, c)) in channels.iter().enumerate() {
            let held = self.messages(c, false);
            for way in ["publish", "subscribe"] {
                let o = self.at(&c[way]);
                if o.is_null() {
                    continue;
                }
                let own = self.of_way(o).map(|m| self.at(m));
                let own = own.filter_map(|m| held.iter().position(|(_, h)| h == m));
                let own: Vec<usize> = own.collect();
                all.push(Operation {
                    name: o["operationId"].as_str().map(String::from),
                    sends: way == "subscribe",
                    channel: i,
                    messages: (!own.is_empty()).then_some(own),
                });
            }
        }
        all
    }

    /// The messages of one way of a channel of 2.x: one, or several.
    fn of_way(&self, o: &'d Value) -> impl Iterator<Item = &'d Value> {
        let m = &o["message"];
        let several = self.at(m)["oneOf"].as_array();
        let one = (several.is_none() && !m.is_null()).then_some(m);
        several.into_iter().flatten().chain(one)
    }

    /// The messages of a channel, each with its name.
    fn messages(&self, c: &Value, new: bool) -> Vec<(String, Value)> {
        // What it is called where it is not said: the last word of its `$ref`.
        let called = |k: &str, v: &Value| {
            let m = self.at(v);
            let own = ["name", "messageId", "title"].iter();
            let own = own.filter_map(|w| m[w].as_str()).next();
            let of = v["$ref"].as_str().and_then(|r| r.rsplit('/').next());
            own.or(of).unwrap_or(k).to_string()
        };
        let mut all: Vec<(String, Value)> = vec![];
        let mut put = |k: &str, v: &Value| {
            let one = (called(k, v), self.at(v).clone());
            if !all.contains(&one) {
                all.push(one);
            }
        };
        if new {
            for (k, v) in c["messages"].as_object().into_iter().flatten() {
                put(k, v);
            }
            return all;
        }
        for way in ["publish", "subscribe"] {
            self.of_way(self.at(&c[way]))
                .for_each(|m| put("message", m));
        }
        all
    }

    /// `asked`: what is held to later, all at once; `holds` is then its place.
    fn message(&self, name: String, m: &Value, asked: &mut Vec<Value>) -> Message {
        // What a trait says, the message says too, unless itself otherwise.
        let of = |k: &str| {
            let own = std::iter::once(m).chain(m["traits"].as_array().into_iter().flatten());
            let mut own = own.map(|t| self.at(t)[k].clone());
            own.find(|v| !v.is_null()).unwrap_or_default()
        };
        // 3.x may say of which sort a schema is around it.
        let several = |v: Value| match v["schema"].is_object() && v["schemaFormat"].is_string() {
            true => (v["schema"].clone(), v["schemaFormat"].clone()),
            false => (v, Value::Null),
        };
        let given = m["payload"].clone();
        let (payload, format) = several(self.at(&given).clone());
        let payload = match (format.is_null(), given["$ref"].is_string()) {
            (true, true) => given,
            _ => payload,
        };
        let format = [&format, &m["schemaFormat"]]
            .iter()
            .find_map(|f| f.as_str());
        let format = format.unwrap_or("").to_ascii_lowercase();
        let odd = ["avro", "protobuf", "raml", "xsd", "xml"];
        let odd = odd.iter().find(|w| format.contains(*w));
        let content = of("contentType");
        let content = content.as_str().unwrap_or("").to_ascii_lowercase();
        let shape = self.at(&payload);
        let part = |k: &str| -> Option<&Value> {
            let of = |v: &'_ Value| v["properties"].get(k).is_some();
            let parts = shape["allOf"].as_array().into_iter().flatten();
            let its = std::iter::once(shape).chain(parts.map(|p| self.at(p)));
            its.into_iter().find(|v| of(v)).map(|v| &v["properties"][k])
        };
        let event = part("specversion").is_some() || content.contains("cloudevents");
        let types = part("type")
            .map(|t| self.at(t))
            .map(|t| match t["const"].as_str() {
                Some(one) => vec![one.to_string()],
                None => texts(&t["enum"]),
            });
        let held = match event {
            true => part("data").cloned().unwrap_or_default(),
            false => payload,
        };
        let sort = Sort::of_content(&format).or(Sort::of_content(&content));
        // (Avro's own types may be said with no other word than theirs.)
        let coded = sort.map(|s| (s, held.clone()));
        let holds = match () {
            _ if coded.is_some() => Ok(None),
            _ if odd.is_some() && !held.is_null() => {
                Err("is kept in another form, and the program speaks JSON and text".into())
            }
            _ if held.is_null() || held == json!({}) || held == json!(true) => Ok(None),
            _ => {
                asked.push(held);
                Err((asked.len() - 1).to_string())
            }
        };
        let (headers, _) = several(self.at(&of("headers")).clone());
        Message {
            name,
            event: event.then(|| types.unwrap_or_default()),
            headers: texts(&self.at(&headers)["required"]),
            holds,
            coded,
        }
    }
}

fn texts(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.filter_map(|v| v.as_str().map(String::from)).collect()
}

/// The signs between the words of a place.
fn words(kind: Option<Kind>, place: &str) -> Vec<String> {
    let of = match kind {
        Some(Kind::Mqtt | Kind::Mqtt5 | Kind::Ws | Kind::Sqs | Kind::Sns | Kind::PubSub) => '/',
        Some(Kind::Redis | Kind::RedisChannel) => ':',
        Some(Kind::Amqp1) if place.contains('/') => '/',
        Some(_) => '.',
        None if place.contains('/') => '/',
        None => '.',
    };
    let place = match kind {
        None => place.trim_start_matches('/'),
        _ => place,
    };
    place.split(of).map(String::from).collect()
}

/// Whether a word of a place may be a word of an address, `{city}` or
/// `eu-{n}`, and each part that the document says the values of.
fn is_word(word: &str, of: &str, params: &[(String, Vec<String>)]) -> bool {
    let Some((before, rest)) = of.split_once('{') else {
        return word == of;
    };
    let Some((name, after)) = rest.split_once('}') else {
        return word == of;
    };
    let Some(word) = word.strip_prefix(before) else {
        return false;
    };
    let may = params.iter().find(|(n, _)| n == name).map(|(_, m)| m);
    let ends = (1..=word.len()).filter(|i| word.is_char_boundary(*i));
    ends.into_iter().any(|i| {
        let own = &word[..i];
        let fits = match may {
            Some(m) if !m.is_empty() && !own.contains(HOLE) => m.iter().any(|m| m == own),
            _ => true,
        };
        fits && is_word(&word[i..], after, params)
    })
}

fn is_place(
    kind: Option<Kind>,
    place: &[String],
    at: &[String],
    hears: bool,
    params: &[(String, Vec<String>)],
) -> bool {
    let next = |p: &[String], a: &[String]| is_place(kind, p, a, hears, params);
    let Some(first) = place.first() else {
        return at.is_empty();
    };
    let one = match kind {
        Some(Kind::Mqtt | Kind::Mqtt5) => first == "+",
        Some(k) if !k.has_filters() => false,
        Some(_) => first == "*",
        None => first == "+" || first == "*",
    };
    let rest = match kind {
        Some(Kind::Nats) => first == ">",
        // (RabbitMQ's sign, and ActiveMQ's.)
        Some(Kind::Stomp) => first == "#" || first == ">",
        Some(k) if !k.has_filters() => false,
        Some(_) => first == "#",
        None => first == "#" || first == ">",
    };
    if hears && rest {
        // (RabbitMQ has it in the middle too, and it may be no word.)
        return (0..=at.len()).any(|i| next(&place[1..], &at[i..]));
    }
    let Some(word) = at.first() else {
        return false;
    };
    ((hears && one) || is_word(first, word, params)) && next(&place[1..], &at[1..])
}

impl Channel {
    /// Whether what the program names is this one.
    fn is_at(&self, kind: Option<Kind>, place: &str, hears: bool) -> bool {
        let is = |place: &str, at: &str| {
            // (Its `*` is any text, over several words too.)
            if hears && kind == Some(Kind::RedisChannel) {
                let one = at.replace(['{', '}'], "");
                return crate::broker::fits(Kind::RedisChannel, place, &one);
            }
            // A topic of Google's by its whole name; it is heard from a
            // subscription of it, too.
            let (place, at) = match kind {
                Some(Kind::PubSub) => (
                    place.split('/').next().unwrap_or(place),
                    at.split_once("/topics/").map_or(at, |(_, t)| t),
                ),
                _ => (place, at),
            };
            let (p, a) = (words(kind, place), words(kind, at));
            is_place(kind, &p, &a, hears, &self.params)
        };
        let names = [&self.address, &self.other].into_iter().flatten();
        let names: Vec<&String> = names.collect();
        if names.iter().any(|n| is(place, n)) {
            return true;
        }
        // `shop/orders.eu`: an exchange, and a routing key.
        if !matches!(kind, None | Some(Kind::Amqp)) {
            return false;
        }
        let Some((exchange, key)) = place.split_once('/') else {
            return false;
        };
        let its = self.exchange.as_deref();
        its.is_none_or(|x| x == exchange || exchange.contains(HOLE))
            && (self.address.iter()).any(|n| is(key, n.split_once('/').map_or(n, |(_, k)| k)))
    }

    fn shown(&self) -> String {
        match (&self.address, &self.exchange) {
            (Some(a), Some(x)) if !a.contains('/') => format!("\"{x}/{a}\""),
            (Some(a), _) => format!("\"{a}\""),
            _ => format!("`{}`", self.name),
        }
    }
}

/// Whose side a line of a block takes, of a document: that of the service it
/// is about, or of who uses that.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Service,
    User,
}

impl Read {
    fn operation(&self, name: &str) -> Option<&Operation> {
        let is = |o: &&Operation| o.name.as_deref() == Some(name);
        self.operations.iter().find(is)
    }

    /// The operation that a line of the block names, if it names one.
    fn named(&self, d: &EventsDecl, line: Line) -> Option<&Operation> {
        let all = &d.document.as_ref()?.operations;
        self.operation(&all.iter().find(|n| n.of == line)?.name)
    }

    /// The channels that a line speaks of, each with the messages it may be
    /// one of there.
    fn at(
        &self,
        d: &EventsDecl,
        line: Line,
        places: &[&str],
        kind: Option<Kind>,
    ) -> Vec<(&Channel, Vec<&Message>)> {
        if let Some(o) = self.named(d, line) {
            let c = &self.channels[o.channel];
            let own = |i: &usize| o.messages.as_ref().is_none_or(|m| m.contains(i));
            let its = c.messages.iter().enumerate().filter(|(i, _)| own(i));
            return vec![(c, its.map(|(_, m)| m).collect())];
        }
        let hears = matches!(line, Line::Hear(_));
        let its = |t: &&str| {
            let here = self.channels.iter();
            let here = here.filter(|c| c.is_at(kind, t, hears));
            here.map(|c| (c, c.messages.iter().collect()))
                .collect::<Vec<_>>()
        };
        places.iter().flat_map(its).collect()
    }

    /// Whose side a line may take: both, where the document does not say who
    /// does what there.
    fn sides(&self, d: &EventsDecl, line: Line, at: &[(&Channel, Vec<&Message>)]) -> Vec<Side> {
        let of = |o: &Operation| match o.sends == matches!(line, Line::Send(_)) {
            true => Side::Service,
            false => Side::User,
        };
        if let Some(o) = self.named(d, line) {
            return vec![of(o)];
        }
        let mut out = vec![];
        for (c, _) in at {
            let its = (self.operations.iter())
                .filter(|o| std::ptr::eq(&self.channels[o.channel], *c))
                .map(of);
            let its: Vec<Side> = its.collect();
            match its.is_empty() {
                true => return vec![Side::Service, Side::User],
                false => out.extend(its),
            }
        }
        out
    }

    /// Where a line that names an operation goes.
    fn place(&self, d: &EventsDecl, n: &Named, kind: Option<Kind>) -> Result<Expr, String> {
        let Some(o) = self.operation(&n.name) else {
            let all: Vec<&str> = (self.operations.iter())
                .filter_map(|o| o.name.as_deref())
                .collect();
            let near = crate::check::near(&n.name, all.iter().copied());
            return Err(match (all.is_empty(), near.is_empty()) {
                (true, _) => {
                    "the document names no operation: say the place, between quotes".into()
                }
                (_, true) => {
                    let more = if all.len() > 12 { ", …" } else { "" };
                    let some: Vec<String> =
                        all.iter().take(12).map(|n| format!("\"{n}\"")).collect();
                    format!(
                        "the document has no such operation. It has {}{more}",
                        some.join(", ")
                    )
                }
                _ => format!("the document has no such operation{near}"),
            });
        };
        let hears = matches!(n.of, Line::Hear(_));
        let c = &self.channels[o.channel];
        let web = |s: &Server| s.url.as_ref().is_ok_and(|u| u.starts_with("http"));
        let web = match &d.url {
            Some(url) => url.starts_with("http"),
            None => d.url_var.is_none() && self.chosen(d).any(web),
        };
        let at = match (&c.address, &c.other, &c.exchange) {
            (a, Some(own), None) if matches!(kind, Some(Kind::Amqp | Kind::Kafka | Kind::Pulsar)) || a.is_none() => own.clone(),
            (_, Some(queue), _) if hears && kind == Some(Kind::Amqp) => queue.clone(),
            (Some(a), _, Some(x)) if kind == Some(Kind::Amqp) && !a.contains('/') => format!("{x}/{a}"),
            (Some(a), ..) if web && !a.starts_with('/') => format!("/{a}"),
            (Some(a), ..) => a.clone(),
            _ => return Err("the document says no address for it, for it is known only while the service runs: say the place, between quotes".into()),
        };
        let fills = |part: &str| match n.of {
            Line::Send(i) => {
                let s = &d.sends[i];
                let b = s.bind.as_deref().unwrap_or("it");
                format!(
                    "`send {} {b} to operation \"{}\" {{ {part}: {b}.{part} }}`",
                    s.signal, n.name
                )
            }
            Line::Hear(_) => format!("`hear operation \"{}\" {{ {part}: \"...\" }}`", n.name),
        };
        let names = at.split('{').skip(1).filter_map(|p| p.split_once('}'));
        let names: Vec<&str> = names.map(|(n, _)| n).collect();
        if let Some((k, _)) = n.given.iter().find(|(k, _)| !names.contains(&k.as_str())) {
            let near = crate::check::near(k, names.iter().copied());
            return Err(format!("its address, \"{at}\", has no part `{k}`{near}"));
        }
        let (mut parts, mut rest) = (vec![], at.as_str());
        while let Some((before, more)) = rest.split_once('{') {
            let Some((part, after)) = more.split_once('}') else {
                break;
            };
            parts.push(Part::Lit(before.to_string()));
            let given = n.given.iter().find(|(k, _)| k == part).map(|(_, v)| v);
            let usual = c.usual.iter().find(|(k, _)| k == part);
            let whole = {
                let sign = |c: char| matches!(c, '/' | '.');
                (before.is_empty() || before.ends_with(sign))
                    && (after.is_empty() || after.starts_with(sign))
            };
            let may = c.params.iter().find(|(k, _)| k == part).map(|(_, m)| m);
            parts.push(match (given, usual) {
                (Some(Expr::Lit(Value::String(v))), _) => {
                    if let Some(may) = may.filter(|m| !m.is_empty() && !m.contains(v)) {
                        return Err(format!(
                            "its `{part}` is one of {}, not \"{v}\"",
                            may.join(", ")
                        ));
                    }
                    Part::Lit(v.clone())
                }
                (Some(v), _) => Part::Expr(v.clone()),
                (None, _) if hears && whole && kind.is_some_and(Kind::has_filters) => Part::Lit(
                    if matches!(kind, Some(Kind::Mqtt | Kind::Mqtt5)) {
                        "+"
                    } else {
                        "*"
                    }
                    .into(),
                ),
                (None, Some((_, v))) => Part::Lit(v.clone()),
                (None, None) => {
                    let why = match (hears, kind) {
                        (false, _) => "",
                        (true, None) => {
                            ", and which broker it is is not known here (`server: \"...\"` says it)"
                        }
                        (true, Some(_)) => ", and here a place is heard by its whole name",
                    };
                    return Err(format!(
                        "its address, \"{at}\", has a part `{part}`{why}: {}",
                        fills(part)
                    ));
                }
            });
            rest = after;
        }
        parts.push(Part::Lit(rest.to_string()));
        if parts.iter().all(|p| matches!(p, Part::Lit(_))) {
            let all = parts.iter().map(|p| match p {
                Part::Lit(s) => s.as_str(),
                Part::Expr(_) => "",
            });
            return Ok(Expr::Lit(Value::String(all.collect())));
        }
        parts.retain(|p| !matches!(p, Part::Lit(s) if s.is_empty()));
        Ok(Expr::Str(parts))
    }

    /// Which broker the block speaks to, as far as it is known.
    /// The server the program names, or all where it names none.
    fn chosen<'s>(&'s self, d: &'s EventsDecl) -> impl Iterator<Item = &'s Server> {
        let named = d.document.as_ref().and_then(|x| x.server.as_ref());
        (self.servers.iter()).filter(move |s| named.is_none_or(|(n, _)| *n == s.name))
    }

    fn kind(&self, d: &EventsDecl) -> Option<Kind> {
        if let Some(url) = &d.url {
            return crate::broker::kind_of(url);
        }
        let mut kinds: Vec<Kind> = (self.chosen(d))
            .filter_map(|s| crate::broker::kind_of(s.url.as_ref().ok()?))
            .collect();
        kinds.dedup();
        match kinds[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Where the broker is, of a block that does not say so itself.
    pub fn address(&self, d: &EventsDecl) -> Result<String, String> {
        let named = d.document.as_ref().and_then(|x| x.server.as_ref());
        let known = || {
            let all: Vec<String> = (self.servers.iter())
                .map(|s| format!("\"{}\" ({})", s.name, s.protocol))
                .collect();
            all.join(", ")
        };
        let s = match (named, &self.servers[..]) {
            (Some((n, _)), all) => all.iter().find(|s| s.name == *n).ok_or_else(|| {
                let near = crate::check::near(n, all.iter().map(|s| s.name.as_str()));
                match near.is_empty() {
                    true => format!("the document has no server \"{n}\". It has {}", known()),
                    false => format!("the document has no server \"{n}\"{near}"),
                }
            })?,
            (None, []) => {
                return Err("the document names no server: say where the broker is, `url: BROKER_URL`".into())
            }
            (None, [one]) => one,
            (None, _) => {
                return Err(format!(
                    "the document has several servers: say which, `server: \"{}\"`, or where the broker is, `url: BROKER_URL`. It has {}",
                    self.servers[0].name,
                    known()
                ))
            }
        };
        let what = format!("server \"{}\"", s.name);
        let mut url = s.url.clone().map_err(|why| format!("{what}: {why}"))?;
        let given = named.map(|(_, v)| &v[..]).unwrap_or(&[]);
        if let Some((n, _)) = given
            .iter()
            .find(|(n, _)| !s.vars.iter().any(|v| v.0 == *n))
        {
            let near = crate::check::near(n, s.vars.iter().map(|v| v.0.as_str()));
            return Err(format!("{what} has no variable `{n}`{near}"));
        }
        for (n, usual, may) in &s.vars {
            let own = given.iter().find(|(x, _)| x == n).map(|(_, v)| v);
            let v = own.or(usual.as_ref()).ok_or_else(|| {
                format!(
                    "{what} is not whole without its `{n}`: `server: \"{}\" {{ {n}: \"...\" }}`",
                    s.name
                )
            })?;
            if !may.is_empty() && !may.contains(v) {
                return Err(format!(
                    "{what}: its `{n}` is one of {}, not \"{v}\"",
                    may.join(", ")
                ));
            }
            url = url.replace(&format!("{{{n}}}"), v);
        }
        if url.contains(['{', '}']) {
            return Err(format!(
                "{what}: its address, {url}, has a part that no variable fills in"
            ));
        }
        Ok(url)
    }

    /// Whether whoever speaks to the server of a block signs in.
    fn signs_in(&self, d: &EventsDecl) -> Option<&str> {
        let named = d.document.as_ref().and_then(|x| x.server.as_ref());
        let of = |s: &&Server| named.is_none_or(|(n, _)| *n == s.name);
        let one = self.servers.iter().find(of)?;
        one.signs_in.then_some(one.name.as_str())
    }

    fn known(&self) -> String {
        let mut some: Vec<String> = vec![];
        for c in &self.channels {
            let one = c.shown();
            if !some.contains(&one) {
                some.push(one);
            }
        }
        let more = if some.len() > 12 { ", …" } else { "" };
        some.truncate(12);
        format!("{}{more}", some.join(", "))
    }

    fn no_place(&self) -> String {
        match self.channels.is_empty() {
            true => "the document has no channel".into(),
            false => format!("the document has no such place. It has {}", self.known()),
        }
    }
}

/// Why a block is not what its document says: each with its line.
pub fn misfits(f: &File, d: &EventsDecl) -> Vec<(usize, String)> {
    let Some((of, read)) = d
        .document
        .as_ref()
        .and_then(|x| Some((x, x.read.as_ref()?)))
    else {
        return vec![];
    };
    let mut out = vec![];
    if d.url_var.is_none() && d.key.is_none() && d.door.is_none() {
        if let Some(name) = read.signs_in(d) {
            out.push((
                of.line,
                match read.kind(d) {
                    Some(_) => format!("the document says that who speaks to the server \"{name}\" signs in: `key: BROKER_KEY`, a variable that holds `name:password`"),
                    None => format!("the document says that who speaks to the server \"{name}\" shows a key: `key: EVENTS_KEY`, a variable that holds it"),
                },
            ));
        }
    }
    let kind = read.kind(d);
    if let (Some(url), false) = (&d.url, read.servers.is_empty()) {
        // Some names are of a product or an interface, which is spoken to in
        // one of these.
        let any = ["jms", "ibmmq", "ibmmq-secure", "solace"];
        let same = |s: &Server| match &s.url {
            Ok(u) => crate::broker::kind_of(u) == kind,
            Err(_) => any.contains(&s.protocol.as_str()) && kind.is_some(),
        };
        if !read.servers.iter().any(same) {
            let all: Vec<&str> = read.servers.iter().map(|s| s.protocol.as_str()).collect();
            let scheme = url.split("://").next().unwrap_or("");
            out.push((
                of.line,
                format!(
                    "the address is of `{scheme}`, and the servers of the document speak {}",
                    all.join(", ")
                ),
            ));
        }
    }
    let unknown = read
        .channels
        .iter()
        .any(|c| c.address.is_none() && c.other.is_none());
    // Whose side the lines before this one take, and by which of them.
    let mut side: Option<(Side, usize)> = None;
    for (i, s) in d.sends.iter().enumerate() {
        let Some(place) = s.to.as_ref().and_then(held_place) else {
            continue;
        };
        let what = format!("`send {}`", s.signal);
        let its = read.at(d, Line::Send(i), &[&place], kind);
        let sides = read.sides(d, Line::Send(i), &its);
        out.extend(turned(&mut side, &sides, &what, "sends", s.line, &its));
        if its.is_empty() {
            if !unknown {
                out.push((s.line, format!("{what}: {}", read.no_place())));
            }
            continue;
        }
        let Some(ty) = f.signal(&s.signal).map(|x| &x.ty) else {
            continue;
        };
        let says = s.kind.as_deref();
        let fits = |m: &Message| -> Result<(), String> {
            if let Some(types) = &m.event {
                let own = says.unwrap_or(&s.signal);
                if !types.is_empty() && !types.iter().any(|t| t == own) {
                    return Err(format!("is a CloudEvent of the type \"{}\", and this one is of \"{own}\": `as \"{0}\"`", types.join("\", \"")));
                }
                if d.form != Form::Whole {
                    return Err("is a CloudEvent, whole in the message: leave `form` out".into());
                }
            } else if d.form == Form::Whole {
                return Err("is the value alone, and the block puts it in a CloudEvent: `form: plain` sends the value and nothing around it".into());
            }
            let around = |h: &String| {
                s.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(h))
                    || (d.form == Form::Headers && of_an_event(h))
                    || h.eq_ignore_ascii_case("content-type")
            };
            if let Some(h) = m.headers.iter().find(|h| !around(h)) {
                return Err(format!(
                    "needs the header `{h}`: `headers {{ \"{h}\": ... }}` after where it goes"
                ));
            }
            held(f, d, m, ty, true)
        };
        let all: Vec<&Message> = its.iter().flat_map(|(_, m)| m).copied().collect();
        let its: Vec<&Channel> = its.iter().map(|(c, _)| *c).collect();
        let said = all.iter().map(|m| (*m, fits(m)));
        let bad: Vec<(&Message, String)> = match all.is_empty() {
            true => vec![],
            false => match said
                .map(|(m, r)| r.map_err(|why| (m, why)))
                .collect::<Vec<_>>()
            {
                all if all.iter().any(Result::is_ok) => vec![],
                all => all.into_iter().filter_map(Result::err).collect(),
            },
        };
        out.extend(told(&what, &its, &bad).map(|m| (s.line, m)));
    }
    let ears = f.webhooks.iter().filter(|h| h.of(&d.name));
    for (i, h) in ears.enumerate() {
        let topics: Vec<&String> = h.heard.iter().flat_map(|x| &x.topics).collect();
        let mut its: Vec<(&Channel, Vec<&Message>)> = vec![];
        for t in topics {
            let here = read.at(d, Line::Hear(i), &[t], kind);
            if here.is_empty() && !unknown {
                out.push((h.line, format!("`hear \"{t}\"`: {}", read.no_place())));
            }
            let sides = read.sides(d, Line::Hear(i), &here);
            let named = of.operations.iter().find(|n| n.of == Line::Hear(i));
            let what = named.map_or_else(|| format!("`hear \"{t}\"`"), |n| n.what(d));
            out.extend(turned(&mut side, &sides, &what, "hears", h.line, &here));
            its.extend(here);
        }
        let all: Vec<(&Channel, &Message)> = (its.iter())
            .flat_map(|(c, all)| all.iter().map(|m| (*c, *m)))
            .collect();
        if all.is_empty() {
            continue;
        }
        for l in &h.lines {
            // A CloudEvent is known by its type, any other by its place.
            let meant = |(c, m): &&(&Channel, &Message)| match &m.event {
                _ if l.events.is_empty() => true,
                Some(types) => types.is_empty() || types.iter().any(|t| l.events.contains(t)),
                None => l.events.iter().any(|e| c.is_at(kind, e, false)),
            };
            let mine: Vec<&(&Channel, &Message)> = all.iter().filter(meant).collect();
            let what = match l.events.is_empty() {
                true => "`on any`".to_string(),
                false => format!("`on \"{}\"`", l.events.join("\", \"")),
            };
            if mine.is_empty() {
                let mut has: Vec<String> = (all.iter())
                    .flat_map(|(c, m)| match &m.event {
                        Some(types) => types.iter().map(|t| format!("\"{t}\"")).collect(),
                        None => vec![c.shown()],
                    })
                    .collect();
                has.dedup();
                out.push((
                    l.line,
                    format!(
                        "{what}: the document has no such event there. It has {}",
                        has.join(", ")
                    ),
                ));
                continue;
            }
            let said = mine.iter().map(|(_, m)| (*m, held(f, d, m, &l.ty, false)));
            let said: Vec<_> = said.collect();
            if said.iter().any(|(_, r)| r.is_ok()) {
                continue;
            }
            let bad = said.into_iter().filter_map(|(m, r)| Some((m, r.err()?)));
            let bad: Vec<(&Message, String)> = bad.collect();
            let at: Vec<&Channel> = mine.iter().map(|(c, _)| *c).collect();
            out.extend(told(&what, &at, &bad).map(|m| (l.line, m)));
        }
    }
    out
}

/// A line that takes the other side than those before it.
fn turned(
    side: &mut Option<(Side, usize)>,
    sides: &[Side],
    what: &str,
    does: &str,
    line: usize,
    at: &[(&Channel, Vec<&Message>)],
) -> Option<(usize, String)> {
    let first = *sides.first()?;
    if sides.iter().any(|s| *s != first) {
        return None;
    }
    let Some((was, by)) = *side else {
        *side = Some((first, line));
        return None;
    };
    if was == first {
        return None;
    }
    let who = |s: Side| match s {
        Side::Service => "the service",
        Side::User => "whoever uses the service",
    };
    let place = at.first().map(|(c, _)| c.shown()).unwrap_or_default();
    Some((
        line,
        format!(
            "{what}: by the document it is {} that {does} at {place}, and line {} of this block speaks as {}. A block is one of the two: the other has a block of its own, with the same document",
            who(first),
            by % crate::FILE_SPAN,
            who(was),
        ),
    ))
}

/// A header that a CloudEvent brings itself.
fn of_an_event(h: &str) -> bool {
    let h = h.to_ascii_lowercase();
    ["ce-", "ce_", "cloudevents:", "cloudevents_"]
        .iter()
        .any(|b| h.starts_with(b))
}

fn told(what: &str, at: &[&Channel], bad: &[(&Message, String)]) -> Option<String> {
    let place = at.first().map(|c| c.shown()).unwrap_or_default();
    match bad {
        [] => None,
        [(m, why)] => Some(format!(
            "{what}: in the document the message `{}` at {place} {why}",
            m.name
        )),
        all => {
            let each: Vec<String> = all
                .iter()
                .take(4)
                .map(|(m, why)| format!("`{}` {why}", m.name))
                .collect();
            Some(format!(
                "{what}: it is none of the messages that the document has at {place}: {}",
                each.join("; ")
            ))
        }
    }
}

/// Whether a type is that of what a message holds.
fn held(f: &File, d: &EventsDecl, m: &Message, ty: &Type, giving: bool) -> Result<(), String> {
    match (&m.coded, d.data) {
        (Some((sort, _)), own) if own != Some(*sort) => {
            return Err(format!(
                "is kept in {0}: `data: {1}` in the block, and a type read from its schema, {2}",
                sort.name(),
                sort.word(),
                sort.declared("Parcel")
            ))
        }
        (Some((_, schema)), _) => return in_bytes(f, schema, ty, giving),
        (None, Some(sort)) => {
            return Err(format!(
                "is not kept in {}, and the block says `data: {}`",
                sort.name(),
                sort.word()
            ))
        }
        (None, None) => {}
    }
    let made = match &m.holds {
        Ok(Some(made)) => made,
        Ok(None) => return Ok(()),
        // Read as it came.
        Err(_) if !giving && matches!(ty.solid(), Type::Text) => return Ok(()),
        Err(why) => return Err(why.clone()),
    };
    if !giving && matches!(ty.solid(), Type::Text) {
        return Ok(());
    }
    crate::openapi::called::answer_fits(f, made, ty, giving)
}

/// The same of one that is no JSON, where the document has its schema.
fn in_bytes(f: &File, schema: &Value, ty: &Type, giving: bool) -> Result<(), String> {
    use crate::avro::{self, Schema};
    use crate::coded::{self, Wire};
    // (That it has one is said by the block.)
    match (coded::of(f, ty), schema) {
        (Some(Wire::Avro(own)), v) if !v.is_null() => {
            let theirs =
                Schema::of(v).map_err(|m| format!("has a schema that cannot be read: {m}"))?;
            let (w, r) = match giving {
                true => (own, &theirs),
                false => (&theirs, own),
            };
            avro::may_read(w, r).map_err(|m| format!("is of another schema: {m}"))
        }
        (Some(Wire::Message(m, own)), Value::String(text)) => {
            match coded::same_messages(m, own, text) || coded::has_message(text, m.full_name()) {
                true => Ok(()),
                false => Err(format!(
                    "is of a `.proto` that has no message `{}`",
                    m.full_name()
                )),
            }
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: Kind, place: &str, address: &str, hears: bool) -> bool {
        let c = Channel {
            name: "c".into(),
            usual: vec![],
            address: Some(address.into()),
            params: vec![("region".into(), vec!["eu".into(), "us".into()])],
            exchange: Some("shop".into()),
            other: Some("all_orders".into()),
            messages: vec![],
        };
        c.is_at(Some(kind), place, hears)
    }

    #[test]
    fn a_place_is_one_of_the_documents() {
        use Kind::*;
        for (kind, place, address, hears, is) in [
            (Mqtt, "orders/\u{1}", "orders/{city}", false, true),
            (Mqtt, "orders/\u{1}", "orders/placed", false, false),
            (Mqtt, "orders/lyon", "orders/{city}", false, true),
            (Mqtt, "orders/lyon/x", "orders/{city}", false, false),
            (Mqtt, "eu/x", "{region}/x", false, true),
            (Mqtt, "asia/x", "{region}/x", false, false),
            (Mqtt, "\u{1}/x", "{region}/x", false, true),
            (Mqtt, "a/n-7/x", "a/n-{n}/x", false, true),
            (Mqtt, "a/m-7/x", "a/n-{n}/x", false, false),
            (Mqtt, "orders/#", "orders/{city}/placed", true, true),
            (Mqtt, "orders/+/placed", "orders/{city}/placed", true, true),
            (Mqtt, "orders/+", "orders/{city}/placed", true, false),
            (Nats, "orders.*", "orders.{city}", true, true),
            (Nats, "orders.>", "orders.{city}.placed", true, true),
            (Kafka, "orders.placed", "orders.placed", false, true),
            (Kafka, "all_orders", "orders.placed", true, true),
            (Amqp, "shop/orders.\u{1}", "orders.{city}", false, true),
            (Amqp, "desk/orders.\u{1}", "orders.{city}", false, false),
            (Amqp, "shop/orders.#", "orders.{city}.x", true, true),
            (Amqp, "all_orders", "orders.{city}", true, true),
        ] {
            assert_eq!(at(kind, place, address, hears), is, "{place} {address}");
        }
    }
}
