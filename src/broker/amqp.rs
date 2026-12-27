//! AMQP 0-9-1, as RabbitMQ and LavinMQ speak it: a message is sent to an
//! exchange with a routing key (or straight to a queue) and confirmed, and
//! heard from a queue, each acknowledged by itself. One that cannot be read
//! is rejected, so that the queue's dead-letter exchange has it.

use super::{header_name, Address, Came, Hearer, Line, Mark, Not, Out, Sender, Who, ANSWER, MOST};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const METHOD: u8 = 1;
const HEADER: u8 = 2;
const BODY: u8 = 3;
const BEAT: u8 = 8;

/// How many messages the broker gives before one is acknowledged.
const AHEAD: u16 = 32;

type Method = (u16, u16);
const START: Method = (10, 10);
const START_OK: Method = (10, 11);
const SECURE: Method = (10, 20);
const TUNE: Method = (10, 30);
const TUNE_OK: Method = (10, 31);
const OPEN: Method = (10, 40);
const OPEN_OK: Method = (10, 41);
const CLOSE: Method = (10, 50);
const BLOCKED: Method = (10, 60);
const CHANNEL_OPEN: Method = (20, 10);
const CHANNEL_OPEN_OK: Method = (20, 11);
const CHANNEL_CLOSE: Method = (20, 40);
const QUEUE_DECLARE: Method = (50, 10);
const QUEUE_DECLARE_OK: Method = (50, 11);
const QUEUE_BIND: Method = (50, 20);
const QUEUE_BIND_OK: Method = (50, 21);
const QOS: Method = (60, 10);
const QOS_OK: Method = (60, 11);
const CONSUME: Method = (60, 20);
const CONSUME_OK: Method = (60, 21);
const CANCEL: Method = (60, 30);
const PUBLISH: Method = (60, 40);
const RETURN: Method = (60, 50);
const DELIVER: Method = (60, 60);
const ACK: Method = (60, 80);
const REJECT: Method = (60, 90);
const NACK: Method = (60, 120);
const CONFIRM: Method = (85, 10);
const CONFIRM_OK: Method = (85, 11);

// ---- what is written

#[derive(Default)]
struct Words(Vec<u8>);

impl Words {
    fn byte(mut self, n: u8) -> Words {
        self.0.push(n);
        self
    }
    fn short(mut self, n: u16) -> Words {
        self.0.extend(n.to_be_bytes());
        self
    }
    fn long(mut self, n: u32) -> Words {
        self.0.extend(n.to_be_bytes());
        self
    }
    fn longlong(mut self, n: u64) -> Words {
        self.0.extend(n.to_be_bytes());
        self
    }
    fn text(mut self, s: &str) -> Words {
        let n = s.len().min(255);
        self.0.push(n as u8);
        self.0.extend_from_slice(&s.as_bytes()[..n]);
        self
    }
    fn bytes(mut self, b: &[u8]) -> Words {
        self.0.extend((b.len() as u32).to_be_bytes());
        self.0.extend_from_slice(b);
        self
    }
    /// A table of texts.
    fn table<'t>(self, all: impl Iterator<Item = (&'t str, &'t str)>) -> Words {
        let mut t = Words::default();
        for (k, v) in all {
            t = t.text(k).byte(b'S').bytes(v.as_bytes());
        }
        self.bytes(&t.0)
    }
}

// ---- what is read

struct Read<'b> {
    b: &'b [u8],
    at: usize,
}

