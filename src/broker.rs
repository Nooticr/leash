//! Message brokers: where an `events` block sends to and hears from, when its
//! address is not a web address.
//!
//! ```text
//! events shop {
//!   url: BROKER_URL                       // mqtt://  amqp://  nats://  kafka://  redis://
//!   key: BROKER_KEY                       // user:password
//!   source: "https://shop.example"
//!   send order_placed as "com.example.order.placed" to "orders/placed"
//!   hear "parcels/#" as carrier {
//!     on "com.carrier.parcel" p: Parcel emit parcel_arrived(p)
//!   }
//! }
//! ```
//!
//! Each protocol is written here at the size it is needed: publish one
//! message and be told that the broker has it; take one message at a time and
//! say that it is dealt with. The engine is synchronous and threaded, and
//! links no asynchronous client. What goes over the line is a CloudEvent, as
//! its own bindings for these protocols say; what comes may be one, or a
//! message of any program's.
//!
//! Both ways are at least once. A message is acknowledged when the signal it
//! says is on disk (`serve.rs`), so a server that dies in between is given it
//! again, and the signal's id knows it.

pub mod amqp;
pub mod amqp1;
pub mod anypoint;
pub mod aws;
mod cloud;
pub mod kafka;
mod kafka_wire;
pub mod mercure;
pub mod mqtt;
pub mod nats;
pub mod pubsub;
pub mod pulsar;
pub mod redis;
pub mod stomp;
pub mod ws;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a connection may take, and an answer to one thing asked.
const CONNECT: Duration = Duration::from_secs(10);
pub(crate) const ANSWER: Duration = Duration::from_secs(20);

/// The largest message taken from a broker: that of a webhook.
pub(crate) const MOST: usize = 16 * 1024 * 1024;

/// Which protocol an address speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Version 3.1.1.
    Mqtt,
    Mqtt5,
    /// Version 0-9-1, RabbitMQ's.
    Amqp,
    Amqp1,
    Nats,
    Kafka,
    /// A stream of Redis.
    Redis,
    /// A channel of Redis, which keeps nothing.
    RedisChannel,
    /// A queue of Amazon SQS.
    Sqs,
    /// A topic of Amazon SNS.
    Sns,
    /// A topic of Google Cloud Pub/Sub.
    PubSub,
    /// A WebSocket, which keeps nothing.
    Ws,
    /// Of ActiveMQ, Artemis and RabbitMQ.
    Stomp,
    Pulsar,
    /// A hub of Mercure.
    Mercure,
    /// MuleSoft's.
    AnypointMq,
}

impl Kind {
    /// What a place on it is called.
    pub fn place(self) -> &'static str {
        match self {
            Kind::Mqtt
            | Kind::Mqtt5
            | Kind::Kafka
            | Kind::Sns
            | Kind::PubSub
            | Kind::Pulsar
            | Kind::Mercure => "topic",
            Kind::Sqs | Kind::AnypointMq => "queue",
            Kind::Stomp => "destination",
            Kind::Amqp1 => "address",
            Kind::Ws => "path",
            Kind::Amqp => "queue, or an exchange and a routing key (`\"orders/placed.eu\"`)",
            Kind::Nats => "subject",
            Kind::Redis => "stream",
            Kind::RedisChannel => "channel",
        }
    }

    /// What has no headers, in the words of a message: a message of it is its
    /// body, and nothing beside.
    pub fn is_bare(self) -> Option<&'static str> {
        match self {
            Kind::Mqtt => Some("a message of MQTT 3.1.1"),
            Kind::RedisChannel => Some("a message of a Redis channel"),
            Kind::Ws => Some("a message of a WebSocket"),
            Kind::Mercure => Some("a message of a Mercure hub"),
            _ => None,
        }
    }

    /// Whether a place that is heard may be several, by a sign of the
    /// broker's.
    pub fn has_filters(self) -> bool {
        matches!(
            self,
            Kind::Mqtt | Kind::Mqtt5 | Kind::Amqp | Kind::Nats | Kind::Stomp
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Mqtt => "MQTT 3.1.1",
            Kind::Mqtt5 => "MQTT 5",
            Kind::Amqp => "AMQP 0-9-1 (RabbitMQ)",
            Kind::Amqp1 => "AMQP 1.0",
            Kind::Nats => "NATS",
            Kind::Kafka => "Kafka",
            Kind::Redis => "Redis streams",
            Kind::RedisChannel => "Redis channels",
            Kind::Sqs => "Amazon SQS",
            Kind::Sns => "Amazon SNS",
            Kind::PubSub => "Google Cloud Pub/Sub",
            Kind::Ws => "WebSocket",
            Kind::Stomp => "STOMP",
            Kind::Pulsar => "Pulsar",
            Kind::Mercure => "Mercure",
            Kind::AnypointMq => "Anypoint MQ",
        }
    }
}

