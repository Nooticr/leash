//! Apache Pulsar, over its own binary protocol.
//!
//! ```text
//! url: "pulsar://broker.example/tenant/namespace"      // public/default if unsaid
//! key: PULSAR_KEY               // a token, or user:password
//! ```
//!
//! A cluster has several brokers, and each topic, or each part of one, is
//! served by one of them: it is asked for, and asked for again when it moved.
//! What this program heard is kept under a subscription, so what is sent while
//! it is down comes when it is back.

use super::kafka_wire::{crc32c, lz4_block, snappy};
use super::{header_name, Address, Came, Hearer, Line, Mark, Not, Out, Sender, Who, ANSWER, MOST};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Read;
use std::time::{Duration, Instant};

/// How many messages a broker may give before one is asked for again.
const AHEAD: u64 = 32;
/// After how long without a word the broker is asked whether it is there, and
/// after how long more it is not.
const SILENT: Duration = Duration::from_secs(60);
/// How often it is asked whether a topic has more parts than before.
const LOOKS: Duration = Duration::from_secs(60);
/// The largest message a broker takes that does not say.
const LARGEST: usize = 5 * 1024 * 1024;

const CONNECT: u64 = 2;
const CONNECTED: u64 = 3;
const SUBSCRIBE: u64 = 4;
const PRODUCER: u64 = 5;
const SEND: u64 = 6;
const SEND_RECEIPT: u64 = 7;
const SEND_ERROR: u64 = 8;
const MESSAGE: u64 = 9;
const ACK: u64 = 10;
const FLOW: u64 = 11;
const SUCCESS: u64 = 13;
const ERROR: u64 = 14;
const CLOSE_PRODUCER: u64 = 15;
const CLOSE_CONSUMER: u64 = 16;
const PRODUCER_SUCCESS: u64 = 17;
const PING: u64 = 18;
const PONG: u64 = 19;
const PARTS: u64 = 21;
const PARTS_ANSWER: u64 = 22;
const LOOKUP: u64 = 23;
const LOOKUP_ANSWER: u64 = 24;

/// A message of Protocol Buffers, as it is written.
#[derive(Default)]
struct Put(Vec<u8>);

impl Put {
    fn varint(&mut self, mut n: u64) {
        while n > 0x7f {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }

    fn n(mut self, field: u64, n: u64) -> Put {
        self.varint(field << 3);
        self.varint(n);
        self
    }

    fn b(mut self, field: u64, b: impl AsRef<[u8]>) -> Put {
        self.varint(field << 3 | 2);
        self.varint(b.as_ref().len() as u64);
        self.0.extend_from_slice(b.as_ref());
        self
    }
}

enum Val<'b> {
    N(u64),
    B(&'b [u8]),
}

/// A message of Protocol Buffers, as it came.
struct Get<'b>(Vec<(u64, Val<'b>)>);

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for i in 0..10 {
        let (x, rest) = b.split_first()?;
        *b = rest;
        n |= u64::from(x & 0x7f) << (7 * i);
        if x & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

fn some<'b>(b: &mut &'b [u8], n: usize) -> Option<&'b [u8]> {
    let (one, rest) = (b.get(..n)?, &b[n..]);
    *b = rest;
    Some(one)
}

fn sized<'b>(b: &mut &'b [u8]) -> Option<&'b [u8]> {
    let n = u32::from_be_bytes(some(b, 4)?.try_into().ok()?);
    some(b, n as usize)
}

impl<'b> Get<'b> {
    fn of(mut b: &'b [u8]) -> Option<Get<'b>> {
        let mut all = vec![];
        while !b.is_empty() {
            let tag = varint(&mut b)?;
            let v = match tag & 7 {
                0 => Val::N(varint(&mut b)?),
                1 => Val::B(some(&mut b, 8)?),
                2 => {
                    let n = varint(&mut b)?;
                    Val::B(some(&mut b, usize::try_from(n).ok()?)?)
                }
                5 => Val::B(some(&mut b, 4)?),
                _ => return None,
            };
            all.push((tag >> 3, v));
        }
        Some(Get(all))
    }

    fn n(&self, field: u64) -> Option<u64> {
        self.0.iter().rev().find_map(|(f, v)| match v {
            Val::N(n) if *f == field => Some(*n),
            _ => None,
        })
    }

    fn b(&self, field: u64) -> Option<&'b [u8]> {
        self.all(field).last()
    }