impl<'b> Read<'b> {
    fn of(b: &'b [u8]) -> Read<'b> {
        Read { b, at: 0 }
    }
    fn some(&mut self, n: usize) -> Result<&'b [u8], String> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len());
        let end = end.ok_or("the broker sent something cut short")?;
        let out = &self.b[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.some(1)?[0])
    }
    fn short(&mut self) -> Result<u16, String> {
        let b = self.some(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn long(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.some(4)?.try_into().expect("four")))
    }
    fn longlong(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(self.some(8)?.try_into().expect("eight")))
    }
    fn text(&mut self) -> Result<String, String> {
        let n = self.byte()? as usize;
        Ok(String::from_utf8_lossy(self.some(n)?).into_owned())
    }
    fn bytes(&mut self) -> Result<&'b [u8], String> {
        let n = self.long()? as usize;
        self.some(n)
    }
    /// The values of a table that are one word, as texts.
    fn table(&mut self) -> Result<Vec<(String, String)>, String> {
        let mut t = Read::of(self.bytes()?);
        let mut out = vec![];
        while t.at < t.b.len() {
            let k = t.text()?;
            if let Some(v) = t.value(0)? {
                out.push((k, v));
            }
        }
        Ok(out)
    }
    fn value(&mut self, deep: u8) -> Result<Option<String>, String> {
        if deep > 20 {
            return Err("the broker sent tables in tables, too deep".into());
        }
        Ok(match self.byte()? {
            b't' => Some((self.byte()? != 0).to_string()),
            b'b' => Some((self.byte()? as i8).to_string()),
            b'B' => Some(self.byte()?.to_string()),
            b's' => Some((self.short()? as i16).to_string()),
            b'u' => Some(self.short()?.to_string()),
            b'I' => Some((self.long()? as i32).to_string()),
            b'i' => Some(self.long()?.to_string()),
            b'l' | b'L' => Some((self.longlong()? as i64).to_string()),
            b'T' => Some(self.longlong()?.to_string()),
            b'f' => Some(f32::from_bits(self.long()?).to_string()),
            b'd' => Some(f64::from_bits(self.longlong()?).to_string()),
            b'D' => {
                self.some(5)?;
                None
            }
            b'S' => Some(String::from_utf8_lossy(self.bytes()?).into_owned()),
            b'x' => {
                self.bytes()?;
                None
            }
            b'A' => {
                let mut a = Read::of(self.bytes()?);
                while a.at < a.b.len() {
                    a.value(deep + 1)?;
                }
                None
            }
            b'F' => {
                let mut t = Read::of(self.bytes()?);
                while t.at < t.b.len() {
                    t.text()?;
                    t.value(deep + 1)?;
                }
                None
            }
            b'V' => None,
            other => {
                return Err(format!(
                    "the broker sent a value of an unknown kind ({other})"
                ))
            }
        })
    }
}

// ---- a connection with one channel

struct Channel {
    line: Line,
    /// How long a frame may be.
    most: usize,
    beat: Duration,
    said: Instant,
    heard: Instant,
}

/// One frame that is not a sign of life.
enum Frame {
    Method(Method, Vec<u8>),
    Header(Vec<u8>),
    Body(Vec<u8>),
}