/// The schemes, whether each is TLS, and the port of one that names none.
const SCHEMES: [(&str, Kind, bool, u16); 33] = [
    ("mqtt", Kind::Mqtt, false, 1883),
    ("mqtts", Kind::Mqtt, true, 8883),
    ("mqtt5", Kind::Mqtt5, false, 1883),
    ("mqtt5s", Kind::Mqtt5, true, 8883),
    ("amqp", Kind::Amqp, false, 5672),
    ("amqps", Kind::Amqp, true, 5671),
    ("amqp1", Kind::Amqp1, false, 5672),
    ("amqp1s", Kind::Amqp1, true, 5671),
    ("nats", Kind::Nats, false, 4222),
    ("tls", Kind::Nats, true, 4222),
    ("kafka", Kind::Kafka, false, 9092),
    ("kafkas", Kind::Kafka, true, 9093),
    ("kafka+ssl", Kind::Kafka, true, 9093),
    ("redis", Kind::Redis, false, 6379),
    ("rediss", Kind::Redis, true, 6379),
    ("redis+pubsub", Kind::RedisChannel, false, 6379),
    ("rediss+pubsub", Kind::RedisChannel, true, 6379),
    ("sqs", Kind::Sqs, true, 443),
    ("sqs+http", Kind::Sqs, false, 80),
    ("sns", Kind::Sns, true, 443),
    ("sns+http", Kind::Sns, false, 80),
    ("pubsub", Kind::PubSub, true, 443),
    ("pubsub+http", Kind::PubSub, false, 80),
    ("ws", Kind::Ws, false, 80),
    ("wss", Kind::Ws, true, 443),
    ("stomp", Kind::Stomp, false, 61613),
    ("stomps", Kind::Stomp, true, 61614),
    ("pulsar", Kind::Pulsar, false, 6650),
    ("pulsar+ssl", Kind::Pulsar, true, 6651),
    ("mercure", Kind::Mercure, true, 443),
    ("mercure+http", Kind::Mercure, false, 80),
    ("anypointmq", Kind::AnypointMq, true, 443),
    ("anypointmq+http", Kind::AnypointMq, false, 80),
];

/// The names of the schemes, for a message.
pub const NAMES: &str = "`mqtt`, `mqtts`, `mqtt5`, `mqtt5s`, `amqp`, `amqps`, `amqp1`, `amqp1s`, `nats`, `tls` (NATS), `kafka`, `kafkas`, `redis`, `rediss`, `redis+pubsub`, `rediss+pubsub`, `sqs`, `sns`, `pubsub` (Google's), `ws`, `wss`, `stomp`, `stomps`, `pulsar`, `pulsar+ssl`, `mercure`, `anypointmq`";

/// Which broker an address is of, or none: a web address.
pub fn kind_of(url: &str) -> Option<Kind> {
    let scheme = url.split_once("://")?.0.to_ascii_lowercase();
    SCHEMES.iter().find(|s| s.0 == scheme).map(|s| s.1)
}

/// The port an address of a broker means when it names none.
pub fn port_of(url: &str) -> Option<u16> {
    let scheme = url.split_once("://")?.0.to_ascii_lowercase();
    SCHEMES.iter().find(|s| s.0 == scheme).map(|s| s.3)
}

/// An address, read.
#[derive(Clone)]
pub struct Address {
    pub kind: Kind,
    pub tls: bool,
    /// Each `host:port` named (Kafka and NATS name several).
    pub hosts: Vec<String>,
    /// What stands after the host: the virtual host of an AMQP address.
    pub path: String,
    /// What stands after a `?`.
    pub query: String,
    pub user: Option<String>,
    pub password: Option<String>,
    /// What the variable of `key:` holds, as it stands.
    pub key: Option<String>,
    /// A token it was given where the block signs in (`oauth`). It is the
    /// password too, where a protocol knows none.
    pub token: Option<String>,
    /// What the program may speak to (`egress`).
    pub fence: Option<crate::data_policy::Fence>,
    /// What it shows of itself, and whom it believes, where the program
    /// says it of this host.
    pub certs: crate::tls::Certs,
    pub ws: Ws,
}

