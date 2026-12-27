//! Kafka, and what speaks as it does (Redpanda, Event Hubs, MSK): a message
//! goes to a topic, in the part its key names, once every copy of it is
//! written; a group hears a topic, its parts shared among the servers of the
//! group, from the place it has said it came to.
//!
//! The versions asked for are those that Kafka has from 1.0 to 4.x.

use super::kafka_wire::{batch, part_of, records, Get, Put, Scram};
use super::{header_name, Address, Came, Hearer, Line, Mark, Not, Out, Sender, Who, ANSWER, MOST};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PRODUCE: (i16, i16) = (0, 3);
const FETCH: i16 = 1;
const LIST_OFFSETS: (i16, i16) = (2, 1);
const METADATA: (i16, i16) = (3, 4);
const OFFSET_COMMIT: (i16, i16) = (8, 2);
const OFFSET_FETCH: (i16, i16) = (9, 2);
const FIND_COORDINATOR: (i16, i16) = (10, 1);
const JOIN_GROUP: (i16, i16) = (11, 2);
const HEARTBEAT: (i16, i16) = (12, 1);
const LEAVE_GROUP: (i16, i16) = (13, 1);
const SYNC_GROUP: (i16, i16) = (14, 1);
const HANDSHAKE: (i16, i16) = (17, 1);
const API_VERSIONS: (i16, i16) = (18, 0);
const AUTHENTICATE: (i16, i16) = (36, 0);

const SESSION: Duration = Duration::from_secs(30);
const BEAT: Duration = Duration::from_secs(3);
const REBALANCE: Duration = Duration::from_secs(60);
/// How often what is new of the topics is asked for (parts added to one).
const LOOK: Duration = Duration::from_secs(300);

/// What a number means, where who runs the server can do something about it.
fn said(code: i16) -> String {
    let what = match code {
        3 => "there is no such topic",
        5 | 6 | 13 | 14 | 15 | 16 => "the broker is changing over",
        7 | 19 | 20 => "too few copies of it could be written",
        10 | 18 => "the message is larger than the topic takes",
        17 => "a topic cannot have that name",
        22 | 25 | 27 => "the group is sharing out the topic anew",
        29 => "this program may not use the topic",
        30 => "this program may not use the group",
        31 => "this program may not do that",
        33 => "it does not take that way of signing in",
        35 => "it is too old, or too new",
        36 => "it is not signed in",
        58 => "it does not let this program in (its user, or its password)",
        74 | 75 => "the broker is changing over",
        76 => "a message is pressed in a way this broker cannot give",
        87 => "it does not take the message",
        _ => return format!("Kafka's error {code}"),
    };
    format!("{what} (Kafka's error {code})")
}

/// One broker of the cluster.
struct Broker {
    line: Line,
    next: i32,
    /// The newest form of `fetch` that both know.
    fetch: i16,
}