impl Channel {
    fn frame(&mut self, kind: u8, channel: u16, body: &[u8]) -> Result<(), String> {
        let mut out = Vec::with_capacity(body.len() + 8);
        out.push(kind);
        out.extend(channel.to_be_bytes());
        out.extend((body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
        out.push(0xCE);
        self.said = Instant::now();
        self.line.send(&out)
    }

    fn say(&mut self, m: Method, args: Words) -> Result<(), String> {
        let body = Words::default().short(m.0).short(m.1).0;
        // The methods of a connection go on channel 0.
        let channel = if m.0 == 10 { 0 } else { 1 };
        self.frame(METHOD, channel, &[body, args.0].concat())
    }

    /// The next frame, or none after this long. Signs of life are given and
    /// taken here, and a goodbye of the broker's is an error with its words.
    fn read(&mut self, wait: Duration) -> Result<Option<Frame>, String> {
        let until = Instant::now() + wait;
        loop {
            if !self.beat.is_zero() {
                if self.said.elapsed() > self.beat / 2 {
                    self.frame(BEAT, 0, &[])?;
                }
                if self.heard.elapsed() > self.beat * 2 {
                    return Err(format!("{}: it does not answer any more", self.line.host));
                }
            }
            let mut left = until.saturating_duration_since(Instant::now());
            if !self.beat.is_zero() {
                left = left.min(self.beat / 2);
            }
            let whole = |b: &[u8]| {
                if b.starts_with(b"AMQP") {
                    return Err("it speaks another version of AMQP than 0-9-1".to_string());
                }
                Ok(b.get(3..7)
                    .map(|n| 8 + u32::from_be_bytes(n.try_into().expect("four")) as usize))
            };
            let Some(f) = self.line.piece(left, whole)? else {
                if until <= Instant::now() {
                    return Ok(None);
                }
                continue;
            };
            self.heard = Instant::now();
            if f.last() != Some(&0xCE) {
                return Err(format!("{}: it does not speak AMQP 0-9-1", self.line.host));
            }
            let body = &f[7..f.len() - 1];
            match f[0] {
                METHOD => {
                    let mut r = Read::of(body);
                    let m = (r.short()?, r.short()?);
                    let args = body[4..].to_vec();
                    match m {
                        CLOSE | CHANNEL_CLOSE => {
                            let mut r = Read::of(&args);
                            let (code, words) = (r.short()?, r.text()?);
                            let _ = self.say((m.0, m.1 + 1), Words::default());
                            return Err(format!("{}: {words} ({code})", self.line.host));
                        }
                        BLOCKED => {
                            let why = Read::of(&args).text().unwrap_or_default();
                            return Err(format!(
                                "{}: it takes no message now: {why}",
                                self.line.host
                            ));
                        }
                        _ => return Ok(Some(Frame::Method(m, args))),
                    }
                }
                HEADER => return Ok(Some(Frame::Header(body.to_vec()))),
                BODY => return Ok(Some(Frame::Body(body.to_vec()))),
                _ => {}
            }
        }
    }

    /// Waits for the answer to what was said.
    fn answer(&mut self, want: Method) -> Result<Vec<u8>, String> {
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.read(left)? {
                Some(Frame::Method(m, args)) if m == want => return Ok(args),
                Some(_) => {}
                None => return Err(format!("{}: no answer", self.line.host)),
            }
        }
    }

    fn open(a: &Address, beat: Duration) -> Result<Channel, String> {
        let mut line = a.connect()?;
        line.send(b"AMQP\x00\x00\x09\x01")?;
        let mut c = Channel {
            line,
            most: 4096,
            beat: Duration::ZERO,
            said: Instant::now(),
            heard: Instant::now(),
        };
        let start = c.answer(START)?;
        let mut r = Read::of(&start);
        r.short()?;
        r.table()?;
        let ways = String::from_utf8_lossy(r.bytes()?).into_owned();
        if !ways.split(' ').any(|w| w == "PLAIN") {
            return Err(format!(
                "{}: it lets nobody in by a password (`PLAIN`): it asks for {ways}",
                c.line.host
            ));
        }
        // What a broker of one's own machine takes, unless told otherwise.
        let user = a.user.as_deref().unwrap_or("guest");
        let password = a.password.as_deref().unwrap_or("guest");
        let secret = format!("\0{user}\0{password}");
        let of_mine = [("product", "leash"), ("version", crate::transport::VERSION)];
        c.say(
            START_OK,
            Words::default()
                .table(of_mine.into_iter())
                .text("PLAIN")
                .bytes(secret.as_bytes())
                .text("en_US"),
        )?;
        let tune = loop {
            // A wrong password is a closed connection, with no word on some.
            let got = c
                .read(ANSWER)
                .map_err(|m| match m.contains("closed the connection") {
                    true => format!(
                        "{}: {} as `{user}` (the name, or the password)",
                        c.line.host,
                        super::NOT_IN
                    ),
                    false => m,
                })?;
            match got {
                Some(Frame::Method(TUNE, args)) => break args,
                Some(Frame::Method(SECURE, _)) | None => {
                    return Err(format!("{}: {} as `{user}`", c.line.host, super::NOT_IN))
                }
                Some(_) => {}
            }
        };
        let mut r = Read::of(&tune);
        let (channels, frame, theirs) = (r.short()?, r.long()?, r.short()?);
        let most = if frame == 0 {
            131_072
        } else {
            frame.clamp(4096, 1 << 20)
        };
        let beat = match (beat.as_secs() as u16, theirs) {
            (0, _) => 0,
            (mine, 0) => mine,
            (mine, t) => mine.min(t),
        };
        c.say(
            TUNE_OK,
            Words::default().short(channels).long(most).short(beat),
        )?;
        c.most = most as usize;
        c.beat = Duration::from_secs(beat as u64);
        // `amqp://host` is the virtual host `/`; `amqp://host/shop` is `shop`.
        let path = crate::db::percent_decoded(&a.path);
        let vhost = if path.is_empty() { "/" } else { &path };
        c.say(OPEN, Words::default().text(vhost).text("").byte(0))?;
        c.answer(OPEN_OK)?;
        c.say(CHANNEL_OPEN, Words::default().text(""))?;
        c.answer(CHANNEL_OPEN_OK)?;
        Ok(c)
    }
}

impl Drop for Channel {
    /// A goodbye, so that the broker does not note a client that vanished.
    fn drop(&mut self) {
        let bye = Words::default().short(200).text("bye").short(0).short(0);
        let _ = self.say(CLOSE, bye);
    }
}

/// `orders/placed.eu` is the exchange `orders` and the key `placed.eu`; a word
/// with no `/` is a queue.
fn place(to: &str) -> (&str, &str) {
    to.split_once('/').unwrap_or(("", to))
}

/// Whether a queue bound as `filter` says is given what is sent to `to`: of
/// the same exchange, `*` is one word of the key and `#` any number.
pub fn fits(filter: &str, to: &str) -> bool {
    fn go(f: &[&str], t: &[&str]) -> bool {
        match (f.split_first(), t.split_first()) {
            (None, None) => true,
            (Some((&"#", rest)), _) => (0..=t.len()).any(|n| go(rest, &t[n..])),
            (Some((w, f)), Some((x, t))) => (*w == "*" || w == x) && go(f, t),
            _ => false,
        }
    }
    let ((e, f), (x, t)) = (place(filter), place(to));
    let words = |s: &'_ str| s.split('.').map(String::from).collect::<Vec<_>>();
    let (f, t) = (words(f), words(t));
    let (f, t): (Vec<&str>, Vec<&str>) = (
        f.iter().map(String::as_str).collect(),
        t.iter().map(String::as_str).collect(),
    );
    e == x
        && if e.is_empty() {
            filter == to
        } else {
            go(&f, &t)
        }
}

pub struct Sending {
    c: Channel,
    sent: u64,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        let mut c = Channel::open(a, Duration::ZERO)?;
        c.say(CONFIRM, Words::default().byte(0))?;
        c.answer(CONFIRM_OK)?;
        Ok(Sending { c, sent: 0 })
    }

