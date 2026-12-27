//! MQTT: a message is sent at "at least once" and heard so, in a session the
//! broker keeps while nobody listens.
//!
//! `mqtt://` is version 3.1.1, which every broker speaks: an event goes whole
//! in the payload, for that version has no headers. `mqtt5://` is version 5:
//! a message has properties of its user's, and what an event says of itself
//! goes there.

use super::{header_name, Address, Came, Hearer, Kind, Line, Mark, Not, Out, Sender, Who, ANSWER};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const CONNECT: u8 = 0x10;
const CONNACK: u8 = 0x20;
const PUBLISH: u8 = 0x30;
const PUBACK: u8 = 0x40;
const SUBSCRIBE: u8 = 0x82;
const SUBACK: u8 = 0x90;
const PING: u8 = 0xC0;
const BYE: u8 = 0xE0;

/// Properties of version 5.
const CONTENT_TYPE: u8 = 0x03;
/// Where an answer is to go, and what an answer is to.
const REPLY_TO: u8 = 0x08;
const CORRELATION: u8 = 0x09;
const KEPT_FOR: u8 = 0x11;
const ALIVE_FOR: u8 = 0x13;
const WHY: u8 = 0x1f;
const OF_USER: u8 = 0x26;
const LARGEST: u8 = 0x27;

/// How long a listener may be silent before the broker gives it up; it says
/// that it is there twice as often.
const ALIVE: Duration = Duration::from_secs(30);

fn text(s: &str) -> Vec<u8> {
    let n = s.len().min(65_535);
    let mut out = (n as u16).to_be_bytes().to_vec();
    out.extend_from_slice(&s.as_bytes()[..n]);
    out
}

/// A number as a length is written: seven bits at a time.
fn count(mut n: usize) -> Vec<u8> {
    let mut out = vec![];
    loop {
        let more = n > 127;
        out.push((n % 128) as u8 | if more { 0x80 } else { 0 });
        n /= 128;
        if !more {
            return out;
        }
    }
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend(count(body.len()));
    out.extend_from_slice(body);
    out
}

/// One property as version 5 gives it: a number, or a text, or two.
#[derive(Debug, PartialEq)]
struct Prop {
    is: u8,
    n: u32,
    a: String,
    b: String,
}

/// The properties that begin here, and where they end; none if they are cut
/// short.
fn properties(b: &[u8]) -> Option<(Vec<Prop>, usize)> {
    // (A length is read as that of a packet, whose first byte says its kind.)
    let number = |at: usize| -> Option<(usize, usize)> {
        let mut n = 0usize;
        for i in 0..4 {
            let x = *b.get(at + i)?;
            n |= ((x & 0x7f) as usize) << (7 * i);
            if x & 0x80 == 0 {
                return Some((n, at + i + 1));
            }
        }
        None
    };
    let (len, mut at) = number(0)?;
    let end = at + len;
    b.get(..end)?;
    let bytes = |at: usize, n: usize| b.get(at..at + n).filter(|_| at + n <= end);
    let whole = |at: usize, n: usize| {
        let v = bytes(at, n)?;
        Some((v.iter().fold(0u32, |a, x| a << 8 | *x as u32), at + n))
    };
    let words = |at: usize| {
        let (n, at) = whole(at, 2)?;
        let v = bytes(at, n as usize)?;
        Some((String::from_utf8_lossy(v).into_owned(), at + n as usize))
    };
    let mut all = vec![];
    while at < end {
        let mut p = Prop {
            is: b[at],
            n: 0,
            a: String::new(),
            b: String::new(),
        };
        at += 1;
        match p.is {
            0x01 | 0x17 | 0x19 | 0x24 | 0x25 | 0x28 | 0x29 | 0x2a => (p.n, at) = whole(at, 1)?,
            0x13 | 0x21 | 0x22 | 0x23 => (p.n, at) = whole(at, 2)?,
            0x02 | 0x11 | 0x18 | 0x27 => (p.n, at) = whole(at, 4)?,
            0x0b => {
                let (n, to) = number(at)?;
                (p.n, at) = (n as u32, to);
            }
            0x03 | 0x08 | 0x09 | 0x12 | 0x15 | 0x16 | 0x1a | 0x1c | 0x1f => (p.a, at) = words(at)?,
            OF_USER => {
                (p.a, at) = words(at)?;
                (p.b, at) = words(at)?;
            }
            _ => return None,
        }
        all.push(p);
    }
    Some((all, end))
}