impl Broker {
    fn open(a: &Address, host: &str) -> Result<Broker, String> {
        // The best way it takes; one it does not take closes the connection,
        // and it says which it does.
        let mut ways =
            match (&a.user, &a.password) {
                _ if a.token.is_some() => vec!["OAUTHBEARER"],
                (None, None) => vec![],
                (Some(_), Some(_)) => vec!["SCRAM-SHA-512", "SCRAM-SHA-256", "PLAIN"],
                _ => return Err(
                    "a user and a password are needed: `user:password`, in the variable of `key:`"
                        .into(),
                ),
            };
        let mut refused = None;
        loop {
            let mut line = a.connect_to(host)?;
            line.most = 8 * MOST;
            let mut b = Broker {
                line,
                next: 0,
                fetch: 4,
            };
            if let Some(way) = ways.first().copied() {
                let got = b.call(HANDSHAKE, Put::default().text(way))?;
                let mut g = Get::of(&got);
                let code = g.i16()?;
                if code == 33 {
                    let theirs = g.all(|g| g.text())?;
                    ways.remove(0);
                    ways.retain(|w| theirs.iter().any(|t| t == w));
                    if ways.is_empty() {
                        if let Some(m) = refused {
                            return Err(m);
                        }
                        let by = match a.token {
                            Some(_) => "a token (`OAUTHBEARER`)",
                            None => "a password",
                        };
                        return Err(format!(
                            "{host}: it lets nobody in by {by} (it takes {})",
                            theirs.join(", ")
                        ));
                    }
                    continue;
                }
                if code != 0 {
                    return Err(format!("{host}: {}", said(code)));
                }
                if let Err(m) = b.sign_in(a, way) {
                    // A user may be known to one way and not to another.
                    ways.remove(0);
                    if ways.is_empty() || !m.contains("(Kafka's error 58)") {
                        return Err(refused.unwrap_or(m));
                    }
                    refused.get_or_insert(m);
                    continue;
                }
            }
            let got = b.call(API_VERSIONS, Put::default()).map_err(|m| {
                match m.contains("closed the connection") && a.password.is_none() {
                    true => {
                        format!("{m} at once: does it want TLS (`kafkas://`), or a user (`key:`)?")
                    }
                    false => m,
                }
            })?;
            let mut g = Get::of(&got);
            g.i16()?;
            let all = g.all(|g| Ok((g.i16()?, g.i16()?, g.i16()?)))?;
            if let Some((_, _, most)) = all.iter().find(|v| v.0 == FETCH) {
                b.fetch = if *most >= 10 { 10 } else { 4 };
            }
            return Ok(b);
        }
    }

    fn sign_in(&mut self, a: &Address, way: &str) -> Result<(), String> {
        let user = a.user.as_deref().unwrap_or("");
        let password = a.password.as_deref().unwrap_or("");
        let say = |b: &mut Broker, bytes: &[u8]| -> Result<Vec<u8>, String> {
            let got = b.call(AUTHENTICATE, Put::default().bytes(bytes))?;
            let mut g = Get::of(&got);
            let (code, why) = (g.i16()?, g.text()?);
            if code != 0 {
                let why = if why.is_empty() {
                    String::new()
                } else {
                    format!(": {why}")
                };
                return Err(format!("{}: {}{why}", b.line.host, said(code)));
            }
            Ok(g.bytes()?.to_vec())
        };
        if way == "OAUTHBEARER" {
            a.clear(&self.line.host)?;
            let got = say(
                self,
                format!("n,,\x01auth=Bearer {password}\x01\x01").as_bytes(),
            )?;
            if got.is_empty() {
                return Ok(());
            }
            // (It says why, and is to be told that this was read before it
            // says no.)
            let _ = say(self, b"\x01");
            let v: serde_json::Value = serde_json::from_slice(&got).unwrap_or_default();
            let why = v["status"].as_str().unwrap_or("its token");
            return Err(format!("{}: {}: {why}", self.line.host, super::NOT_IN));
        }
        if way == "PLAIN" {
            a.clear(&self.line.host)?;
            return say(self, format!("\0{user}\0{password}").as_bytes()).map(|_| ());
        }
        let mut nonce = [0u8; 18];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce)
            .map_err(|_| "no random numbers here")?;
        let nonce = crate::natsauth::base64url(&nonce);
        let mut s = Scram::new(way.ends_with("512"), user, password, &nonce);
        let got = say(self, s.first().as_bytes())?;
        let last = s
            .last(&String::from_utf8_lossy(&got))
            .map_err(|m| format!("{}: {m}", self.line.host))?;
        let got = say(self, last.as_bytes())?;
        s.check(&String::from_utf8_lossy(&got))
            .map_err(|m| format!("{}: {m}", self.line.host))
    }

    fn call(&mut self, api: (i16, i16), body: Put) -> Result<Vec<u8>, String> {
        self.call_for(api, body, ANSWER)
    }

    fn call_for(&mut self, api: (i16, i16), body: Put, wait: Duration) -> Result<Vec<u8>, String> {
        self.next = self.next.wrapping_add(1);
        let head = Put::default()
            .i16(api.0)
            .i16(api.1)
            .i32(self.next)
            .text("leash");
        let all = Put::default().i32((head.0.len() + body.0.len()) as i32);
        self.line.send(&[all.0, head.0, body.0].concat())?;
        let whole = |b: &[u8]| match b.get(..4) {
            None => Ok(None),
            Some(n) => match i32::from_be_bytes(n.try_into().expect("four")) {
                n if n >= 4 => Ok(Some(4 + n as usize)),
                _ => Err("this does not speak as Kafka does".to_string()),
            },
        };
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some(p) = self.line.piece(left, whole)? else {
                return Err(format!("{}: no answer", self.line.host));
            };
            // One that was given up before may come late.
            if p[4..8] == self.next.to_be_bytes() {
                return Ok(p[8..].to_vec());
            }
        }
    }
}