    fn text(&self, field: u64) -> Option<String> {
        self.b(field)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    fn all(&self, field: u64) -> impl Iterator<Item = &'b [u8]> + '_ {
        self.0.iter().filter_map(move |(f, v)| match v {
            Val::B(b) if *f == field => Some(*b),
            _ => None,
        })
    }

    /// Numbers that are written several times, or together.
    fn numbers(&self, field: u64) -> Vec<u64> {
        let mut all = vec![];
        for (_, v) in self.0.iter().filter(|(f, _)| *f == field) {
            match v {
                Val::N(n) => all.push(*n),
                Val::B(b) => {
                    let mut b = *b;
                    while let Some(n) = varint(&mut b) {
                        all.push(n);
                    }
                }
            }
        }
        all
    }
}

/// One thing said over a connection: which, its own fields, and what stands
/// behind it.
struct Frame {
    word: u64,
    body: Vec<u8>,
    rest: Vec<u8>,
}

fn framed(word: u64, body: Put, rest: &[u8]) -> Vec<u8> {
    let whole = Put::default().n(1, word).b(word, body.0).0;
    let mut out = ((whole.len() + 4 + rest.len()) as u32)
        .to_be_bytes()
        .to_vec();
    out.extend((whole.len() as u32).to_be_bytes());
    out.extend(whole);
    out.extend_from_slice(rest);
    out
}

fn unframed(b: &[u8]) -> Option<Frame> {
    let mut b = b.get(4..)?;
    let whole = Get::of(sized(&mut b)?)?;
    let word = whole.n(1)?;
    Some(Frame {
        word,
        // (A ping has none.)
        body: whole.b(word).unwrap_or(&[]).to_vec(),
        rest: b.to_vec(),
    })
}

/// A connection to one broker.
struct Conn {
    line: Line,
    count: u64,
    held: VecDeque<Frame>,
    heard: Instant,
    asked: bool,
    /// How long a message may be.
    most: usize,
}

impl Conn {
    /// `behind`: the broker that is meant, where all go through one door.
    fn open(a: &Address, host: &str, behind: Option<&str>) -> Result<Conn, String> {
        let mut hello = Put::default().b(1, "leash").n(4, 19);
        let way = match (&a.token, &a.user, &a.password) {
            (Some(t), ..) => Some(("token", t.clone())),
            (_, Some(u), Some(p)) => Some(("basic", format!("{u}:{p}"))),
            (_, None, Some(p)) => Some(("token", p.clone())),
            (_, Some(_), None) => {
                return Err("a user with no password: write `user:password`, or a token, in the variable of `key:`".into())
            }
            _ => None,
        };
        if let Some((way, said)) = &way {
            hello = hello.b(3, said).b(5, way);
        }
        if let Some(b) = behind {
            hello = hello.b(6, b);
        }
        // (It marks each entry with when it had it, before the message.)
        hello = hello.b(10, Put::default().n(2, 1).0);
        let mut c = Conn {
            line: a.connect_to(host)?,
            count: 0,
            held: VecDeque::new(),
            heard: Instant::now(),
            asked: false,
            most: LARGEST,
        };
        c.say(CONNECT, hello, &[])?;
        match c.read(ANSWER)? {
            Some(f) if f.word == CONNECTED => {
                let got = c.fields(&f.body)?;
                if let Some(n) = got.n(3).filter(|n| *n > 0) {
                    c.most = n as usize;
                }
                c.line.most = (c.most + 1024 * 1024).max(LARGEST);
                Ok(c)
            }
            Some(f) if f.word == ERROR => Err(c.no(&f.body, 2, 3)),
            Some(f) => Err(c.of(&format!("it answers {} to a greeting", f.word))),
            None => Err(c.of("no answer")),
        }
    }

    fn of(&self, m: &str) -> String {
        format!("{}: {m}", self.line.host)
    }