fn with_length(props: Vec<u8>) -> Vec<u8> {
    let mut out = count(props.len());
    out.extend(props);
    out
}

/// Why version 5 says no, in words.
fn reason(code: u8, props: &[Prop]) -> String {
    let words = match code {
        0x80 => "it does not say why",
        0x81 | 0x82 => "it cannot read what it was sent",
        0x84 => "it does not speak MQTT 5: `mqtt://` is version 3.1.1",
        0x85 => "it does not take the name this program has there",
        0x86 => "it does not let this program in (its user, or its password)",
        0x87 => "it does not let this program do that",
        0x88 | 0x89 => "it cannot serve now",
        0x8b => "it shuts down",
        0x8e => "another program took this one's name there",
        0x8f | 0x90 => "it does not take this topic",
        0x95 => "the message is too large for it",
        0x97 | 0x9f => "a limit it sets is reached",
        0x99 => "the payload is not of the kind it says",
        0x9e => "it does not share a topic among several",
        _ => "it refuses",
    };
    match props.iter().find(|p| p.is == WHY && !p.a.is_empty()) {
        Some(p) => format!("{words}: \"{}\" ({code:#04x})", p.a),
        None => format!("{words} ({code:#04x})"),
    }
}

/// How long the packet is that begins here, with its head; none if that is
/// not known yet.
fn length(b: &[u8]) -> Result<Option<(usize, usize)>, String> {
    let mut n = 0usize;
    for i in 0..4 {
        let Some(x) = b.get(1 + i) else {
            return Ok(None);
        };
        n |= ((x & 0x7f) as usize) << (7 * i);
        if x & 0x80 == 0 {
            return Ok(Some((2 + i, n)));
        }
    }
    Err("a packet of no length: this is not MQTT".into())
}

/// The next packet: its first byte, and what it holds.
fn read(line: &mut Line, wait: Duration) -> Result<Option<(u8, Vec<u8>)>, String> {
    let whole = |b: &[u8]| Ok(length(b)?.map(|(head, n)| head + n));
    let Some(p) = line.piece(wait, whole)? else {
        return Ok(None);
    };
    let (head, _) = length(&p)?.expect("it is whole");
    Ok(Some((p[0], p[head..].to_vec())))
}

/// What a broker says of itself at the greeting.
struct Greeted {
    /// How often it wants a sign of life.
    alive: Duration,
    largest: Option<usize>,
}