/// The cluster: which broker leads which part of a topic.
struct Cluster {
    a: Address,
    hosts: BTreeMap<i32, String>,
    open: HashMap<i32, Broker>,
    /// Of each topic, who leads its parts.
    topics: BTreeMap<String, Vec<i32>>,
}

impl Cluster {
    fn open(a: &Address) -> Result<Cluster, String> {
        Ok(Cluster {
            a: a.clone(),
            hosts: BTreeMap::new(),
            open: HashMap::new(),
            topics: BTreeMap::new(),
        })
    }

    /// Any broker: one that is open, or the first that answers.
    fn any(&mut self) -> Result<&mut Broker, String> {
        let at = match self.open.keys().next() {
            Some(id) => *id,
            None => {
                let named = self.a.hosts.iter().chain(self.hosts.values());
                let mut why = vec![];
                let mut got = None;
                for h in named {
                    match Broker::open(&self.a, h) {
                        Ok(b) => {
                            got = Some(b);
                            break;
                        }
                        Err(m) if !why.contains(&m) => why.push(m),
                        Err(_) => {}
                    }
                }
                // (Not known yet by its number.)
                self.open.insert(-1, got.ok_or_else(|| why.join("; "))?);
                -1
            }
        };
        Ok(self.open.get_mut(&at).expect("it is open"))
    }

    fn to(&mut self, id: i32) -> Result<&mut Broker, String> {
        if !self.open.contains_key(&id) {
            let host = self.hosts.get(&id).ok_or("a broker that nobody knows")?;
            let b = Broker::open(&self.a, host)?;
            self.open.insert(id, b);
        }
        Ok(self.open.get_mut(&id).expect("it is open"))
    }

    /// Asks one broker, and forgets the connection if it breaks.
    fn ask(
        &mut self,
        id: Option<i32>,
        api: (i16, i16),
        body: Put,
        wait: Duration,
    ) -> Result<Vec<u8>, String> {
        let (at, b) = match id {
            Some(id) => (id, self.to(id)?),
            None => {
                self.any()?;
                let at = *self.open.keys().next().expect("one is open");
                (at, self.open.get_mut(&at).expect("it is open"))
            }
        };
        let got = b.call_for(api, body, wait);
        if got.is_err() {
            self.open.remove(&at);
        }
        got
    }

    /// Reads what the topics are now. A topic that is not there is an error,
    /// unless the broker makes it (`make`).
    fn look(&mut self, topics: &[String], make: bool) -> Result<(), (i16, String)> {
        let or = |m: String| (0, m);
        let body = Put::default()
            .all(topics, |p, t| p.text(t))
            .i8(i8::from(make));
        let got = self.ask(None, METADATA, body, ANSWER).map_err(or)?;
        let read = || -> Result<_, String> {
            let mut g = Get::of(&got);
            g.i32()?;
            let hosts = g.all(|g| {
                let (id, host, port) = (g.i32()?, g.text()?, g.i32()?);
                g.text()?;
                let host = if host.contains(':') {
                    format!("[{host}]")
                } else {
                    host
                };
                Ok((id, format!("{host}:{port}")))
            })?;
            g.text()?;
            g.i32()?;
            let topics = g.all(|g| {
                let (code, name) = (g.i16()?, g.text()?);
                g.i8()?;
                let parts = g.all(|g| {
                    g.i16()?;
                    let (i, leads) = (g.i32()?, g.i32()?);
                    g.all(|g| g.i32())?;
                    g.all(|g| g.i32())?;
                    Ok((i, leads))
                })?;
                Ok((code, name, parts))
            })?;
            Ok((hosts, topics))
        };
        let (hosts, topics) = read().map_err(or)?;
        self.hosts = hosts.into_iter().collect();
        for (code, name, mut parts) in topics {
            if code != 0 {
                return Err((code, format!("\"{name}\": {}", said(code))));
            }
            parts.sort();
            self.topics
                .insert(name, parts.into_iter().map(|p| p.1).collect());
        }
        Ok(())
    }
}