/// What only a WebSocket is told.
#[derive(Clone, Default)]
pub struct Ws {
    /// Which header the key goes in; unsaid, `Authorization: Bearer`.
    pub header: Option<String>,
    /// What is said first where this program listens.
    pub first: Vec<String>,
    /// An event goes whole, as CloudEvents has it.
    pub whole: bool,
}

/// What a client says where the broker does not know the program, or not by
/// this key.
pub(crate) const NOT_IN: &str = "it does not let this program in";

/// Whether a connection was refused for what the program says it is, and not
/// for what it may do: a 403, which the message says after these words. (What
/// stands before them is the broker's address, and a port may be 46403.)
pub(crate) fn kept_out(why: &str) -> bool {
    let not = [NOT_IN, "Authorization Violation"];
    let of = |n: &&str| why.split_once(*n).map(|(_, after)| after);
    let said = not.iter().find_map(of);
    said.is_some_and(|s| !s.split(|c: char| !c.is_ascii_digit()).any(|w| w == "403"))
}

/// Whether a password may cross a network in clear text: said once, by who
/// runs the server.
pub(crate) fn clear_is_allowed() -> bool {
    std::env::var("LEASH_BROKER_ALLOW_CLEARTEXT_AUTH")
        .is_ok_and(|v| matches!(v.trim(), "yes" | "1" | "true"))
}

impl Address {
    /// Reads an address. `key` is what the variable of `key:` holds, and wins
    /// over what the address says of itself: `user:password`, or a password
    /// alone where the address names the user.
    pub fn read(url: &str, key: Option<&str>) -> Result<Address, String> {
        let (scheme, rest) = url
            .split_once("://")
            .ok_or("it is no address: a broker's begins with `mqtt://`, `amqp://`, `nats://` or `kafka://`")?;
        let scheme = scheme.to_ascii_lowercase();
        let (_, kind, tls, port) = SCHEMES
            .iter()
            .copied()
            .find(|s| s.0 == scheme)
            .ok_or_else(|| format!("`{scheme}` is no broker's: {NAMES}"))?;
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        let path = tail.strip_prefix('/').unwrap_or("");
        let query = tail.split('#').next().unwrap_or("").split_once('?');
        let query = query.map_or("", |(_, q)| q).to_string();
        let path = path.split(['?', '#']).next().unwrap_or("").to_string();
        let (who, hosts) = match authority.rsplit_once('@') {
            Some((w, h)) => (Some(w), h),
            None => (None, authority),
        };
        let mut all = vec![];
        for h in hosts.split(',').map(str::trim).filter(|h| !h.is_empty()) {
            // `[::1]:9092` has colons of its own.
            let after = h.rsplit(']').next().unwrap_or(h);
            all.push(match after.rsplit_once(':') {
                Some((_, p)) if p.parse::<u16>().is_ok() => h.to_string(),
                Some(_) => return Err(format!("`{h}` has a port that is no number")),
                None => format!("{h}:{port}"),
            });
        }
        if all.is_empty() {
            return Err("it names no host".into());
        }
        let part = |s: &str| crate::db::percent_decoded(s);
        let (mut user, mut password) = match who.map(|w| w.split_once(':').unwrap_or((w, ""))) {
            Some((u, p)) => (Some(part(u)), (!p.is_empty()).then(|| part(p))),
            None => (None, None),
        };
        if let Some(key) = key {
            match key.split_once(':') {
                Some((u, p)) => {
                    user = Some(u.to_string());
                    password = Some(p.to_string());
                }
                None => password = Some(key.to_string()),
            }
        }
        Ok(Address {
            kind,
            tls,
            hosts: all,
            path,
            query,
            user,
            password,
            key: key.map(String::from),
            token: None,
            fence: None,
            certs: Default::default(),
            ws: Ws::default(),
        })
    }