fn open(a: &Address, id: &str, keep: bool, alive: Duration) -> Result<(Line, Greeted), String> {
    let mut line = a.connect()?;
    let five = a.kind == Kind::Mqtt5;
    let mut flags = if keep { 0 } else { 0x02 };
    let mut rest = text(id);
    if let Some(u) = &a.user {
        flags |= 0x80;
        rest.extend(text(u));
        if let Some(p) = &a.password {
            flags |= 0x40;
            rest.extend(text(p));
        }
    } else if a.password.is_some() {
        return Err(
            "a password with no user: write `user:password` in the variable of `key:`".into(),
        );
    }
    let mut body = text("MQTT");
    body.push(if five { 5 } else { 4 });
    body.push(flags);
    body.extend((alive.as_secs() as u16).to_be_bytes());
    if five {
        // A session is kept for as long as the broker keeps one, as version
        // 3.1.1 has it; one that only sends ends with its connection.
        let mut props = vec![];
        if keep {
            props.push(KEPT_FOR);
            props.extend(u32::MAX.to_be_bytes());
        }
        body.extend(with_length(props));
    }
    body.extend(rest);
    line.send(&packet(CONNECT, &body))?;
    let mut greeted = Greeted {
        alive,
        largest: None,
    };
    match read(&mut line, ANSWER)? {
        Some((CONNACK, b)) if five && b.len() > 2 => {
            let (props, _) = properties(&b[2..]).unwrap_or_default();
            if b[1] >= 0x80 {
                return Err(format!("{}: {}", line.host, reason(b[1], &props)));
            }
            for p in &props {
                match p.is {
                    ALIVE_FOR if p.n > 0 => greeted.alive = Duration::from_secs(p.n as u64),
                    LARGEST => greeted.largest = Some(p.n as usize),
                    _ => {}
                }
            }
            Ok((line, greeted))
        }
        Some((CONNACK, b)) if five && b.len() == 2 => Err(match b[1] {
            0x80.. => format!("{}: {}", line.host, reason(b[1], &[])),
            _ => format!(
                "{}: it does not speak MQTT 5: `mqtt://` is version 3.1.1",
                line.host
            ),
        }),
        Some((CONNACK, b)) if b.len() == 2 => match b[1] {
            0 => Ok((line, greeted)),
            1 => Err(format!("{}: it does not speak MQTT 3.1.1", line.host)),
            2 => Err(format!("{}: it does not take the name `{id}`", line.host)),
            3 => Err(format!("{}: it says that it cannot serve now", line.host)),
            4 | 5 => Err(format!(
                "{}: it does not let this program in (its user, or its password)",
                line.host
            )),
            n => Err(format!("{}: it refuses the connection ({n})", line.host)),
        },
        Some(_) => Err(format!(
            "{}: it does not answer as an MQTT broker does",
            line.host
        )),
        None => Err(format!("{}: no answer to the greeting", line.host)),
    }
}

pub struct Sending {
    line: Line,
    next: u16,
    five: bool,
    largest: Option<usize>,
}

impl Sending {
    pub fn open(a: &Address, who: &Who) -> Result<Sending, String> {
        let id = format!("{}-out", who.own);
        let (line, greeted) = open(a, &id, false, Duration::ZERO)?;
        Ok(Sending {
            line,
            next: 0,
            five: a.kind == Kind::Mqtt5,
            largest: greeted.largest,
        })
    }
}

/// What goes beside a message in version 5: an event's attributes under
/// their own names, as CloudEvents has it for this protocol.
fn beside(m: &Out) -> Vec<u8> {
    let mut props = vec![];
    let whose = m.own("correlation-id", |_| true);
    // (A broker ends the connection at a topic that is none.)
    let reply = m.own("reply-to", |v| !v.contains(['+', '#', '\0']));
    for (place, own) in [(CORRELATION, whose), (REPLY_TO, reply)] {
        if let Some((_, v)) = own {
            props.push(place);
            props.extend(text(v));
        }
    }
    for (at, (k, v)) in m.headers.iter().enumerate() {
        if [whose, reply].iter().flatten().any(|(own, _)| *own == at) {
            continue;
        }
        if k == "content-type" {
            props.push(CONTENT_TYPE);
            props.extend(text(v));
            continue;
        }
        props.push(OF_USER);
        props.extend(text(k.strip_prefix("ce-").unwrap_or(k)));
        props.extend(text(v));
    }
    let has = |n: &str| (m.headers.iter()).any(|(k, _)| k.strip_prefix("ce-").unwrap_or(k) == n);
    if let Some(k) = m.key.filter(|_| !has("partitionkey")) {
        props.push(OF_USER);
        props.extend(text("partitionkey"));
        props.extend(text(k));
    }
    with_length(props)
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        self.next = self.next.checked_add(1).unwrap_or(1);
        let mut body = text(m.to);
        body.extend(self.next.to_be_bytes());
        if self.five {
            body.extend(beside(m));
        }
        body.extend_from_slice(m.body);
        let all = packet(PUBLISH | 0x02, &body);
        if self.largest.is_some_and(|n| all.len() > n) {
            return Err(Not::Refused(format!(
                "it is of {} bytes, and {} takes {} at most",
                all.len(),
                self.line.host,
                self.largest.unwrap_or(0)
            )));
        }
        self.line.send(&all).map_err(Not::Yet)?;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match read(&mut self.line, left).map_err(Not::Yet)? {
                Some((PUBACK, b)) if b.starts_with(&self.next.to_be_bytes()) => {
                    let code = b.get(2).copied().unwrap_or(0);
                    if !self.five || code < 0x80 {
                        return Ok(());
                    }
                    let (props, _) = properties(&b[3..]).unwrap_or_default();
                    let why = reason(code, &props);
                    return Err(match code {
                        0x90 | 0x95 | 0x99 => Not::Refused(why),
                        _ => Not::Yet(format!("\"{}\": {why}", m.to)),
                    });
                }
                Some((BYE, b)) if self.five => {
                    return Err(Not::Yet(ended(&self.line.host, &b)));
                }
                Some(_) => {}
                None => {
                    return Err(Not::Yet(format!(
                        "{}: it does not say that it has the message",
                        self.line.host
                    )))
                }
            }
        }
    }
}