/// The topics that a group listened for before they were there.
static MISSED: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

pub struct Sending {
    c: Cluster,
    turn: usize,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        let mut c = Cluster::open(a)?;
        c.any()?;
        Ok(Sending { c, turn: 0 })
    }

    fn known(&mut self, topic: &str) -> Result<usize, Not> {
        if let Some(p) = self.c.topics.get(topic).filter(|p| !p.is_empty()) {
            return Ok(p.len());
        }
        let until = Instant::now() + ANSWER;
        loop {
            match self.c.look(&[topic.to_string()], true) {
                Ok(()) => return Ok(self.c.topics[topic].len().max(1)),
                Err((17, m)) => return Err(Not::Refused(m)),
                // It is being made.
                Err((3 | 5, m)) if Instant::now() >= until => return Err(Not::Yet(m)),
                Err((3 | 5, _)) => std::thread::sleep(Duration::from_millis(300)),
                Err((_, m)) => return Err(Not::Yet(m)),
            }
        }
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let mut again = true;
        loop {
            let parts = self.known(m.to)?;
            let part = match m.key {
                Some(k) => part_of(k.as_bytes(), parts),
                None => {
                    self.turn = self.turn.wrapping_add(1);
                    self.turn % parts
                }
            };
            let leads = self.c.topics[m.to][part];
            let headers: Vec<(String, String)> = (m.headers.iter())
                .map(|(k, v)| match k.strip_prefix("ce-") {
                    Some(rest) => (format!("ce_{rest}"), v.clone()),
                    None => (k.clone(), v.clone()),
                })
                .collect();
            let now = crate::inbox::now_ms() as i64;
            let one = batch(m.key, m.body, &headers, now);
            // (Every copy that keeps up is to have it.)
            let body = Put::default()
                .i16(-1)
                .i16(-1)
                .i32(ANSWER.as_millis() as i32 / 2)
                .i32(1)
                .text(m.to)
                .i32(1)
                .i32(part as i32)
                .bytes(&one);
            let got = self
                .c
                .ask(Some(leads), PRODUCE, body, ANSWER)
                .and_then(|got| {
                    let mut g = Get::of(&got);
                    let all = g.all(|g| {
                        g.text()?;
                        g.all(|g| {
                            g.i32()?;
                            let code = g.i16()?;
                            g.i64()?;
                            g.i64()?;
                            Ok(code)
                        })
                    })?;
                    Ok(all.concat().first().copied().unwrap_or(-1))
                });
            let why = match got {
                Ok(0) => return Ok(()),
                Ok(code) => {
                    let why = format!("\"{}\": {}", m.to, said(code));
                    if matches!(code, 10 | 17 | 18 | 87) {
                        return Err(Not::Refused(why));
                    }
                    why
                }
                Err(m) => m,
            };
            // Another broker leads it now, perhaps.
            self.c.topics.remove(m.to);
            if !std::mem::take(&mut again) {
                return Err(Not::Yet(why));
            }
        }
    }
}

type Part = (String, i32);

pub struct Hearing {
    c: Cluster,
    topics: Vec<String>,
    group: String,
    member: String,
    generation: i32,
    coordinator: i32,
    beat: Instant,
    looked: Instant,
    /// The parts this one has: the offset to fetch next.
    at: BTreeMap<Part, i64>,
    held: VecDeque<Came>,
    /// What is dealt with and not said yet.
    done: BTreeMap<Part, i64>,
    since: Instant,
}

/// Why something with the group did not go: to join anew, or for good.
enum Off {
    Join,
    Bad(String),
}

impl From<String> for Off {
    fn from(m: String) -> Off {
        Off::Bad(m)
    }
}