    fn fields<'b>(&self, b: &'b [u8]) -> Result<Get<'b>, String> {
        Get::of(b).ok_or_else(|| self.of("this does not speak as Pulsar does"))
    }

    /// Why it refuses: the number of the reason, and its words.
    fn no(&self, body: &[u8], code: u64, words: u64) -> String {
        let Some(got) = Get::of(body) else {
            return self.of("it refuses, and does not say why");
        };
        let words = got.text(words).unwrap_or_default();
        let words = words.trim().lines().next().unwrap_or("").to_string();
        match got.n(code) {
            Some(3) => self.of(&format!("{}: {words}", super::NOT_IN)),
            Some(n) => self.of(&format!("{words} (Pulsar's error {n})")),
            None => self.of(&words),
        }
    }

    fn say(&mut self, word: u64, body: Put, rest: &[u8]) -> Result<(), String> {
        self.line.send(&framed(word, body, rest))
    }

    /// The next frame that is for the program.
    fn read(&mut self, wait: Duration) -> Result<Option<Frame>, String> {
        let whole = |b: &[u8]| {
            let Some(n) = b.get(..4) else { return Ok(None) };
            match u32::from_be_bytes(n.try_into().expect("four")) {
                n if (4..1 << 30).contains(&n) => Ok(Some(4 + n as usize)),
                _ => Err("this does not speak as Pulsar does".to_string()),
            }
        };
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some(p) = self.line.piece(left, whole)? else {
                let silent = self.heard.elapsed();
                if silent > SILENT * 2 {
                    return Err(self.of("it does not answer any more"));
                }
                if silent > SILENT && !std::mem::replace(&mut self.asked, true) {
                    self.say(PING, Put::default(), &[])?;
                }
                return Ok(None);
            };
            (self.heard, self.asked) = (Instant::now(), false);
            let f = unframed(&p).ok_or_else(|| self.of("this does not speak as Pulsar does"))?;
            match f.word {
                PING => self.say(PONG, Put::default(), &[])?,
                PONG => {}
                _ => return Ok(Some(f)),
            }
        }
    }

    fn next(&mut self, wait: Duration) -> Result<Option<Frame>, String> {
        match self.held.pop_front() {
            Some(f) => Ok(Some(f)),
            None => self.read(wait),
        }
    }

    /// Asks one thing, and waits for its answer. `answer`: which it is, and
    /// the field that holds the number of the question.
    fn call(
        &mut self,
        word: u64,
        body: impl FnOnce(u64) -> Put,
        answer: (u64, u64),
    ) -> Result<Vec<u8>, String> {
        self.count += 1;
        let n = self.count;
        self.say(word, body(n), &[])?;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some(f) = self.read(left)? else {
                return Err(self.of("no answer"));
            };
            let of = |field| Get::of(&f.body).and_then(|g| g.n(field)) == Some(n);
            if f.word == answer.0 && of(answer.1) {
                return Ok(f.body);
            }
            if f.word == ERROR && of(1) {
                return Err(self.no(&f.body, 2, 3));
            }
            self.held.push_back(f);
        }
    }
}

/// The brokers there are, each spoken to once.
struct Cluster {
    a: Address,
    /// The one that is asked where a topic is.
    first: String,
    open: BTreeMap<String, Conn>,
}

/// `host:port` of an address a broker says.
fn host_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let rest = rest.split('/').next()?;
    let host = rest.split(',').next().filter(|h| !h.is_empty())?;
    let after = host.rsplit(']').next().unwrap_or(host);
    Some(match after.contains(':') {
        true => host.to_string(),
        false if scheme == "pulsar+ssl" => format!("{host}:6651"),
        false => format!("{host}:6650"),
    })
}

impl Cluster {
    fn new(a: &Address) -> Result<Cluster, String> {
        let mut said = vec![];
        for h in &a.hosts {
            match Conn::open(a, h, None) {
                Ok(c) => {
                    return Ok(Cluster {
                        a: a.clone(),
                        first: h.clone(),
                        open: BTreeMap::from([(h.clone(), c)]),
                    })
                }
                Err(m) => said.push(m),
            }
        }
        Err(said.join("; "))
    }

    fn at(&mut self, key: &str) -> Result<&mut Conn, String> {
        if !self.open.contains_key(key) {
            // (Through a door: the broker that is meant stands behind it.)
            let (host, behind) = match key.split_once('|') {
                Some((h, b)) => (h, Some(b)),
                None => (key, None),
            };
            let c = Conn::open(&self.a, host, behind)?;
            self.open.insert(key.to_string(), c);
        }
        Ok(self.open.get_mut(key).expect("it is open"))
    }

    /// How many parts a topic has: none, for one that is whole.
    fn parts(&mut self, topic: &str) -> Result<u64, String> {
        let first = self.first.clone();
        let c = self.at(&first)?;
        let ask = |n| Put::default().b(1, topic).n(2, n);
        let got = c.call(PARTS, ask, (PARTS_ANSWER, 2))?;
        let g = c.fields(&got)?;
        match g.n(3) {
            Some(1) => Err(c.no(&got, 4, 5)),
            _ => Ok(g.n(1).unwrap_or(0)),
        }
    }