/// The broker of version 5 says why it ends a connection.
fn ended(host: &str, b: &[u8]) -> String {
    let (props, _) = b.get(1..).and_then(properties).unwrap_or_default();
    match b.first() {
        Some(code) if *code >= 0x80 => {
            format!("{host}: it ended the connection: {}", reason(*code, &props))
        }
        _ => format!("{host}: it ended the connection"),
    }
}

pub struct Hearing {
    line: Line,
    five: bool,
    alive: Duration,
    said: Instant,
    /// When a sign of life was asked for and has not come.
    asked: Option<Instant>,
    note: Option<String>,
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let five = a.kind == Kind::Mqtt5;
        let (mut line, greeted) = open(a, &who.own, true, ALIVE)?;
        let mut body = 1u16.to_be_bytes().to_vec();
        if five {
            body.push(0);
        }
        for t in topics {
            match &who.group {
                // Those of one group share what comes (`$share`).
                Some(g) if !t.starts_with("$share/") => {
                    body.extend(text(&format!("$share/{g}/{t}")))
                }
                _ => body.extend(text(t)),
            }
            body.push(1);
        }
        line.send(&packet(SUBSCRIBE, &body))?;
        // What was kept for this name may come before the answer: it stays in
        // the buffer of the ones not taken, in its order.
        let mut early = vec![];
        let until = Instant::now() + ANSWER;
        let codes = loop {
            let left = until.saturating_duration_since(Instant::now());
            match read(&mut line, left)? {
                Some((SUBACK, b)) if five => {
                    let (props, at) = (b.get(2..).and_then(properties)).unwrap_or((vec![], 0));
                    let codes = b.get(2 + at..).unwrap_or(&[]).to_vec();
                    let bad = topics.iter().zip(&codes).find(|(_, c)| **c >= 0x80);
                    if let Some((t, c)) = bad {
                        return Err(format!("{}: \"{t}\": {}", line.host, reason(*c, &props)));
                    }
                    break codes;
                }
                Some((SUBACK, b)) if b.len() == 2 + topics.len() => break b[2..].to_vec(),
                Some((BYE, b)) if five => return Err(ended(&line.host, &b)),
                Some(p) => early.push(p),
                None => return Err(format!("{}: no answer to `hear`", line.host)),
            }
        };
        if let Some((t, _)) = topics.iter().zip(&codes).find(|(_, c)| **c == 0x80) {
            return Err(format!(
                "{}: it does not let this program hear \"{t}\"",
                line.host
            ));
        }
        let note = topics.iter().zip(&codes).find(|(_, c)| **c == 0).map(|(t, _)| {
            format!("the broker gives what is sent to \"{t}\" at most once: what comes while this server is down is lost")
        });
        let mut back = vec![];
        for (kind, body) in early {
            back.extend(packet(kind, &body));
        }
        line.put_back(&back);
        Ok(Hearing {
            line,
            five,
            alive: greeted.alive.clamp(Duration::from_secs(2), ALIVE),
            said: Instant::now(),
            asked: None,
            note,
        })
    }
}