    /// A password does not cross a network where whoever is between can read
    /// it.
    fn clear(&self, host: &str) -> Result<(), String> {
        if self.tls
            || self.password.is_none()
            || clear_is_allowed()
            || crate::natsauth::is_loopback(crate::natsauth::host_of(host))
        {
            return Ok(());
        }
        let with = match self.kind {
            Kind::Mqtt => "mqtts://",
            Kind::Mqtt5 => "mqtt5s://",
            Kind::Amqp1 => "amqp1s://",
            Kind::Amqp => "amqps://",
            Kind::Nats => "tls://",
            Kind::Kafka => "kafkas://",
            Kind::Redis => "rediss://",
            Kind::RedisChannel => "rediss+pubsub://",
            Kind::Sqs => "sqs://",
            Kind::Sns => "sns://",
            Kind::PubSub => "pubsub://",
            Kind::Ws => "wss://",
            Kind::Stomp => "stomps://",
            Kind::Pulsar => "pulsar+ssl://",
            Kind::Mercure => "mercure://",
            Kind::AnypointMq => "anypointmq://",
        };
        Err(format!(
            "the password would go to {host} in clear text, and anyone on the way could read it: use `{with}`, or, on a network you trust, set `LEASH_BROKER_ALLOW_CLEARTEXT_AUTH=yes`"
        ))
    }

    /// It is let in by a token: where a protocol knows none, that is the
    /// password, and the name is the address's, if it says one.
    pub fn signs_in(&mut self, token: String) {
        self.password = Some(token.clone());
        if matches!(
            self.kind,
            Kind::Amqp | Kind::Amqp1 | Kind::Mqtt | Kind::Mqtt5
        ) {
            self.user.get_or_insert_default();
        }
        self.key = Some(token.clone());
        self.token = Some(token);
    }

    /// Whether it may be spoken to with what it holds: asked before a server
    /// begins.
    pub fn fit(&self) -> Result<(), String> {
        match self.kind {
            Kind::Kafka => Ok(()),
            // (What is signed with a secret does not hold it.)
            Kind::Sqs | Kind::Sns => match (&self.user, &self.password) {
                (Some(_), Some(_)) => Ok(()),
                _ => Err(aws::lacks_key().into()),
            },
            _ => self.hosts.iter().try_for_each(|h| self.clear(h)),
        }
    }

    /// A connection to the first of its hosts that answers.
    pub(crate) fn connect(&self) -> Result<Line, String> {
        let mut said = vec![];
        for h in &self.hosts {
            match self.connect_to(h) {
                Ok(l) => return Ok(l),
                Err(m) => said.push(m),
            }
        }
        Err(said.join("; "))
    }

    pub(crate) fn connect_to(&self, host: &str) -> Result<Line, String> {
        // (Kafka is asked first how it lets somebody in: one way proves the
        // password without sending it.)
        if self.kind != Kind::Kafka {
            self.clear(host)?;
        }
        let its = (self.certs).config(crate::natsauth::host_of(host), self.tls)?;
        let at = |e: std::io::Error| format!("{host}: {e}");
        // A cluster names its other brokers itself: each is held to what the
        // program may speak to.
        let url = format!("{}://{host}", if self.tls { "https" } else { "http" });
        let pin = match &self.fence {
            Some(f) => f.url("the broker", &url).map_err(|r| r.why)?,
            None => None,
        };
        let addrs = match pin.as_ref().and_then(|_| crate::egress::pinned(&url)) {
            Some(a) => a,
            None => std::net::ToSocketAddrs::to_socket_addrs(host)
                .map_err(at)?
                .collect(),
        };
        let mut last = format!("{host}: no address");
        let mut found = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, CONNECT) {
                Ok(s) => {
                    found = Some(s);
                    break;
                }
                Err(e) => last = at(e),
            }
        }
        let mut sock = found.ok_or(last)?;
        let _ = sock.set_nodelay(true);
        let _ = sock.set_write_timeout(Some(ANSWER));
        let io = if self.tls {
            let name = crate::natsauth::server_name(crate::natsauth::host_of(host))?;
            let its = its.map_or_else(tls, Ok)?;
            let mut c = rustls::ClientConnection::new(its, name)
                .map_err(|e| format!("{host}: TLS: {e}"))?;
            let _ = sock.set_read_timeout(Some(ANSWER));
            while c.is_handshaking() {
                c.complete_io(&mut sock)
                    .map_err(|e| format!("{host}: TLS: {e}"))?;
            }
            Io::Tls(Box::new(rustls::StreamOwned::new(c, sock)))
        } else {
            Io::Plain(sock)
        };
        Ok(Line {
            io,
            host: host.to_string(),
            held: vec![],
            at: 0,
            most: MOST + 64 * 1024,
        })
    }
}