    fn publish(&mut self, m: &Out) -> Result<(), String> {
        let (exchange, key) = place(m.to);
        // Straight to a queue, it is an error that there is none.
        let must = u8::from(exchange.is_empty());
        self.c.say(
            PUBLISH,
            Words::default()
                .short(0)
                .text(exchange)
                .text(key)
                .byte(must),
        )?;
        let kind = m.headers.iter().find(|(k, _)| k == "content-type");
        let kind = kind.map_or("application/json", |(_, v)| v.as_str());
        // A short text of this protocol holds 255 bytes.
        let whose = m.own("correlation-id", |v| v.len() < 256);
        let reply = m.own("reply-to", |v| v.len() < 256);
        let own = [whose, reply].map(|o| o.map(|(at, _)| at));
        let more = m.headers.iter().enumerate();
        let more = more.filter(|(at, (k, _))| k != "content-type" && !own.contains(&Some(*at)));
        let more: Vec<(String, &str)> = more
            .map(|(_, (k, v))| match k.strip_prefix("ce-") {
                Some(rest) => (format!("cloudEvents:{rest}"), v.as_str()),
                None => (k.clone(), v.as_str()),
            })
            .collect();
        // The kind of its content, its headers, that it is to outlive the
        // broker, what it belongs to, where its answer goes, and its id.
        let mut flags = 1 << 15 | 1 << 13 | 1 << 12 | 1 << 7;
        flags |= u16::from(whose.is_some()) << 10 | u16::from(reply.is_some()) << 9;
        let mut head = Words::default()
            .short(60)
            .short(0)
            .longlong(m.body.len() as u64)
            .short(flags)
            .text(kind)
            .table(more.iter().map(|(k, v)| (k.as_str(), *v)))
            .byte(2);
        for (_, v) in [whose, reply].into_iter().flatten() {
            head = head.text(v);
        }
        let head = head.text(m.id);
        self.c.frame(HEADER, 1, &head.0)?;
        for part in m.body.chunks(self.c.most - 8) {
            self.c.frame(BODY, 1, part)?;
        }
        Ok(())
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        self.publish(m).map_err(Not::Yet)?;
        self.sent += 1;
        let mut back = None;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.c.read(left).map_err(Not::Yet)? {
                Some(Frame::Method(RETURN, args)) => {
                    let mut r = Read::of(&args);
                    let _ = r.short();
                    back = Some(r.text().unwrap_or_default());
                }
                Some(Frame::Method(ACK, args)) => {
                    let tag = Read::of(&args).longlong().map_err(Not::Yet)?;
                    if tag < self.sent {
                        continue;
                    }
                    return match back {
                        None => Ok(()),
                        Some(why) => Err(Not::Yet(format!(
                            "{}: there is no queue \"{}\" ({why})",
                            self.c.line.host, m.to
                        ))),
                    };
                }
                Some(Frame::Method(NACK, _)) => {
                    return Err(Not::Yet(format!(
                        "{}: it could not keep the message",
                        self.c.line.host
                    )))
                }
                Some(_) => {}
                None => {
                    return Err(Not::Yet(format!(
                        "{}: it does not say that it has the message",
                        self.c.line.host
                    )))
                }
            }
        }
    }
}