    /// Which connection serves a topic.
    fn find(&mut self, topic: &str) -> Result<String, String> {
        let (mut key, mut sure) = (self.first.clone(), 0);
        for _ in 0..20 {
            let tls = self.a.tls;
            let first = self.first.clone();
            let c = self.at(&key)?;
            let ask = |n| Put::default().b(1, topic).n(2, n).n(3, sure);
            let got = c.call(LOOKUP, ask, (LOOKUP_ANSWER, 4))?;
            let g = c.fields(&got)?;
            let way = g.n(3);
            if way == Some(2) {
                return Err(c.no(&got, 6, 7));
            }
            let url = g.text(if tls { 2 } else { 1 }).filter(|u| !u.is_empty());
            let next = match (url, tls) {
                (Some(u), _) => host_of(&u).ok_or_else(|| c.of("it names no broker"))?,
                (None, true) => return Err(c.of("the broker of this topic takes no TLS")),
                (None, false) => {
                    return Err(
                        c.of("the broker of this topic takes TLS alone: use `pulsar+ssl://`")
                    )
                }
            };
            let next = match g.n(8) == Some(1) && next != first {
                true => format!("{first}|{next}"),
                false => next,
            };
            if way == Some(1) {
                return Ok(next);
            }
            (key, sure) = (next, g.n(5).unwrap_or(0));
        }
        Err(format!(
            "{}: no broker says that it has {topic}",
            self.first
        ))
    }

    /// Each topic there is for this name: its parts, or itself.
    fn each(&mut self, topic: &str) -> Result<Vec<String>, String> {
        Ok(match self.parts(topic)? {
            0 => vec![topic.to_string()],
            n => (0..n).map(|i| format!("{topic}-partition-{i}")).collect(),
        })
    }
}

/// The whole name of a topic: a program says it whole, or the last of it.
fn whole(a: &Address, place: &str) -> Result<String, String> {
    if place.contains("://") {
        return Ok(place.to_string());
    }
    if place.contains('/') {
        return Ok(format!("persistent://{place}"));
    }
    let space = match a.path.trim_matches('/') {
        "" => "public/default",
        p if p.split('/').count() == 2 && p.split('/').all(|w| !w.is_empty()) => p,
        p => {
            return Err(format!(
                "`{p}` in its address is no namespace: `pulsar://broker.example/tenant/namespace`"
            ))
        }
    };
    Ok(format!("persistent://{space}/{place}"))
}

pub fn bad_place(place: &str) -> Option<String> {
    let rest = match place.split_once("://") {
        Some(("persistent" | "non-persistent", rest)) => rest,
        Some(_) => return Some("a topic is `persistent://tenant/namespace/name`".into()),
        None => place,
    };
    let words: Vec<&str> = rest.split('/').collect();
    let fine = matches!((words.len(), rest.len() == place.len()), (1, true) | (3, _))
        && words.iter().all(|w| !w.is_empty())
        && !place.contains(char::is_whitespace);
    (!fine).then(|| "a topic of Pulsar is a name, `\"orders\"`, or whole: `\"persistent://tenant/namespace/orders\"`".into())
}

/// Which part of a topic a key belongs to, as Pulsar's own clients say it.
fn part_of(key: &str, parts: u64) -> u64 {
    let h = (key.encode_utf16()).fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c.into()));
    (h & i32::MAX) as u64 % parts
}

struct Producer {
    at: String,
    id: u64,
    name: String,
    count: u64,
}