/// What stood beside a message, as the headers of every broker are given. In
/// an event's message every property is an attribute of it.
fn beside_it(props: Vec<Prop>) -> HashMap<String, String> {
    let event = (props.iter()).any(|p| p.is == OF_USER && p.a == "specversion");
    let mut all = HashMap::new();
    for p in props {
        match p.is {
            CONTENT_TYPE => all.insert("content-type".into(), p.a),
            CORRELATION => all.insert("correlation-id".into(), p.a),
            REPLY_TO => all.insert("reply-to".into(), p.a),
            OF_USER if event && p.a != "partitionkey" => {
                all.insert(format!("ce-{}", p.a.to_ascii_lowercase()), p.b)
            }
            OF_USER => all.insert(header_name(&p.a), p.b),
            _ => None,
        };
    }
    all
}

impl Drop for Hearing {
    fn drop(&mut self) {
        let _ = self.line.send(&packet(BYE, &[]));
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let until = Instant::now() + wait;
        loop {
            if self.asked.is_some_and(|t| t.elapsed() > self.alive) {
                return Err(format!("{}: it does not answer any more", self.line.host));
            }
            if self.said.elapsed() > self.alive / 2 {
                self.line.send(&packet(PING, &[]))?;
                self.said = Instant::now();
                self.asked.get_or_insert_with(Instant::now);
            }
            let left = until.saturating_duration_since(Instant::now());
            let Some((kind, b)) = read(&mut self.line, left.min(self.alive / 2))? else {
                if until <= Instant::now() {
                    return Ok(None);
                }
                continue;
            };
            self.asked = None;
            if self.five && kind == BYE {
                return Err(ended(&self.line.host, &b));
            }
            if kind & 0xf0 != PUBLISH {
                continue;
            }
            let bad = || format!("{}: a message that is cut short", self.line.host);
            let n = b
                .get(..2)
                .map(|x| u16::from_be_bytes([x[0], x[1]]) as usize)
                .ok_or_else(bad)?;
            let topic = b.get(2..2 + n).ok_or_else(bad)?;
            let topic = String::from_utf8_lossy(topic).into_owned();
            let mut at = 2 + n;
            let mut mark = Mark::None;
            if kind & 0x06 != 0 {
                let p = b.get(at..at + 2).ok_or_else(bad)?;
                mark = Mark::Number(u16::from_be_bytes([p[0], p[1]]) as u64);
                at += 2;
            }
            let mut headers = HashMap::new();
            if self.five {
                let (props, n) = b.get(at..).and_then(properties).ok_or_else(bad)?;
                headers = beside_it(props);
                at += n;
            }
            let body = b[at..].to_vec();
            // A topic's last word, kept by the broker, is given again each
            // time somebody listens: it is one message for as long as it says
            // the same.
            let kept = kind & 0x01 == 1;
            let id = kept.then(|| {
                let said = serde_json::json!([topic, String::from_utf8_lossy(&body)]);
                format!("kept {}", crate::events::hash_of(&said))
            });
            return Ok(Some(Came {
                topic,
                key: headers.remove("partitionkey"),
                by: None,
                id,
                headers,
                body,
                mark,
            }));
        }
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        if let Mark::Number(n) = m {
            self.line
                .send(&packet(PUBACK, &(*n as u16).to_be_bytes()))?;
            self.said = Instant::now();
        }
        Ok(())
    }

    fn note(&self) -> Option<String> {
        self.note.clone()
    }
}

/// `$share/desks/orders/#`: what is shared among those who say `desks`.
fn own(filter: &str) -> &str {
    match filter.strip_prefix("$share/") {
        Some(rest) => rest.split_once('/').map_or("", |(_, f)| f),
        None => filter,
    }
}

/// Whether a filter names a topic: `+` is any one level, `#` all below.
pub fn fits(filter: &str, topic: &str) -> bool {
    let f = own(filter);
    // What the broker says of itself is heard by who asks for it.
    if topic.starts_with('$') && !f.starts_with('$') {
        return false;
    }
    let mut topic = topic.split('/');
    for level in f.split('/') {
        match (level, topic.next()) {
            ("#", _) => return true,
            ("+", Some(_)) => {}
            (l, Some(t)) if l == t => {}
            _ => return false,
        }
    }
    topic.next().is_none()
}