pub struct Hearing {
    c: Channel,
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let mut c = Channel::open(a, Duration::from_secs(30))?;
        c.say(QOS, Words::default().long(0).short(AHEAD).byte(0))?;
        c.answer(QOS_OK)?;
        for (i, t) in topics.iter().enumerate() {
            let (exchange, key) = place(t);
            let queue = if exchange.is_empty() {
                // (Bit 1: only whether it is there.)
                c.say(
                    QUEUE_DECLARE,
                    Words::default().short(0).text(key).byte(1).long(0),
                )?;
                c.answer(QUEUE_DECLARE_OK).map_err(|m| {
                    format!("{m}. A name alone is a queue that is there; `hear \"exchange/key\"` makes one of its own, bound to the exchange")
                })?;
                key.to_string()
            } else {
                let mut name = format!("{}.{exchange}.{key}", who.name());
                if name.len() > 200 {
                    let whole = crate::events::hash_of(&serde_json::json!(name));
                    name = format!("{}.{whole}", who.name());
                }
                // (Bit 2: it outlives the broker.)
                c.say(
                    QUEUE_DECLARE,
                    Words::default().short(0).text(&name).byte(2).long(0),
                )?;
                c.answer(QUEUE_DECLARE_OK)?;
                c.say(
                    QUEUE_BIND,
                    Words::default()
                        .short(0)
                        .text(&name)
                        .text(exchange)
                        .text(key)
                        .byte(0)
                        .long(0),
                )?;
                c.answer(QUEUE_BIND_OK)?;
                name
            };
            c.say(
                CONSUME,
                Words::default()
                    .short(0)
                    .text(&queue)
                    .text(&format!("h{i}"))
                    .byte(0)
                    .long(0),
            )?;
            // A message may come before the answer: it is not to be lost.
            c.consumed()?;
        }
        Ok(Hearing { c })
    }
}

impl Channel {
    /// Waits for the answer to `consume`; what is delivered meanwhile is put
    /// back in its place.
    fn consumed(&mut self) -> Result<(), String> {
        let mut early: Vec<u8> = vec![];
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let (kind, body) = match self.read(left)? {
                Some(Frame::Method(CONSUME_OK, _)) => {
                    self.line.put_back(&early);
                    return Ok(());
                }
                Some(Frame::Method(m, args)) => {
                    let head = Words::default().short(m.0).short(m.1).0;
                    (METHOD, [head, args].concat())
                }
                Some(Frame::Header(b)) => (HEADER, b),
                Some(Frame::Body(b)) => (BODY, b),
                None => return Err(format!("{}: no answer", self.line.host)),
            };
            early.push(kind);
            early.extend(1u16.to_be_bytes());
            early.extend((body.len() as u32).to_be_bytes());
            early.extend(body);
            early.push(0xCE);
        }
    }
}

/// How long a message is, its headers, and its id.
type About = (u64, HashMap<String, String>, Option<String>);