pub struct Sending {
    c: Cluster,
    topics: HashMap<String, Vec<String>>,
    to: HashMap<String, Producer>,
    turn: usize,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        whole(a, "x")?;
        Ok(Sending {
            c: Cluster::new(a)?,
            topics: HashMap::new(),
            to: HashMap::new(),
            turn: crate::inbox::now_ms() as usize,
        })
    }

    fn producer(&mut self, topic: &str) -> Result<&mut Producer, String> {
        if !self.to.contains_key(topic) {
            let (at, id) = (self.c.find(topic)?, self.to.len() as u64 + 1);
            let c = self.c.at(&at)?;
            let ask = |n| Put::default().b(1, topic).n(2, id).n(3, n);
            let got = c.call(PRODUCER, ask, (PRODUCER_SUCCESS, 1))?;
            let name = c.fields(&got)?.text(2).unwrap_or_default();
            let one = Producer {
                at,
                id,
                name,
                count: 0,
            };
            self.to.insert(topic.to_string(), one);
        }
        Ok(self.to.get_mut(topic).expect("it is there"))
    }

    fn sent(&mut self, m: &Out) -> Result<(), Not> {
        let topic = whole(&self.c.a, m.to).map_err(Not::Refused)?;
        if !self.topics.contains_key(&topic) {
            let all = self.c.each(&topic).map_err(Not::Yet)?;
            self.topics.insert(topic.clone(), all);
        }
        let all = &self.topics[&topic];
        let i = match m.key {
            Some(k) => part_of(k, all.len() as u64) as usize,
            None => {
                self.turn = self.turn.wrapping_add(1);
                self.turn % all.len()
            }
        };
        let topic = all[i].clone();
        let p = self.producer(&topic).map_err(Not::Yet)?;
        let mut head = Put::default()
            .b(1, &p.name)
            .n(2, p.count)
            .n(3, crate::inbox::now_ms());
        for (k, v) in m.headers {
            head = head.b(4, Put::default().b(1, k).b(2, v).0);
        }
        if let Some(k) = m.key {
            head = head.b(6, k);
        }
        let mut told = (head.0.len() as u32).to_be_bytes().to_vec();
        told.extend(head.0);
        told.extend_from_slice(m.body);
        let mut rest = vec![0x0e, 0x01];
        rest.extend(crc32c(&told).to_be_bytes());
        rest.extend(told);
        let (id, n, at) = (p.id, p.count, p.at.clone());
        p.count += 1;
        let c = self.c.at(&at).map_err(Not::Yet)?;
        if rest.len() > c.most {
            let m = format!("a message there has at most {} bytes", c.most);
            return Err(Not::Refused(c.of(&m)));
        }
        let ask = Put::default().n(1, id).n(2, n).n(3, 1);
        c.say(SEND, ask, &rest).map_err(Not::Yet)?;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let f = c.next(left).map_err(Not::Yet)?;
            let Some(f) = f else {
                let m = c.of("it does not say that it has the message");
                return Err(Not::Yet(m));
            };
            let g = c.fields(&f.body).map_err(Not::Yet)?;
            let of = g.n(1) == Some(id);
            match f.word {
                SEND_RECEIPT if of && g.n(2) == Some(n) => return Ok(()),
                SEND_ERROR if of => return Err(Not::Yet(c.no(&f.body, 3, 4))),
                CLOSE_PRODUCER if of => {
                    return Err(Not::Yet(
                        c.of(&format!("{topic} is served by another broker")),
                    ))
                }
                _ => {}
            }
        }
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        self.sent(m)
    }
}

/// One topic that is heard, or one part of it.
struct Heard {
    /// Which of the program's places it is of.
    place: usize,
    topic: String,
    short: String,
    at: String,
    /// How many came since the broker was last asked for more.
    came: u64,
}

/// What a broker is told once all that came in one piece is dealt with.
struct Owed {
    left: usize,
    of: usize,
    ids: Vec<Vec<u8>>,
}

/// A message too long for one piece, whose pieces are coming.
#[derive(Default)]
struct Cut {
    bytes: Vec<u8>,
    ids: Vec<Vec<u8>>,
    next: u64,
}

pub struct Hearing {
    c: Cluster,
    name: String,
    shared: bool,
    /// The whole name of each place, and how many parts it had.
    places: Vec<(String, usize)>,
    heard: Vec<Heard>,
    ready: VecDeque<Came>,
    owed: HashMap<u64, Owed>,
    cut: HashMap<String, Cut>,
    count: u64,
    looked: Instant,
}

impl Hearing {
    pub fn open(a: &Address, places: &[String], who: &Who) -> Result<Hearing, String> {
        let mut h = Hearing {
            c: Cluster::new(a)?,
            name: who.name().to_string(),
            shared: who.group.is_some(),
            places: vec![],
            heard: vec![],
            ready: VecDeque::new(),
            owed: HashMap::new(),
            cut: HashMap::new(),
            count: 0,
            looked: Instant::now(),
        };
        for p in places {
            h.places.push((whole(a, p)?, 0));
        }
        h.look(false)?;
        Ok(h)
    }