pub fn bad_filter(filter: &str) -> Option<String> {
    let f = own(filter);
    if f.is_empty() {
        return Some(
            "`$share/` is followed by a name and the topic: `$share/desks/orders/#`".into(),
        );
    }
    let levels: Vec<&str> = f.split('/').collect();
    let last = levels.len() - 1;
    levels.iter().enumerate().find_map(|(i, l)| match *l {
        "#" if i == last => None,
        "+" => None,
        l if l.contains(['+', '#']) => Some(
            "`+` stands for one whole level of a topic, and `#`, at its end, for all below: `parcels/+/arrived`, `parcels/#`".into(),
        ),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_names_its_topics() {
        for (f, t, yes) in [
            ("a/b", "a/b", true),
            ("a/+", "a/b", true),
            ("a/+", "a/b/c", false),
            ("a/#", "a/b/c", true),
            ("a/#", "a", true),
            ("#", "a/b", true),
            ("#", "$SYS/x", false),
            ("$SYS/#", "$SYS/x", true),
            ("+/b", "/b", true),
            ("$share/desk/a/+", "a/b", true),
            ("a", "a/b", false),
        ] {
            assert_eq!(fits(f, t), yes, "{f} {t}");
        }
    }

    #[test]
    fn a_length_is_written_and_read() {
        for n in [0usize, 1, 127, 128, 16_383, 16_384, 300_000] {
            let p = packet(0x30, &vec![7; n]);
            let (head, m) = length(&p).unwrap().unwrap();
            assert_eq!((head + m, m), (p.len(), n));
        }
        assert!(length(&[0x30, 0x80]).unwrap().is_none());
        assert!(length(&[0x30, 0xff, 0xff, 0xff, 0xff]).is_err());
    }

    #[test]
    fn properties_are_read_as_version_5_has_them() {
        let mut p = vec![0x01, 1, 0x0b, 0x80, 0x01, CONTENT_TYPE];
        p.extend(text("text/plain"));
        for (k, v) in [("specversion", "1.0"), ("type", "x.y"), ("type", "x.z")] {
            p.push(OF_USER);
            p.extend(text(k));
            p.extend(text(v));
        }
        let mut b = with_length(p);
        let end = b.len();
        b.extend(b"body");
        let (all, at) = properties(&b).unwrap();
        assert_eq!((all.len(), at), (6, end));
        assert_eq!(all[1].n, 128);
        let h = beside_it(all);
        assert_eq!(h["ce-type"], "x.z");
        assert!(!h.contains_key("correlation-id"));
        // Two that have a place of their own, sent and read again.
        let sent = |reply: &str| {
            let heads = [
                ("x-shop", "7"),
                ("Correlation-Id", "c-9"),
                ("reply-to", reply),
            ];
            let heads = heads.map(|(k, v)| (k.to_string(), v.to_string()));
            let m = Out {
                to: "t",
                key: None,
                id: "i",
                headers: &heads,
                body: b"",
            };
            properties(&beside(&m)).unwrap().0
        };
        let props = sent("desk/answers");
        let users = props.iter().filter(|p| p.is == OF_USER).count();
        assert_eq!((props.len(), users), (3, 1), "{props:?}");
        let read = beside_it(props);
        assert_eq!(read["correlation-id"], "c-9");
        assert_eq!(
            (&*read["reply-to"], &*read["x-shop"]),
            ("desk/answers", "7")
        );
        // One that is no topic goes as any other header.
        let props = sent("desk/#");
        assert_eq!(props.iter().filter(|p| p.is == OF_USER).count(), 2);
        assert_eq!(beside_it(props)["reply-to"], "desk/#");
        assert_eq!(h["content-type"], "text/plain");
        // Cut short anywhere, it is none: nothing is read past its end.
        for n in 0..end {
            assert!(properties(&b[..n]).is_none(), "{n}");
        }
        for bad in [&[2u8, 0x01][..], &[3, 0x03, 0, 9, 1, 1, 1], &[1, 0x7f]] {
            assert!(properties(bad).is_none(), "{bad:?}");
        }
        assert_eq!(properties(&[0]).unwrap(), (vec![], 1));
    }
}