/// What a message says of itself.
fn about(head: &[u8]) -> Result<About, String> {
    let mut r = Read::of(head);
    r.short()?;
    r.short()?;
    let size = r.longlong()?;
    let flags = r.short()?;
    let has = |n: u8| flags & (1 << n) != 0;
    let mut headers = HashMap::new();
    if has(15) {
        headers.insert("content-type".to_string(), r.text()?);
    }
    if has(14) {
        headers.insert("content-encoding".to_string(), r.text()?);
    }
    if has(13) {
        for (k, v) in r.table()? {
            headers.insert(header_name(&k), v);
        }
    }
    for n in [12, 11] {
        if has(n) {
            r.byte()?;
        }
    }
    for (n, name) in [(10, "correlation-id"), (9, "reply-to"), (8, "expiration")] {
        if has(n) {
            headers.insert(name.to_string(), r.text()?);
        }
    }
    let id = match has(7) {
        true => Some(r.text()?).filter(|i| !i.is_empty()),
        false => None,
    };
    Ok((size, headers, id))
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let Some(f) = self.c.read(wait)? else {
            return Ok(None);
        };
        let args = match f {
            Frame::Method(DELIVER, args) => args,
            Frame::Method(CANCEL, _) => {
                return Err(format!("{}: the queue is gone", self.c.line.host))
            }
            _ => return Ok(None),
        };
        let mut r = Read::of(&args);
        let by = r.text()?;
        let tag = r.longlong()?;
        r.byte()?;
        r.text()?;
        let topic = r.text()?;
        let cut = |c: &Channel| format!("{}: a message that is cut short", c.line.host);
        let Some(Frame::Header(head)) = self.c.read(ANSWER)? else {
            return Err(cut(&self.c));
        };
        let (size, headers, id) = about(&head)?;
        if size as usize > MOST {
            // It is taken off the line, and thrown.
            let mut left = size;
            while left > 0 {
                match self.c.read(ANSWER)? {
                    Some(Frame::Body(b)) => left = left.saturating_sub(b.len() as u64),
                    _ => return Err(cut(&self.c)),
                }
            }
            eprintln!(
                "leash: {}: a message of {size} bytes is not read: the most is {MOST}",
                self.c.line.host
            );
            self.threw(&Mark::Number(tag))?;
            return Ok(None);
        }
        let mut body = Vec::with_capacity(size as usize);
        while (body.len() as u64) < size {
            match self.c.read(ANSWER)? {
                Some(Frame::Body(b)) => body.extend(b),
                _ => return Err(cut(&self.c)),
            }
        }
        Ok(Some(Came {
            topic,
            key: None,
            by: by.strip_prefix('h').and_then(|n| n.parse().ok()),
            id,
            headers,
            body,
            mark: Mark::Number(tag),
        }))
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        match m {
            Mark::Number(tag) => self.c.say(ACK, Words::default().longlong(*tag).byte(0)),
            _ => Ok(()),
        }
    }

    fn threw(&mut self, m: &Mark) -> Result<(), String> {
        match m {
            // (Not put back in the queue.)
            Mark::Number(tag) => self.c.say(REJECT, Words::default().longlong(*tag).byte(0)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_read_as_it_is_written() {
        let t = Words::default()
            .table([("a", "1"), ("b", "é")].into_iter())
            .0;
        let got = Read::of(&t).table().unwrap();
        assert_eq!(got, [("a".into(), "1".into()), ("b".into(), "é".into())]);
        // One of each kind that others write.
        let mut inner = Words::default();
        inner = inner.text("n").byte(b'I').long(7);
        inner = inner
            .text("list")
            .byte(b'A')
            .bytes(&Words::default().byte(b't').byte(1).0);
        inner = inner.text("yes").byte(b't').byte(1);
        inner = inner.text("nothing").byte(b'V');
        let t = Words::default().bytes(&inner.0).0;
        let got = Read::of(&t).table().unwrap();
        assert_eq!(
            got,
            [("n".into(), "7".into()), ("yes".into(), "true".into())]
        );
        assert!(Read::of(&t[..t.len() - 1]).table().is_err());
    }

    #[test]
    fn a_binding_names_its_keys() {
        for (f, t, yes) in [
            ("x/a.*", "x/a.b", true),
            ("x/a.*", "x/a.b.c", false),
            ("x/a.#", "x/a", true),
            ("x/#.c", "x/a.b.c", true),
            ("x/#", "x/a.b.c", true),
            ("x/a", "y/a", false),
            ("work", "work", true),
            ("work", "x/work", false),
        ] {
            assert_eq!(fits(f, t), yes, "{f} {t}");
        }
    }

    #[test]
    fn a_place_is_an_exchange_and_a_key_or_a_queue() {
        assert_eq!(place("orders/placed.eu"), ("orders", "placed.eu"));
        assert_eq!(place("work"), ("", "work"));
        assert_eq!(place("orders/"), ("orders", ""));
    }
}