    /// Hears each part of each topic there is. One that came later is heard
    /// from its beginning: nobody heard it before.
    fn look(&mut self, later: bool) -> Result<(), String> {
        self.looked = Instant::now();
        for i in 0..self.places.len() {
            let (topic, had) = self.places[i].clone();
            let all = self.c.each(&topic)?;
            for t in all.iter().skip(had) {
                let own = whole(&self.c.a, "").unwrap_or_default();
                let short = topic.strip_prefix(&own).unwrap_or(&topic);
                let short = short.strip_prefix("persistent://").unwrap_or(short);
                self.heard.push(Heard {
                    place: i,
                    topic: t.clone(),
                    short: short.to_string(),
                    at: String::new(),
                    came: 0,
                });
                self.subscribe(self.heard.len() - 1, later)?;
            }
            self.places[i].1 = had.max(all.len());
        }
        Ok(())
    }

    fn subscribe(&mut self, i: usize, begin: bool) -> Result<(), String> {
        let topic = self.heard[i].topic.clone();
        let at = self.c.find(&topic)?;
        let c = self.c.at(&at)?;
        // (Of one server, a new process takes over from the one before; of a
        // group, each hears some.)
        let ask = |n| {
            Put::default()
                .b(1, &topic)
                .b(2, &self.name)
                .n(3, if self.shared { 1 } else { 2 })
                .n(4, i as u64)
                .n(5, n)
                .n(13, begin.into())
        };
        c.call(SUBSCRIBE, ask, (SUCCESS, 1))?;
        c.say(FLOW, Put::default().n(1, i as u64).n(2, AHEAD), &[])?;
        (self.heard[i].at, self.heard[i].came) = (at, 0);
        Ok(())
    }

    /// Reads what one frame holds: one message, or several.
    fn message(&mut self, f: Frame) -> Result<(), String> {
        let host = self.c.first.clone();
        let odd = || format!("{host}: a message that is not as Pulsar writes one");
        let head = Get::of(&f.body).ok_or_else(odd)?;
        let i = head.n(1).ok_or_else(odd)? as usize;
        let id = head.b(2).ok_or_else(odd)?.to_vec();
        let Some(heard) = self.heard.get_mut(i) else {
            return Ok(());
        };
        let its = Get::of(&id).ok_or_else(odd)?;
        let part = its.n(3).map_or(-1, |n| n as i64);
        let name = format!("{}:{}:{part}", its.n(1).unwrap_or(0), its.n(2).unwrap_or(0));

        let mut b = f.rest.as_slice();
        if b.starts_with(&[0x0e, 0x02]) {
            b = &b[2..];
            sized(&mut b).ok_or_else(odd)?;
        }
        if b.starts_with(&[0x0e, 0x01]) {
            let sum = b.get(2..6).ok_or_else(odd)?;
            b = &b[6..];
            if crc32c(b).to_be_bytes() != sum {
                return Err(format!("{host}: a message came damaged"));
            }
        }
        let meta = Get::of(sized(&mut b).ok_or_else(odd)?).ok_or_else(odd)?;
        let (many, several) = (meta.n(11).unwrap_or(1).max(1), meta.n(11).is_some());
        heard.came += many;
        let (place, short) = (heard.place, heard.short.clone());

        // One that was cut: its pieces come one after the other.
        let mut ids = vec![id];
        let mut body = b.to_vec();
        if let (Some(n), Some(of)) = (meta.n(27).filter(|n| *n > 1), meta.text(26)) {
            let at = meta.n(29).unwrap_or(0);
            let cut = self.cut.entry(of.clone()).or_default();
            // (One that begins again was cut off before.)
            if at == 0 {
                *cut = Cut::default();
            }
            if at != cut.next || cut.bytes.len() + body.len() > MOST {
                self.cut.remove(&of);
                return Ok(());
            }
            cut.next += 1;
            cut.bytes.append(&mut body);
            cut.ids.append(&mut ids);
            if at + 1 < n {
                return Ok(());
            }
            let cut = self.cut.remove(&of).unwrap_or_default();
            (body, ids) = (cut.bytes, cut.ids);
        }
        let headers = |g: &Get| -> HashMap<String, String> {
            (g.all(if several { 1 } else { 4 }))
                .filter_map(Get::of)
                .filter_map(|kv| Some((header_name(&kv.text(1)?), kv.text(2)?)))
                .collect()
        };
        let key = |g: &Get, text: u64, coded: u64| {
            let k = g.text(text)?;
            use base64::Engine as _;
            let whole = base64::engine::general_purpose::STANDARD.decode(&k);
            match (g.n(coded), whole) {
                (Some(1), Ok(b)) => Some(String::from_utf8_lossy(&b).into_owned()),
                _ => Some(k),
            }
        };
        let one = |name: String, g: &Get, fields: (u64, u64), body: Vec<u8>| Came {
            topic: short.clone(),
            key: key(g, fields.0, fields.1),
            by: Some(place),
            id: Some(name),
            headers: headers(g),
            body,
            mark: Mark::None,
        };
        let mut all = vec![];
        if meta.all(13).next().is_some() {
            // (Only who has the key reads it: it is kept as one that was
            // refused.)
            let mut m = one(name, &meta, (6, 17), body);
            m.headers = HashMap::from([
                ("content-type".into(), "application/octet-stream".into()),
                ("pulsar-encrypted".into(), "yes".into()),
            ]);
            all.push(m);
        } else {
            let want = meta.n(9).unwrap_or(0) as usize;
            body = unpressed(meta.n(8).unwrap_or(0), want, body)
                .map_err(|m| format!("{host}: {short}: {m}"))?;
            if several {
                // (Some may have been dealt with, by another of the group.)
                let set = head.numbers(4);
                let done = |k: u64| {
                    let word = set.get((k / 64) as usize);
                    !set.is_empty() && word.is_none_or(|w| w >> (k % 64) & 1 == 0)
                };
                let mut b = body.as_slice();
                for k in 0..many {
                    let own = Get::of(sized(&mut b).ok_or_else(odd)?).ok_or_else(odd)?;
                    let n = own.n(3).ok_or_else(odd)? as usize;
                    let its = some(&mut b, n).ok_or_else(odd)?;
                    if done(k) || own.n(4) == Some(1) {
                        continue;
                    }
                    all.push(one(format!("{name}:{k}"), &own, (2, 6), its.to_vec()));
                }
            } else {
                all.push(one(name, &meta, (6, 17), body));
            }
        }
        self.count += 1;
        let n = self.count;
        let owed = Owed {
            left: all.len(),
            of: i,
            ids,
        };
        if all.is_empty() {
            return self.dealt(owed);
        }
        self.owed.insert(n, owed);
        for mut m in all {
            m.mark = Mark::Number(n);
            self.ready.push_back(m);
        }
        Ok(())
    }