/// The TLS of a broker: its certificate is held to the roots of the machine
/// (`SSL_CERT_FILE` names others).
fn tls() -> Result<Arc<rustls::ClientConfig>, String> {
    static HELD: std::sync::OnceLock<Result<Arc<rustls::ClientConfig>, String>> =
        std::sync::OnceLock::new();
    HELD.get_or_init(|| crate::natsauth::Options::default().tls_config())
        .clone()
}

enum Io {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

/// A connection, read into a buffer: a protocol looks at what has come, and
/// takes what is whole. One thread has it.
pub(crate) struct Line {
    io: Io,
    pub(crate) host: String,
    held: Vec<u8>,
    at: usize,
    /// How long one piece may be.
    pub(crate) most: usize,
}

impl Line {
    /// What has come and was not taken.
    pub(crate) fn has(&self) -> &[u8] {
        &self.held[self.at..]
    }

    pub(crate) fn take(&mut self, n: usize) -> Vec<u8> {
        let out = self.held[self.at..self.at + n].to_vec();
        self.at += n;
        if self.at == self.held.len() {
            self.held.clear();
            self.at = 0;
        } else if self.at > 64 * 1024 {
            self.held.drain(..self.at);
            self.at = 0;
        }
        out
    }

    /// What was taken too early comes first again.
    pub(crate) fn put_back(&mut self, bytes: &[u8]) {
        let rest = self.held.split_off(self.at);
        self.held = [bytes, &rest].concat();
        self.at = 0;
    }

    /// Waits for more, this long. Whether some came.
    pub(crate) fn more(&mut self, wait: Duration) -> Result<bool, String> {
        let wait = wait.max(Duration::from_millis(1));
        let mut buf = [0u8; 32 * 1024];
        let got = match &mut self.io {
            Io::Plain(s) => {
                let _ = s.set_read_timeout(Some(wait));
                s.read(&mut buf)
            }
            Io::Tls(s) => {
                let _ = s.sock.set_read_timeout(Some(wait));
                s.read(&mut buf)
            }
        };
        match got {
            Ok(0) => Err(format!("{} closed the connection", self.host)),
            Ok(n) => {
                self.held.extend_from_slice(&buf[..n]);
                Ok(true)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::UnexpectedEof
                ) =>
            {
                Err(format!("{} closed the connection", self.host))
            }
            Err(e) => Err(format!("{}: {e}", self.host)),
        }
    }

    /// The next piece that `whole` finds in what has come: it answers how
    /// long the piece is, or none if more is to come. None after `wait`.
    pub(crate) fn piece(
        &mut self,
        wait: Duration,
        whole: impl Fn(&[u8]) -> Result<Option<usize>, String>,
    ) -> Result<Option<Vec<u8>>, String> {
        let until = Instant::now() + wait;
        loop {
            if let Some(n) = whole(self.has())? {
                if n > self.most {
                    return Err(format!("{} sent a message of {n} bytes", self.host));
                }
                if self.has().len() >= n {
                    return Ok(Some(self.take(n)));
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.more(left)?;
        }
    }

    pub(crate) fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let at = |e: std::io::Error| format!("{}: {e}", self.host);
        match &mut self.io {
            Io::Plain(s) => s.write_all(bytes).and_then(|_| s.flush()),
            Io::Tls(s) => s.write_all(bytes).and_then(|_| s.flush()),
        }
        .map_err(at)
    }
}

/// One message to send.
pub struct Out<'v> {
    /// The topic, the subject, or `exchange/routing.key`.
    pub to: &'v str,
    /// Which of a topic's parts: what has the same key stays in order.
    pub key: Option<&'v str>,
    /// The event's id: a broker that knows an id takes it once.
    pub id: &'v str,
    /// `content-type`, and `ce-` attributes where they go apart.
    pub headers: &'v [(String, String)],
    pub body: &'v [u8],
}

impl<'v> Out<'v> {
    /// A header that the protocol has a place of its own for: which it is,
    /// and what it says, if that `fits` there.
    fn own(&self, name: &str, fits: impl Fn(&str) -> bool) -> Option<(usize, &'v str)> {
        let named = |(k, _): &(String, String)| k.eq_ignore_ascii_case(name);
        let at = self.headers.iter().position(named)?;
        let v = self.headers[at].1.as_str();
        (!v.is_empty() && fits(v)).then_some((at, v))
    }
}

/// Why a message was not taken.
#[derive(Debug)]
pub enum Not {
    /// It never will be: the next one goes.
    Refused(String),
    /// It is sent again.
    Yet(String),
}

/// What sends.
pub trait Sender: Send {
    /// Sends one message, and answers once the broker says it has it.
    fn send(&mut self, m: &Out) -> Result<(), Not>;
}

/// One message that came.
#[derive(Debug, Clone, PartialEq)]
pub struct Came {
    /// Where it was sent: the topic, the subject, the routing key.
    pub topic: String,
    /// Of Kafka: what it was sent with, that keeps those alike in order.
    pub key: Option<String>,
    /// Which of the places heard it came for, where the broker says so.
    pub by: Option<usize>,
    /// What the broker knows it by, the same when it is given again. Not
    /// every broker has one.
    pub id: Option<String>,
    /// In small letters, and an event's attributes as `ce-…`.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    /// What the broker is told it by.
    pub mark: Mark,
}

/// How a message is named to the broker it came from.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// None is asked for.
    None,
    Number(u64),
    Text(String),
    /// A part of a Kafka topic, and how far in it.
    Place(String, i32, i64),
}