fn group_code(code: i16) -> Result<(), Off> {
    match code {
        0 => Ok(()),
        // Who coordinates it changed, or who is in it.
        14 | 15 | 16 | 22 | 25 | 27 => Err(Off::Join),
        n => Err(Off::Bad(said(n))),
    }
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let mut topics = topics.to_vec();
        topics.sort();
        topics.dedup();
        let mut h = Hearing {
            c: Cluster::open(a)?,
            topics,
            group: who.name().to_string(),
            member: String::new(),
            generation: -1,
            coordinator: -1,
            beat: Instant::now(),
            looked: Instant::now(),
            at: BTreeMap::new(),
            held: VecDeque::new(),
            done: BTreeMap::new(),
            since: Instant::now(),
        };
        h.join()?;
        Ok(h)
    }

    /// Who keeps the group's place.
    fn find(&mut self) -> Result<(), Off> {
        let body = Put::default().text(&self.group).i8(0);
        let got = self.c.ask(None, FIND_COORDINATOR, body, ANSWER)?;
        let mut g = Get::of(&got);
        g.i32()?;
        let code = g.i16()?;
        g.text()?;
        group_code(code)?;
        let (id, host, port) = (g.i32()?, g.text()?, g.i32()?);
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        self.c.hosts.insert(id, format!("{host}:{port}"));
        self.coordinator = id;
        Ok(())
    }

    fn join(&mut self) -> Result<(), String> {
        let until = Instant::now() + REBALANCE + ANSWER;
        self.held.clear();
        loop {
            match self.try_join() {
                Ok(()) => return Ok(()),
                Err(Off::Bad(m)) => return Err(m),
                Err(Off::Join) if Instant::now() > until => {
                    return Err(format!("the group {} does not settle", self.group))
                }
                Err(Off::Join) => std::thread::sleep(Duration::from_millis(300)),
            }
        }
    }

    fn try_join(&mut self) -> Result<(), Off> {
        self.at.clear();
        self.done.clear();
        self.look()?;
        self.looked = Instant::now();
        self.find()?;
        let mine = Put::default()
            .i16(0)
            .all(&self.topics, |p, t| p.text(t))
            .i32(-1);
        let body = Put::default()
            .text(&self.group)
            .i32(SESSION.as_millis() as i32)
            .i32(REBALANCE.as_millis() as i32)
            .text(&self.member)
            .text("consumer")
            .i32(1)
            .text("range")
            .bytes(&mine.0);
        let to = Some(self.coordinator);
        let got = self.c.ask(to, JOIN_GROUP, body, REBALANCE + ANSWER)?;
        let mut g = Get::of(&got);
        g.i32()?;
        let code = g.i16()?;
        if code == 25 {
            self.member.clear();
        }
        group_code(code)?;
        self.generation = g.i32()?;
        g.text()?;
        let leader = g.text()?;
        self.member = g.text()?;
        let members = g.all(|g| {
            let id = g.text()?;
            let mut m = Get::of(g.bytes()?);
            m.i16()?;
            Ok((id, m.all(|m| m.text())?))
        })?;
        let shares = if leader == self.member {
            self.share_out(members)?
        } else {
            vec![]
        };
        let body = Put::default()
            .text(&self.group)
            .i32(self.generation)
            .text(&self.member)
            .all(&shares, |p, (id, b)| p.text(id).bytes(b));
        let got = self.c.ask(to, SYNC_GROUP, body, REBALANCE + ANSWER)?;
        let mut g = Get::of(&got);
        g.i32()?;
        group_code(g.i16()?)?;
        let mine = g.bytes()?;
        self.beat = Instant::now();
        if mine.is_empty() {
            return Ok(());
        }
        let mut m = Get::of(mine);
        m.i16()?;
        let parts = m.all(|m| {
            let t = m.text()?;
            Ok((t, m.all(|m| m.i32())?))
        })?;
        self.places(parts)
    }

    /// Who hears which part: of each topic, each one of the group a stretch.
    fn share_out(
        &mut self,
        members: Vec<(String, Vec<String>)>,
    ) -> Result<Vec<(String, Vec<u8>)>, Off> {
        let mut all: Vec<String> = members.iter().flat_map(|m| m.1.clone()).collect();
        all.sort();
        all.dedup();
        self.c.look(&all, false).map_err(|(_, m)| m)?;
        let mut who: Vec<&(String, Vec<String>)> = members.iter().collect();
        who.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out: BTreeMap<&str, Vec<(String, Vec<i32>)>> = BTreeMap::new();
        for t in &all {
            let n = self.c.topics.get(t).map_or(0, Vec::len);
            let of: Vec<&str> = who
                .iter()
                .filter(|m| m.1.contains(t))
                .map(|m| m.0.as_str())
                .collect();
            for (i, id) in of.iter().enumerate() {
                let (each, more) = (n / of.len(), n % of.len());
                let from = each * i + i.min(more);
                let some: Vec<i32> = (from..from + each + usize::from(i < more))
                    .map(|p| p as i32)
                    .collect();
                if !some.is_empty() {
                    out.entry(id).or_default().push((t.clone(), some));
                }
            }
        }
        Ok(members
            .iter()
            .map(|(id, _)| {
                let parts = out.remove(id.as_str()).unwrap_or_default();
                let b = Put::default()
                    .i16(0)
                    .all(&parts, |p, (t, n)| p.text(t).all(n, |p, n| p.i32(*n)))
                    .i32(-1);
                (id.clone(), b.0)
            })
            .collect())
    }

    /// What the topics are now. One that is not there yet is remembered: all
    /// that will be in it came while it was listened for.
    fn look(&mut self) -> Result<(), Off> {
        for t in self.topics.clone() {
            let said = self.c.look(std::slice::from_ref(&t), false);
            if let Err((3, _)) = &said {
                let mut all = MISSED.lock().unwrap_or_else(|e| e.into_inner());
                all.insert((self.group.clone(), t));
            }
            said.map_err(|(code, m)| match code {
                5 => Off::Join,
                _ => Off::Bad(m),
            })?;
        }
        Ok(())
    }

    /// Where the group is in each part. In one it has never heard, it begins
    /// at the end, and says so, that a message sent from now on is not missed;
    /// in one of a topic that was not there when it began to listen, at the
    /// first.
    fn places(&mut self, parts: Vec<(String, Vec<i32>)>) -> Result<(), Off> {
        if parts.is_empty() {
            return Ok(());
        }
        let body = Put::default()
            .text(&self.group)
            .all(&parts, |p, (t, n)| p.text(t).all(n, |p, n| p.i32(*n)));
        let got = self
            .c
            .ask(Some(self.coordinator), OFFSET_FETCH, body, ANSWER)?;
        let mut g = Get::of(&got);
        let all = g.all(|g| {
            let t = g.text()?;
            g.all(|g| {
                let (p, at) = (g.i32()?, g.i64()?);
                g.text()?;
                Ok((t.clone(), p, at, g.i16()?))
            })
        })?;
        group_code(g.i16()?)?;
        for (t, p, at, code) in all.into_iter().flatten() {
            group_code(code)?;
            let at = if at < 0 {
                let whose = (self.group.clone(), t.clone());
                let all = MISSED.lock().unwrap_or_else(|e| e.into_inner());
                let which = if all.contains(&whose) { -2 } else { -1 };
                drop(all);
                let end = self.end(&t, p, which)?;
                self.done.insert((t.clone(), p), end);
                end
            } else {
                at
            };
            self.at.insert((t, p), at);
        }
        self.commit()
    }

    /// The first offset of a part (`-2`), or the one after its last (`-1`).
    fn end(&mut self, t: &str, p: i32, which: i64) -> Result<i64, Off> {
        let leads = self.leader(t, p)?;
        let body = Put::default()
            .i32(-1)
            .i32(1)
            .text(t)
            .i32(1)
            .i32(p)
            .i64(which);
        let got = self.c.ask(Some(leads), LIST_OFFSETS, body, ANSWER)?;
        let mut g = Get::of(&got);
        let all = g.all(|g| {
            g.text()?;
            g.all(|g| {
                g.i32()?;
                let code = g.i16()?;
                g.i64()?;
                Ok((code, g.i64()?))
            })
        })?;
        match all.concat().first() {
            Some((0, at)) => Ok(*at),
            Some((3 | 5 | 6, _)) | None => Err(Off::Join),
            Some((code, _)) => Err(Off::Bad(format!("\"{t}\": {}", said(*code)))),
        }
    }

    fn leader(&self, t: &str, p: i32) -> Result<i32, Off> {
        let id = self.c.topics.get(t).and_then(|l| l.get(p as usize));
        id.copied().filter(|i| *i >= 0).ok_or(Off::Join)
    }

    /// Says how far it has come.
    fn commit(&mut self) -> Result<(), Off> {
        self.since = Instant::now();
        if self.done.is_empty() {
            return Ok(());
        }
        let mut by: BTreeMap<String, Vec<(i32, i64)>> = BTreeMap::new();
        for ((t, p), at) in &self.done {
            by.entry(t.clone()).or_default().push((*p, *at));
        }
        let by: Vec<_> = by.into_iter().collect();
        let body = Put::default()
            .text(&self.group)
            .i32(self.generation)
            .text(&self.member)
            .i64(-1)
            .all(&by, |p, (t, all)| {
                p.text(t).all(all, |p, (n, at)| p.i32(*n).i64(*at).i16(-1))
            });
        let to = Some(self.coordinator);
        let got = self.c.ask(to, OFFSET_COMMIT, body, ANSWER)?;
        let mut g = Get::of(&got);
        let codes = g.all(|g| {
            g.text()?;
            g.all(|g| {
                g.i32()?;
                g.i16()
            })
        })?;
        for code in codes.concat() {
            group_code(code)?;
        }
        self.done.clear();
        Ok(())
    }

    /// Says that it is there, and looks at what has changed.
    fn stay(&mut self) -> Result<(), Off> {
        if self.beat.elapsed() < BEAT {
            return Ok(());
        }
        self.beat = Instant::now();
        let body = Put::default()
            .text(&self.group)
            .i32(self.generation)
            .text(&self.member);
        let to = Some(self.coordinator);
        let got = self.c.ask(to, HEARTBEAT, body, ANSWER)?;
        let mut g = Get::of(&got);
        g.i32()?;
        let code = g.i16()?;
        // What was dealt with is said before the parts are shared out anew.
        if code == 27 {
            let _ = self.commit();
        }
        group_code(code)?;
        if self.looked.elapsed() > LOOK {
            self.looked = Instant::now();
            let was: Vec<usize> = self.c.topics.values().map(Vec::len).collect();
            let topics: Vec<String> = self.c.topics.keys().cloned().collect();
            self.c.look(&topics, false).map_err(|(_, m)| m)?;
            if was != self.c.topics.values().map(Vec::len).collect::<Vec<_>>() {
                let _ = self.commit();
                return Err(Off::Join);
            }
        }
        Ok(())
    }

    /// Fetches from each broker that leads a part this one has.
    fn fetch(&mut self, wait: Duration) -> Result<(), Off> {
        let mut by: BTreeMap<i32, BTreeMap<String, Vec<(i32, i64)>>> = BTreeMap::new();
        for ((t, p), at) in &self.at {
            let leads = self.leader(t, *p)?;
            let one = by.entry(leads).or_default().entry(t.clone()).or_default();
            one.push((*p, *at));
        }
        if by.is_empty() {
            // Others of the group have every part.
            std::thread::sleep(wait);
            return Ok(());
        }
        let wait = wait / by.len() as u32;
        for (id, topics) in by {
            let topics: Vec<_> = topics.into_iter().collect();
            let new = self.c.to(id)?.fetch;
            let mut body = Put::default()
                .i32(-1)
                .i32(wait.as_millis() as i32)
                .i32(1)
                .i32(8 << 20)
                // (Nothing of a transaction that is not over.)
                .i8(1);
            if new >= 7 {
                body = body.i32(0).i32(-1);
            }
            body = body.all(&topics, |p, (t, parts)| {
                p.text(t).all(parts, |p, (n, at)| {
                    let p = p.i32(*n);
                    match new >= 9 {
                        true => p.i32(-1).i64(*at).i64(-1).i32(1 << 20),
                        false => p.i64(*at).i32(1 << 20),
                    }
                })
            });
            if new >= 7 {
                body = body.i32(0);
            }
            let got = self.c.ask(Some(id), (FETCH, new), body, wait + ANSWER)?;
            self.fetched(&got, new)?;
        }
        Ok(())
    }

    fn fetched(&mut self, got: &[u8], new: i16) -> Result<(), Off> {
        let mut g = Get::of(got);
        g.i32()?;
        if new >= 7 {
            let code = g.i16()?;
            g.i32()?;
            if code != 0 {
                return Err(Off::Bad(said(code)));
            }
        }
        struct Got<'b> {
            part: Part,
            code: i16,
            undone: Vec<(i64, i64)>,
            b: &'b [u8],
        }
        let all = g.all(|g| {
            let t = g.text()?;
            g.all(|g| {
                let (p, code) = (g.i32()?, g.i16()?);
                g.i64()?;
                g.i64()?;
                if new >= 5 {
                    g.i64()?;
                }
                let undone = g.all(|g| Ok((g.i64()?, g.i64()?)))?;
                Ok(Got {
                    part: (t.clone(), p),
                    code,
                    undone,
                    b: g.bytes()?,
                })
            })
        })?;
        for one in all.into_iter().flatten() {
            let (t, p) = &one.part;
            match one.code {
                0 => {}
                // What it was to hear next is gone: the topic keeps things for
                // so long, and it was away for longer.
                1 => {
                    let first = self.end(t, *p, -2)?;
                    let was = self.at.insert(one.part.clone(), first);
                    eprintln!(
                        "leash: Kafka: \"{t}\", part {p}: what stood from {} to {first} is kept no more and was not heard",
                        was.unwrap_or(0)
                    );
                    continue;
                }
                3 | 5 | 6 | 9 | 74 | 75 => {
                    let _ = self.commit();
                    return Err(Off::Join);
                }
                code => return Err(Off::Bad(format!("\"{t}\": {}", said(code)))),
            }
            let Some(from) = self.at.get(&one.part).copied() else {
                continue;
            };
            let (some, next) =
                records(one.b, from, &one.undone).map_err(|m| format!("\"{t}\", part {p}, {m}"))?;
            // Only what was taken back, or is of a transaction: gone past.
            if some.is_empty() && next > from {
                self.done.insert(one.part.clone(), next);
            }
            self.at.insert(one.part.clone(), next);
            for r in some {
                self.held.push_back(Came {
                    topic: t.clone(),
                    key: (r.key).map(|k| String::from_utf8_lossy(&k).into_owned()),
                    by: None,
                    // (The time as well: a topic made anew counts from nought.)
                    id: Some(format!("{t}/{p}/{}/{}", r.offset, r.at)),
                    headers: (r.headers.into_iter())
                        .map(|(k, v)| (header_name(&k), v))
                        .collect(),
                    body: r.value,
                    mark: Mark::Place(t.clone(), *p, r.offset),
                });
            }
        }
        Ok(())
    }

    fn step(&mut self, wait: Duration) -> Result<(), Off> {
        self.stay()?;
        if self.held.is_empty() {
            self.commit()?;
            self.fetch(wait.min(BEAT))?;
        } else if self.since.elapsed() > Duration::from_secs(1) {
            self.commit()?;
        }
        Ok(())
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        match self.step(wait) {
            Ok(()) => {}
            Err(Off::Join) => self.join()?,
            Err(Off::Bad(m)) => return Err(m),
        }
        Ok(self.held.pop_front())
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        if let Mark::Place(t, p, at) = m {
            self.done.insert((t.clone(), *p), at + 1);
        }
        Ok(())
    }
}

impl Drop for Hearing {
    /// It says how far it has come, and that it goes: the others of the group
    /// need not wait to see that it is away.
    fn drop(&mut self) {
        if self.generation < 0 || !self.c.open.contains_key(&self.coordinator) {
            return;
        }
        let _ = self.commit();
        let body = Put::default().text(&self.group).text(&self.member);
        let to = Some(self.coordinator);
        let _ = self.c.ask(to, LEAVE_GROUP, body, Duration::from_secs(2));
    }
}