    fn dealt(&mut self, owed: Owed) -> Result<(), String> {
        let mut ack = Put::default().n(1, owed.of as u64).n(2, 0);
        for id in &owed.ids {
            ack = ack.b(3, id);
        }
        let at = self.heard[owed.of].at.clone();
        self.c.at(&at)?.say(ACK, ack, &[])
    }

    /// Asks for more where half of what was asked for has come.
    fn more(&mut self) -> Result<(), String> {
        for (i, h) in self.heard.iter_mut().enumerate() {
            if h.came >= AHEAD / 2 {
                let n = std::mem::take(&mut h.came);
                let c = self.c.at(&h.at)?;
                c.say(FLOW, Put::default().n(1, i as u64).n(2, n), &[])?;
            }
        }
        Ok(())
    }
}

/// What was pressed, as it was. Pulsar says how long it is to be.
fn unpressed(way: u64, want: usize, b: Vec<u8>) -> Result<Vec<u8>, String> {
    if want > 4 * MOST {
        return Err(format!("a message of {want} bytes"));
    }
    let mut out = vec![];
    let most = want as u64 + 1;
    match way {
        0 => return Ok(b),
        1 => lz4_block(&b, &mut out)?,
        2 => {
            (flate2::read::ZlibDecoder::new(b.as_slice()).take(most))
                .read_to_end(&mut out)
                .map_err(|e| format!("zlib: {e}"))?;
        }
        3 => {
            let d = ruzstd::decoding::StreamingDecoder::new(b.as_slice());
            (d.map_err(|e| format!("zstd: {e}"))?.take(most))
                .read_to_end(&mut out)
                .map_err(|e| format!("zstd: {e}"))?;
        }
        4 => out = snappy(&b)?,
        n => return Err(format!("it is pressed in a way that is not known ({n})")),
    }
    match out.len() == want {
        true => Ok(out),
        false => Err("it is not as long as it says".into()),
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let until = Instant::now() + wait;
        loop {
            if let Some(m) = self.ready.pop_front() {
                return Ok(Some(m));
            }
            self.more()?;
            if self.looked.elapsed() > LOOKS {
                self.look(true)?;
            }
            let left = until.saturating_duration_since(Instant::now());
            let mut keys: Vec<String> = self.heard.iter().map(|h| h.at.clone()).collect();
            keys.sort();
            keys.dedup();
            let turn = match keys.len() {
                1 => left,
                _ => left.min(Duration::from_millis(20)),
            };
            let mut any = false;
            for k in &keys {
                let Some(f) = self.c.at(k)?.next(turn)? else {
                    continue;
                };
                any = true;
                match f.word {
                    MESSAGE => self.message(f)?,
                    CLOSE_CONSUMER => {
                        let i = Get::of(&f.body).and_then(|g| g.n(1));
                        if let Some(i) = i.filter(|i| (*i as usize) < self.heard.len()) {
                            self.subscribe(i as usize, false)?;
                        }
                    }
                    _ => {}
                }
            }
            if !any && until <= Instant::now() {
                return Ok(None);
            }
        }
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        let Mark::Number(n) = m else { return Ok(()) };
        let Some(o) = self.owed.get_mut(n) else {
            return Ok(());
        };
        o.left -= 1;
        match o.left {
            0 => {
                let owed = self.owed.remove(n).expect("it is there");
                self.dealt(owed)
            }
            _ => Ok(()),
        }
    }
}