/// What hears.
pub trait Hearer: Send {
    /// The next message, or none after this long.
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String>;
    /// It is dealt with, and is not to be given again.
    fn took(&mut self, m: &Mark) -> Result<(), String>;
    /// It cannot be read, now or later. A broker that keeps such ones apart
    /// does.
    fn threw(&mut self, m: &Mark) -> Result<(), String> {
        self.took(m)
    }
    /// What is to be known of how it hears, said once.
    fn note(&self) -> Option<String> {
        None
    }
}

/// Who listens: what each broker knows them by.
pub struct Who {
    /// This server, and nobody else; the same after a restart.
    pub own: String,
    /// What several servers share the messages under, where the program names
    /// it (`group:`).
    pub group: Option<String>,
    /// Where it writes down how far it heard, of a broker that does not know.
    pub keeps: Option<std::path::PathBuf>,
}

impl Who {
    /// What the broker keeps their place under.
    pub(crate) fn name(&self) -> &str {
        self.group.as_deref().unwrap_or(&self.own)
    }
}

pub fn sender(a: &Address, who: &Who) -> Result<Box<dyn Sender>, String> {
    Ok(match a.kind {
        Kind::Mqtt | Kind::Mqtt5 => Box::new(mqtt::Sending::open(a, who)?),
        Kind::Amqp => Box::new(amqp::Sending::open(a)?),
        Kind::Amqp1 => Box::new(amqp1::Sending::open(a, who)?),
        Kind::Nats => Box::new(nats::Sending::open(a)?),
        Kind::Kafka => Box::new(kafka::Sending::open(a)?),
        Kind::Redis | Kind::RedisChannel => Box::new(redis::Sending::open(a)?),
        Kind::Sqs | Kind::Sns => Box::new(aws::Sending::open(a)?),
        Kind::PubSub => Box::new(pubsub::Sending::open(a)?),
        Kind::Ws => Box::new(ws::Sending::open(a)?),
        Kind::Stomp => Box::new(stomp::Sending::open(a)?),
        Kind::Pulsar => Box::new(pulsar::Sending::open(a)?),
        Kind::Mercure => Box::new(mercure::Sending::open(a)?),
        Kind::AnypointMq => Box::new(anypoint::Sending::open(a)?),
    })
}

pub fn hearer(a: &Address, topics: &[String], who: &Who) -> Result<Box<dyn Hearer>, String> {
    Ok(match a.kind {
        Kind::Mqtt | Kind::Mqtt5 => Box::new(mqtt::Hearing::open(a, topics, who)?),
        Kind::Amqp => Box::new(amqp::Hearing::open(a, topics, who)?),
        Kind::Amqp1 => Box::new(amqp1::Hearing::open(a, topics, who)?),
        Kind::Nats => Box::new(nats::Hearing::open(a, topics, who)?),
        Kind::Kafka => Box::new(kafka::Hearing::open(a, topics, who)?),
        Kind::Redis => Box::new(redis::Hearing::open(a, topics, who)?),
        Kind::RedisChannel => Box::new(redis::Listening::open(a, topics)?),
        Kind::Sqs | Kind::Sns => Box::new(aws::Hearing::open(a, topics, who)?),
        Kind::PubSub => Box::new(pubsub::Hearing::open(a, topics, who)?),
        Kind::Ws => Box::new(ws::Hearing::open(a, topics)?),
        Kind::Stomp => Box::new(stomp::Hearing::open(a, topics, who)?),
        Kind::Pulsar => Box::new(pulsar::Hearing::open(a, topics, who)?),
        Kind::Mercure => Box::new(mercure::Hearing::open(a, topics, who)?),
        Kind::AnypointMq => Box::new(anypoint::Hearing::open(a, topics, who)?),
    })
}