impl Drop for Hearing {
    /// Leaves in order: what was dealt with is known to be, and the rest goes
    /// to another at once.
    fn drop(&mut self) {
        for (i, h) in self.heard.iter().enumerate() {
            if let Some(c) = self.c.open.get_mut(&h.at) {
                let bye = |n| Put::default().n(1, i as u64).n(2, n);
                let _ = c.call(CLOSE_CONSUMER, bye, (SUCCESS, 1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_read_as_it_was_written() {
        let body = Put::default().b(1, "orders").n(2, 300);
        let b = framed(LOOKUP, body, b"xyz");
        assert_eq!(
            u32::from_be_bytes(b[..4].try_into().unwrap()) as usize,
            b.len() - 4
        );
        let f = unframed(&b).unwrap();
        assert_eq!((f.word, f.rest.as_slice()), (LOOKUP, &b"xyz"[..]));
        let g = Get::of(&f.body).unwrap();
        assert_eq!((g.text(1).as_deref(), g.n(2)), (Some("orders"), Some(300)));
        for cut in 0..b.len() - 3 {
            assert!(unframed(&b[..cut]).is_none(), "{cut}");
        }
        // Numbers written one by one, and together.
        assert_eq!(Get::of(&[0x20, 1, 0x20, 2]).unwrap().numbers(4), [1, 2]);
        assert_eq!(Get::of(&[0x22, 2, 1, 2]).unwrap().numbers(4), [1, 2]);
    }

    #[test]
    fn a_topic_has_a_whole_name() {
        let of = |u: &str, t: &str| whole(&Address::read(u, None).unwrap(), t);
        assert_eq!(
            of("pulsar://h", "a").unwrap(),
            "persistent://public/default/a"
        );
        assert_eq!(of("pulsar://h/t/n/", "a").unwrap(), "persistent://t/n/a");
        assert_eq!(of("pulsar://h/t/n", "x/y/a").unwrap(), "persistent://x/y/a");
        assert_eq!(
            of("pulsar://h", "non-persistent://x/y/a").unwrap(),
            "non-persistent://x/y/a"
        );
        assert!(of("pulsar://h/t", "a").is_err());
        for (t, fine) in [
            ("a", true),
            ("t/n/a", true),
            ("n/a", false),
            ("persistent://a", false),
            ("persistent://t/n/a", true),
            ("kept://t/n/a", false),
            ("a b", false),
        ] {
            assert_eq!(bad_place(t).is_none(), fine, "{t}");
        }
        assert_eq!(host_of("pulsar://b-1.example").unwrap(), "b-1.example:6650");
        assert_eq!(host_of("pulsar+ssl://[::1]:7").unwrap(), "[::1]:7");
    }

    #[test]
    fn a_key_goes_where_pulsars_own_client_says() {
        // (Java: "ana".hashCode() is 96724, of "polygenelubricants" it is
        // the smallest number there is.)
        assert_eq!(part_of("ana", 10), 4);
        assert_eq!(part_of("polygenelubricants", 10), 0);
    }
}