/// The name of an attribute or a header as it is read here: small letters,
/// and what the bindings of CloudEvents put before an attribute as `ce-`.
pub(crate) fn header_name(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    for before in ["cloudevents:", "cloudevents_", "ce_"] {
        if let Some(rest) = n.strip_prefix(before) {
            return format!("ce-{rest}");
        }
    }
    n
}

/// What is wrong with a part of a place that the value of a signal fills in:
/// it is one word there, not a way to another place.
pub fn bad_part(kind: Kind, part: &str) -> Option<String> {
    if part.is_empty() {
        return Some("is empty".into());
    }
    let ends: &[char] = match kind {
        Kind::Mqtt | Kind::Mqtt5 => &['/', '+', '#'],
        Kind::Nats => &['.', '*', '>'],
        Kind::Amqp => &['.', '*', '#', '/'],
        Kind::Amqp1 | Kind::Stomp => &['.', '*', '#', '>', '/', ':'],
        Kind::Pulsar => &['/', ':'],
        Kind::Kafka | Kind::Sqs | Kind::Sns | Kind::PubSub | Kind::AnypointMq => &['/'],
        // (A topic there is most often an address.)
        Kind::Mercure => &['/', '?', '#', '%', ':'],
        Kind::Redis | Kind::RedisChannel => &[':'],
        // (It is written as a part of an address is.)
        Kind::Ws => &[],
    };
    let bad = |c: &char| c.is_control() || c.is_whitespace() || ends.contains(c);
    let c = part.chars().find(bad)?;
    Some(format!("holds {c:?}, which is not of one word there"))
}

/// Whether a message sent to `topic` is heard at `filter`, as this broker
/// reads one.
pub fn fits(kind: Kind, filter: &str, topic: &str) -> bool {
    match kind {
        Kind::Mqtt | Kind::Mqtt5 => mqtt::fits(filter, topic),
        Kind::Nats => crate::transport::subject_matches(filter, topic),
        Kind::Amqp => amqp::fits(filter, topic),
        Kind::Stomp => stomp::fits(filter, topic),
        Kind::Kafka
        | Kind::Redis
        | Kind::Sqs
        | Kind::Sns
        | Kind::Amqp1
        | Kind::Ws
        | Kind::Pulsar
        | Kind::Mercure
        | Kind::AnypointMq => filter == topic,
        Kind::PubSub => filter.split('/').next() == Some(topic),
        Kind::RedisChannel => redis::fits(filter, topic),
    }
}

/// The same where it is not known which broker it will be: the address is a
/// variable of the server.
pub fn may_fit(kind: Option<Kind>, filter: &str, topic: &str) -> bool {
    match kind {
        Some(k) => fits(k, filter, topic),
        None => ALL.iter().any(|k| fits(*k, filter, topic)),
    }
}

const ALL: [Kind; 16] = [
    Kind::Mqtt,
    Kind::Mqtt5,
    Kind::Amqp,
    Kind::Amqp1,
    Kind::Nats,
    Kind::Kafka,
    Kind::Redis,
    Kind::RedisChannel,
    Kind::Sqs,
    Kind::Sns,
    Kind::PubSub,
    Kind::Ws,
    Kind::Stomp,
    Kind::Pulsar,
    Kind::Mercure,
    Kind::AnypointMq,
];

/// What is wrong with the name of a place to send to, or to hear at.
pub fn bad_place(kind: Kind, place: &str, hears: bool) -> Option<String> {
    let of = kind.name();
    if place.is_empty() {
        return Some(format!("it names no {}", kind.place()));
    }
    if place.chars().any(char::is_control) {
        return Some("it holds a character that is not seen".into());
    }
    match kind {
        Kind::Mqtt | Kind::Mqtt5 if !hears && place.contains(['+', '#']) => Some(format!(
            "`+` and `#` are for who hears: a message goes to one {of} topic"
        )),
        Kind::Mqtt | Kind::Mqtt5 if hears => mqtt::bad_filter(place),
        Kind::Nats if place.contains(char::is_whitespace) => {
            Some(format!("a {of} subject has no spaces"))
        }
        Kind::Nats if place.split('.').any(str::is_empty) => {
            Some("a subject is words with a point between: `orders.placed`".into())
        }
        Kind::Nats if !hears && place.split('.').any(|w| matches!(w, "*" | ">")) => Some(format!(
            "`*` and `>` are for who hears: a message goes to one {of} subject"
        )),
        Kind::Kafka
            if place.len() > 249
                || matches!(place, "." | "..")
                || !place
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) =>
        {
            Some("a Kafka topic is letters, digits, `.`, `_` and `-`".into())
        }
        Kind::Ws => ws::bad_path(place),
        Kind::Amqp1 => amqp1::bad_address(place, hears),
        Kind::Stomp => stomp::bad_place(place, hears),
        Kind::Pulsar => pulsar::bad_place(place),
        Kind::Mercure => mercure::bad_place(place),
        Kind::AnypointMq if place.contains(['/', '?', '#']) || place.len() > 127 => {
            Some("a queue there is one name, of at most 127 characters".into())
        }
        Kind::Sqs | Kind::Sns | Kind::PubSub => cloud::bad_name(kind, place, hears),
        Kind::Amqp if place.len() > 400 => Some("it is too long".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_no_status() {
        let of =
            |host: &str, status: &str| kept_out(&format!("{host}: {NOT_IN} (HTTP/1.1 {status})"));
        assert!(of("127.0.0.1:46403", "401 Unauthorized"));
        assert!(of("m403.example:443", "401 Unauthorized"));
        assert!(!of("127.0.0.1:443", "403 Forbidden"));
        assert!(!kept_out("127.0.0.1:443: it is away"));
    }

    #[test]
    fn an_address_is_read() {
        let a = Address::read("amqps://ana:s%40cret@mq.example/shop?x=1", None).unwrap();
        assert_eq!((a.kind, a.tls), (Kind::Amqp, true));
        assert_eq!(a.hosts, ["mq.example:5671"]);
        assert_eq!(a.path, "shop");
        assert_eq!(a.user.as_deref(), Some("ana"));
        assert_eq!(a.password.as_deref(), Some("s@cret"));
        let a = Address::read("kafka://a:1,b,[::1]:9", Some("u:p:q")).unwrap();
        assert_eq!(a.hosts, ["a:1", "b:9092", "[::1]:9"]);
        assert_eq!(a.password.as_deref(), Some("p:q"));
        let a = Address::read("mqtt://tills@h", Some("word")).unwrap();
        assert_eq!(a.user.as_deref(), Some("tills"));
        assert_eq!(a.password.as_deref(), Some("word"));
        assert!(Address::read("https://x", None).is_err());
        assert!(Address::read("mqtt://", None).is_err());
        assert!(Address::read("mqtt://h:port", None).is_err());
    }

    #[test]
    fn a_password_is_not_sent_in_clear_text_to_another_machine() {
        let a = Address::read("mqtt://ana:s3cret@broker.example", None).unwrap();
        let m = a.clear("broker.example:1883").unwrap_err();
        assert!(m.contains("mqtts://") && !m.contains("s3cret"), "{m}");
        assert!(a.clear("127.0.0.1:1883").is_ok());
        let a = Address::read("mqtt://broker.example", None).unwrap();
        assert!(a.clear("broker.example:1883").is_ok());
    }

    #[test]
    fn a_place_is_held_to_what_the_broker_takes() {
        assert!(bad_place(Kind::Mqtt, "a/+", false).is_some());
        assert!(bad_place(Kind::Mqtt, "a/+", true).is_none());
        assert!(bad_place(Kind::Mqtt, "a/#/b", true).is_some());
        assert!(bad_place(Kind::Nats, "a..b", false).is_some());
        assert!(bad_place(Kind::Nats, "a.>", true).is_none());
        assert!(bad_place(Kind::Kafka, "a/b", false).is_some());
        assert!(bad_place(Kind::Kafka, "a.b-c_d", true).is_none());
    }
}
