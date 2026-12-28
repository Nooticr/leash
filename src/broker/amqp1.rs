//! AMQP 1.0, which Azure Service Bus, ActiveMQ, Artemis, Qpid and IBM MQ
//! speak. (RabbitMQ's own protocol is 0-9-1: `super::amqp`.)
//!
//! A place is what the broker calls an address: a queue, a topic, a
//! `topic/Subscriptions/desk`. A message is sent and heard at least once.
//!
//! ```text
//! url: "amqp1s://shop.servicebus.windows.net"
//! key: BUS_KEY                              // name:key, or user:password
//! ```

use super::{header_name, Address, Came, Hearer, Line, Mark, Not, Out, Sender, Who, ANSWER};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const OPEN: u64 = 0x10;
const BEGIN: u64 = 0x11;
const ATTACH: u64 = 0x12;
const FLOW: u64 = 0x13;
const TRANSFER: u64 = 0x14;
const DISPOSITION: u64 = 0x15;
const DETACH: u64 = 0x16;
const END: u64 = 0x17;
const CLOSE: u64 = 0x18;
const ERROR: u64 = 0x1d;
const ACCEPTED: u64 = 0x24;
const REJECTED: u64 = 0x25;
const RELEASED: u64 = 0x26;
const SOURCE: u64 = 0x28;
const TARGET: u64 = 0x29;
const MECHANISMS: u64 = 0x40;
const INIT: u64 = 0x41;
const OUTCOME: u64 = 0x44;

/// The largest frame taken. A message is of as many as it needs.
const FRAME: u32 = 64 * 1024;
/// How long either side may say nothing.
const ALIVE: Duration = Duration::from_secs(60);
/// How many messages are fetched ahead.
const AHEAD: u32 = 16;
/// How deep a value may be.
const DEEP: usize = 32;

/// A value as the protocol writes one. A number keeps its width: a field is
/// of one.
#[derive(Debug, Clone, PartialEq)]
enum V {
    Null,
    Bool(bool),
    Ubyte(u8),
    Ushort(u16),
    Uint(u32),
    Ulong(u64),
    Int(i64),
    Float(f64),
    Text(String),
    Symbol(String),
    Bytes(Vec<u8>),
    List(Vec<V>),
    Map(Vec<(V, V)>),
    /// What has a kind of its own: its descriptor's number, and the value.
    Of(u64, Box<V>),
    /// One that nothing here reads: a decimal, a character.
    Other,
}

impl V {
    fn n(&self) -> Option<u64> {
        match self {
            V::Ubyte(n) => Some(*n as u64),
            V::Ushort(n) => Some(*n as u64),
            V::Uint(n) => Some(*n as u64),
            V::Ulong(n) => Some(*n),
            V::Int(n) => u64::try_from(*n).ok(),
            _ => None,
        }
    }

    fn text(&self) -> Option<String> {
        match self {
            V::Text(s) | V::Symbol(s) => Some(s.clone()),
            V::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
            V::Bool(b) => Some(b.to_string()),
            V::Int(n) => Some(n.to_string()),
            V::Float(n) => Some(json!(n).to_string()),
            v => v.n().map(|n| n.to_string()),
        }
    }

    fn json(&self) -> Value {
        match self {
            V::Null | V::Other => Value::Null,
            V::Bool(b) => json!(b),
            V::Int(n) => json!(n),
            V::Float(n) => json!(n),
            V::List(all) => all.iter().map(V::json).collect(),
            V::Map(all) => {
                let all = all.iter();
                let all = all.filter_map(|(k, v)| Some((k.text()?, v.json())));
                Value::Object(all.collect())
            }
            V::Of(_, v) => v.json(),
            v => match v.n() {
                Some(n) => json!(n),
                None => json!(v.text()),
            },
        }
    }

    fn fields(self) -> Vec<V> {
        match self {
            V::List(all) => all,
            V::Of(_, v) => v.fields(),
            _ => vec![],
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        let sized = |out: &mut Vec<u8>, small: u8, big: u8, b: &[u8]| {
            match u8::try_from(b.len()) {
                Ok(n) => out.extend([small, n]),
                Err(_) => {
                    out.push(big);
                    out.extend((b.len() as u32).to_be_bytes());
                }
            }
            out.extend_from_slice(b);
        };
        match self {
            V::Null | V::Other => out.push(0x40),
            V::Bool(true) => out.push(0x41),
            V::Bool(false) => out.push(0x42),
            V::Ubyte(n) => out.extend([0x50, *n]),
            V::Ushort(n) => {
                out.push(0x60);
                out.extend(n.to_be_bytes());
            }
            V::Uint(n) => {
                out.push(0x70);
                out.extend(n.to_be_bytes());
            }
            V::Ulong(n) => {
                out.push(0x80);
                out.extend(n.to_be_bytes());
            }
            V::Int(n) => {
                out.push(0x81);
                out.extend(n.to_be_bytes());
            }
            V::Float(n) => {
                out.push(0x82);
                out.extend(n.to_be_bytes());
            }
            V::Text(s) => sized(out, 0xa1, 0xb1, s.as_bytes()),
            V::Symbol(s) => sized(out, 0xa3, 0xb3, s.as_bytes()),
            V::Bytes(b) => sized(out, 0xa0, 0xb0, b),
            V::List(all) => {
                let mut b = (all.len() as u32).to_be_bytes().to_vec();
                all.iter().for_each(|v| v.write(&mut b));
                out.push(0xd0);
                out.extend((b.len() as u32).to_be_bytes());
                out.extend(b);
            }
            V::Map(all) => {
                let mut b = (all.len() as u32 * 2).to_be_bytes().to_vec();
                for (k, v) in all {
                    k.write(&mut b);
                    v.write(&mut b);
                }
                out.push(0xd1);
                out.extend((b.len() as u32).to_be_bytes());
                out.extend(b);
            }
            V::Of(code, v) => {
                out.extend([0x00, 0x53, *code as u8]);
                v.write(out);
            }
        }
    }
}

/// Reads values, one after another. None where it is cut short, or is none.
struct Reader<'b> {
    b: &'b [u8],
    at: usize,
}

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        let b = self.b.get(self.at..end)?;
        self.at = end;
        Some(b)
    }

    fn number(&mut self, n: usize) -> Option<u64> {
        let b = self.bytes(n)?;
        Some(b.iter().fold(0, |a, x| a << 8 | *x as u64))
    }

    fn value(&mut self, deep: usize) -> Option<V> {
        if deep > DEEP {
            return None;
        }
        let code = self.number(1)? as u8;
        if code != 0 {
            return self.of(code, deep);
        }
        // What has a kind: its name is a number, or a word.
        let kind = match self.value(deep + 1)? {
            V::Symbol(s) => named(&s),
            v => v.n().unwrap_or(0),
        };
        Some(V::Of(kind, Box::new(self.value(deep + 1)?)))
    }

    fn of(&mut self, code: u8, deep: usize) -> Option<V> {
        let signed = |n: u64, bytes: u32| (n << (64 - 8 * bytes)) as i64 >> (64 - 8 * bytes);
        Some(match code {
            0x40 => V::Null,
            0x41 => V::Bool(true),
            0x42 => V::Bool(false),
            0x56 => V::Bool(self.number(1)? != 0),
            0x50 => V::Ubyte(self.number(1)? as u8),
            0x60 => V::Ushort(self.number(2)? as u16),
            0x43 => V::Uint(0),
            0x52 => V::Uint(self.number(1)? as u32),
            0x70 => V::Uint(self.number(4)? as u32),
            0x44 => V::Ulong(0),
            0x53 => V::Ulong(self.number(1)?),
            0x80 => V::Ulong(self.number(8)?),
            0x51 | 0x54 | 0x55 => V::Int(signed(self.number(1)?, 1)),
            0x61 => V::Int(signed(self.number(2)?, 2)),
            0x71 => V::Int(signed(self.number(4)?, 4)),
            0x81 => V::Int(self.number(8)? as i64),
            // A moment, in milliseconds.
            0x83 => {
                let at = self.number(8)? as i64;
                let at = chrono::DateTime::from_timestamp_millis(at)?;
                V::Text(at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true))
            }
            0x72 => V::Float(f32::from_bits(self.number(4)? as u32) as f64),
            0x82 => V::Float(f64::from_bits(self.number(8)?)),
            0x98 => {
                let b = self.bytes(16)?;
                let h: String = b.iter().map(|b| format!("{b:02x}")).collect();
                let parts = [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]];
                V::Text(parts.join("-"))
            }
            0x73 | 0x74 => self.bytes(4).map(|_| V::Other)?,
            0x84 => self.bytes(8).map(|_| V::Other)?,
            0x94 => self.bytes(16).map(|_| V::Other)?,
            0xa0 | 0xb0 | 0xa1 | 0xb1 | 0xa3 | 0xb3 => {
                let n = self.number(if code < 0xb0 { 1 } else { 4 })? as usize;
                let b = self.bytes(n)?;
                match code & 0x0f {
                    0 => V::Bytes(b.to_vec()),
                    1 => V::Text(String::from_utf8_lossy(b).into_owned()),
                    _ => V::Symbol(String::from_utf8_lossy(b).into_owned()),
                }
            }
            0x45 => V::List(vec![]),
            0xc0 | 0xd0 | 0xc1 | 0xd1 => {
                let wide = if code < 0xd0 { 1 } else { 4 };
                let size = self.number(wide)? as usize;
                let end = self.at.checked_add(size).filter(|e| *e <= self.b.len())?;
                let n = self.number(wide)?;
                let mut all = vec![];
                for _ in 0..n {
                    if self.at >= end {
                        return None;
                    }
                    all.push(self.value(deep + 1)?);
                }
                self.at = end;
                match code & 0x0f {
                    0 => V::List(all),
                    _ => {
                        let mut all = all.into_iter();
                        let mut pairs = vec![];
                        while let Some(k) = all.next() {
                            pairs.push((k, all.next()?));
                        }
                        V::Map(pairs)
                    }
                }
            }
            // Several of one kind, which is said once.
            0xe0 | 0xf0 => {
                let wide = if code == 0xe0 { 1 } else { 4 };
                let size = self.number(wide)? as usize;
                let end = self.at.checked_add(size).filter(|e| *e <= self.b.len())?;
                let n = self.number(wide)?;
                let mut kind = self.number(1)? as u8;
                if kind == 0 {
                    self.value(deep + 1)?;
                    kind = self.number(1)? as u8;
                }
                let mut all = vec![];
                // (One that takes no room may say it has any number.)
                for _ in 0..n.min(size as u64) {
                    all.push(self.of(kind, deep + 1)?);
                }
                self.at = end;
                V::List(all)
            }
            _ => return None,
        })
    }
}

/// The number of a kind that is named by its word.
fn named(word: &str) -> u64 {
    match word {
        "amqp:accepted:list" => ACCEPTED,
        "amqp:rejected:list" => REJECTED,
        "amqp:released:list" => RELEASED,
        "amqp:error:list" => ERROR,
        "amqp:header:list" => 0x70,
        "amqp:delivery-annotations:map" => 0x71,
        "amqp:message-annotations:map" => 0x72,
        "amqp:properties:list" => 0x73,
        "amqp:application-properties:map" => 0x74,
        "amqp:data:binary" => 0x75,
        "amqp:amqp-sequence:list" => 0x76,
        "amqp:amqp-value:*" => 0x77,
        "amqp:footer:map" => 0x78,
        _ => 0,
    }
}

fn said(code: u64, fields: Vec<V>) -> Vec<u8> {
    let mut out = vec![];
    V::Of(code, Box::new(V::List(fields))).write(&mut out);
    out
}

fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend([2, kind, 0, 0]);
    out.extend_from_slice(body);
    out
}

/// What an error says: its name, and the words.
fn error(v: Option<&V>) -> Option<(String, String)> {
    let V::Of(_, list) = v? else { return None };
    let V::List(f) = &**list else { return None };
    let name = f.first()?.text()?;
    let words = f.get(1).and_then(V::text).unwrap_or_default();
    Some((name, words))
}

fn why(e: Option<(String, String)>) -> String {
    match e {
        Some((name, words)) if words.is_empty() => name,
        Some((name, words)) => format!("{words} ({name})"),
        None => "it does not say why".into(),
    }
}

/// One frame: what it is, its fields, and what stands after them.
type Said = (u64, Vec<V>, Vec<u8>);

struct Talk {
    line: Line,
    /// The largest frame the other side takes.
    largest: usize,
    /// How often it wants to hear something.
    idle: Duration,
    spoke: Instant,
    heard: Instant,
    /// How many transfers it takes now, and what was sent and has come.
    window: u32,
    sent: u32,
    came: u32,
}

impl Talk {
    fn open(a: &Address, id: &str) -> Result<Talk, String> {
        let mut line = a.connect()?;
        line.most = FRAME as usize + 1024;
        let host = line.host.clone();
        // Who asks, first.
        line.send(b"AMQP\x03\x01\x00\x00")?;
        let head = |line: &mut Line, want: u8| -> Result<(), String> {
            let got = line.piece(ANSWER, |b| Ok((b.len() >= 8).then_some(8)))?;
            match got.as_deref() {
                Some([b'A', b'M', b'Q', b'P', kind, 1, 0, 0]) if *kind == want => Ok(()),
                Some([b'A', b'M', b'Q', b'P', _, 0, 9, 1]) => Err(format!(
                    "{host}: it speaks AMQP 0-9-1, and not 1.0: its address begins with `amqp://`"
                )),
                Some(_) => Err(format!(
                    "{host}: it does not answer as an AMQP 1.0 broker does"
                )),
                None => Err(format!("{host}: no answer to the greeting")),
            }
        };
        head(&mut line, 3)?;
        let mut t = Talk {
            line,
            largest: 512,
            idle: Duration::MAX,
            spoke: Instant::now(),
            heard: Instant::now(),
            window: 0,
            sent: 0,
            came: 0,
        };
        let offered = t.wants(1, MECHANISMS)?;
        let offered: Vec<String> = match offered.0.into_iter().next() {
            Some(V::List(all)) => all.iter().filter_map(V::text).collect(),
            Some(v) => v.text().into_iter().collect(),
            None => vec![],
        };
        let (way, first) = match (&a.user, &a.password) {
            (Some(u), p) => ("PLAIN", format!("\0{u}\0{}", p.as_deref().unwrap_or(""))),
            (None, _) => ("ANONYMOUS", "leash".to_string()),
        };
        if !offered.iter().any(|o| o == way) {
            return Err(match way {
                "PLAIN" => format!("{host}: it takes no user and password (it offers {})", offered.join(", ")),
                _ => format!("{host}: it lets nobody in without a user: write `user:password` in the variable of `key:`"),
            });
        }
        let init = vec![
            V::Symbol(way.into()),
            V::Bytes(first.into_bytes()),
            V::Text(bare(&host).into()),
        ];
        t.line.send(&frame(1, &said(INIT, init)))?;
        if t.wants(1, OUTCOME)?.0.first().and_then(V::n) != Some(0) {
            return Err(format!(
                "{host}: it does not let this program in (its user, or its password)"
            ));
        }
        t.line.send(b"AMQP\x00\x01\x00\x00")?;
        head(&mut t.line, 0)?;
        t.say(OPEN, open_fields(id, bare(&host)))?;
        let begin = vec![
            V::Null,
            V::Uint(0),
            V::Uint(i32::MAX as u32),
            V::Uint(i32::MAX as u32),
        ];
        t.say(BEGIN, begin)?;
        let (opened, _) = t.wants(0, OPEN)?;
        if let Some(n) = opened.get(2).and_then(V::n) {
            t.largest = (n as usize).clamp(512, 1024 * 1024);
        } else {
            t.largest = 1024 * 1024;
        }
        if let Some(ms) = opened.get(4).and_then(V::n).filter(|n| *n > 0) {
            t.idle = Duration::from_millis(ms / 2);
        }
        let (begun, _) = t.wants(0, BEGIN)?;
        t.came = begun.get(1).and_then(V::n).unwrap_or(0) as u32;
        t.window = begun.get(2).and_then(V::n).unwrap_or(0) as u32;
        Ok(t)
    }

    fn say(&mut self, code: u64, fields: Vec<V>) -> Result<(), String> {
        self.spoke = Instant::now();
        self.line.send(&frame(0, &said(code, fields)))
    }

    /// The next thing it says, or none in this time. What ends the
    /// connection is why.
    fn next(&mut self, wait: Duration) -> Result<Option<Said>, String> {
        let until = Instant::now() + wait;
        loop {
            if self.spoke.elapsed() >= self.idle {
                self.line.send(&frame(0, &[]))?;
                self.spoke = Instant::now();
            }
            if self.heard.elapsed() > ALIVE * 2 {
                return Err(format!("{}: it does not answer any more", self.line.host));
            }
            let left = until.saturating_duration_since(Instant::now());
            let turn = self.idle.saturating_sub(self.spoke.elapsed());
            let turn = turn.max(Duration::from_millis(1));
            let Some((_, got)) = self.read(left.min(turn))? else {
                if until <= Instant::now() {
                    return Ok(None);
                }
                continue;
            };
            self.heard = Instant::now();
            let Some((code, f, rest)) = got else { continue };
            match code {
                CLOSE | END => {
                    let e = why(error(f.first()));
                    return Err(format!("{}: it ended the connection: {e}", self.line.host));
                }
                FLOW => {
                    let n = |i: usize| f.get(i).and_then(V::n).unwrap_or(0) as u32;
                    self.window = n(0).wrapping_add(n(1)).wrapping_sub(self.sent);
                    // It asks how far this side is.
                    if matches!(f.get(9), Some(V::Bool(true)))
                        && f.get(4).is_none_or(|h| *h == V::Null)
                    {
                        let all = self.flow();
                        self.say(FLOW, all)?;
                    }
                }
                TRANSFER => self.came = self.came.wrapping_add(1),
                _ => {}
            }
            return Ok(Some((code, f, rest)));
        }
    }

    /// The part of a flow that is of the session.
    fn flow(&self) -> Vec<V> {
        vec![
            V::Uint(self.came),
            V::Uint(i32::MAX as u32),
            V::Uint(self.sent),
            V::Uint(i32::MAX as u32),
        ]
    }

    /// One frame: its kind, and what it says; an empty one says nothing.
    #[allow(clippy::type_complexity)]
    fn read(&mut self, wait: Duration) -> Result<Option<(u8, Option<Said>)>, String> {
        let bad =
            |line: &Line| format!("{}: a frame that is none: this is not AMQP 1.0", line.host);
        let whole = |b: &[u8]| {
            Ok(b.get(..4)
                .map(|n| u32::from_be_bytes([n[0], n[1], n[2], n[3]]) as usize))
        };
        let Some(p) = self.line.piece(wait, whole)? else {
            return Ok(None);
        };
        let from = p.get(4).map_or(0, |d| *d as usize * 4);
        if from < 8 || from > p.len() {
            return Err(bad(&self.line));
        }
        if from == p.len() {
            return Ok(Some((p[5], None)));
        }
        let mut r = Reader { b: &p, at: from };
        match r.value(0) {
            Some(V::Of(code, v)) => {
                let rest = p[r.at..].to_vec();
                Ok(Some((p[5], Some((code, v.fields(), rest)))))
            }
            _ => Err(bad(&self.line)),
        }
    }

    /// This, which has to come next.
    fn wants(&mut self, kind: u8, code: u64) -> Result<(Vec<V>, Vec<u8>), String> {
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.read(left)? {
                Some((k, Some((c, f, rest)))) if k == kind && c == code => return Ok((f, rest)),
                Some((_, Some((CLOSE, f, _)))) => {
                    return Err(format!("{}: {}", self.line.host, why(error(f.first()))))
                }
                // (It opens, and closes at once to say why it does not.)
                Some((_, Some((OPEN, _, _)))) | Some((_, None)) => {}
                Some(_) => {
                    return Err(format!(
                        "{}: it does not answer as an AMQP 1.0 broker does",
                        self.line.host
                    ))
                }
                None => return Err(format!("{}: no answer to the greeting", self.line.host)),
            }
        }
    }

    /// Joins a place, to send there or to hear it. What it answers: the
    /// fields of its own word.
    fn attach(&mut self, handle: u32, name: &str, hears: bool, at: &str) -> Result<Vec<V>, No> {
        let web = |m: String| (String::new(), m);
        let kept = hears && is_shared_out(at);
        let source = match hears {
            false => V::Of(SOURCE, Box::new(V::List(vec![]))),
            true => {
                let mut f = vec![V::Text(at.into())];
                if kept {
                    // What a topic sends is kept for this name while nobody
                    // listens.
                    f.extend([V::Uint(2), V::Symbol("never".into())]);
                    f.extend(vec![V::Null; 7]);
                    f.push(V::Symbol("topic".into()));
                }
                V::Of(SOURCE, Box::new(V::List(f)))
            }
        };
        let target = match hears {
            true => vec![],
            false => vec![V::Text(at.into())],
        };
        let mut f = vec![
            V::Text(name.into()),
            V::Uint(handle),
            V::Bool(hears),
            V::Ubyte(0),
            V::Ubyte(0),
            source,
            V::Of(TARGET, Box::new(V::List(target))),
        ];
        if !hears {
            f.extend([V::Null, V::Null, V::Uint(0)]);
        }
        self.say(ATTACH, f).map_err(web)?;
        let until = Instant::now() + ANSWER;
        let mut joined: Option<Vec<V>> = None;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            // One that is refused is joined with nowhere, and left at once
            // with the reason.
            let (code, f, _) = match self.next(left).map_err(web)? {
                Some(got) => got,
                None => return Err(web(format!("{}: no answer about \"{at}\"", self.line.host))),
            };
            match code {
                ATTACH => {
                    let end = f.get(if hears { 5 } else { 6 });
                    let there = matches!(end, Some(V::Of(..)));
                    if there {
                        return Ok(f);
                    }
                    joined = Some(f);
                }
                DETACH => {
                    let e = error(f.get(2));
                    let _ = self.say(DETACH, vec![V::Uint(handle), V::Bool(true)]);
                    let name = e.clone().map_or(String::new(), |e| e.0);
                    return Err((name, format!("\"{at}\": {}", why(e))));
                }
                _ if joined.is_some() => {}
                _ => {}
            }
        }
    }
}

/// Why a place is not joined: the error's name, and the words.
type No = (String, String);

impl Drop for Talk {
    fn drop(&mut self) {
        if self.say(CLOSE, vec![]).is_err() {
            return;
        }
        // Until it says so too, its name is taken there: who comes next is
        // refused.
        let until = Instant::now() + Duration::from_secs(1);
        while let Ok(Some(_)) = self.next(until.saturating_duration_since(Instant::now())) {}
    }
}

fn open_fields(id: &str, host: &str) -> Vec<V> {
    vec![
        V::Text(id.into()),
        V::Text(host.into()),
        V::Uint(FRAME),
        V::Ushort(0),
        V::Uint(ALIVE.as_millis() as u32),
    ]
}

fn bare(host: &str) -> &str {
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

/// Whether what is sent there goes to each who listens: a topic of ActiveMQ.
/// (One of Service Bus is heard from its subscriptions, each of which is a
/// queue.)
fn is_shared_out(at: &str) -> bool {
    at.starts_with("topic://")
}

struct To {
    handle: u32,
    credit: u32,
    count: u32,
    largest: u64,
}

pub struct Sending {
    t: Talk,
    to: HashMap<String, To>,
    next: u32,
    own: String,
}

impl Sending {
    pub fn open(a: &Address, who: &Who) -> Result<Sending, String> {
        let own = format!("{}-out", who.own);
        Ok(Sending {
            t: Talk::open(a, &own)?,
            to: HashMap::new(),
            next: 0,
            own,
        })
    }

    /// What was said of a place: how many it takes, or that it is gone.
    fn hear(&mut self, code: u64, f: &[V]) -> Option<Not> {
        let n = |i: usize| f.get(i).and_then(V::n).map(|n| n as u32);
        match code {
            FLOW => {
                let to = self.to.values_mut().find(|t| Some(t.handle) == n(4))?;
                let has = n(5).unwrap_or(0).wrapping_add(n(6).unwrap_or(0));
                to.credit = has.wrapping_sub(to.count);
                None
            }
            DETACH => {
                let (at, _) = self.to.iter().find(|(_, t)| Some(t.handle) == n(0))?;
                let at = at.clone();
                let handle = self.to.remove(&at)?.handle;
                let _ = (self.t).say(DETACH, vec![V::Uint(handle), V::Bool(true)]);
                let e = error(f.get(2));
                let large = e.as_ref().is_some_and(|e| e.0.ends_with("size-exceeded"));
                let m = format!("\"{at}\": {}", why(e));
                Some(if large { Not::Refused(m) } else { Not::Yet(m) })
            }
            _ => None,
        }
    }

    /// Waits until something is so, and answers what was said meanwhile.
    fn until(&mut self, what: &str, so: impl Fn(&Self) -> bool) -> Result<(), Not> {
        let until = Instant::now() + ANSWER;
        while !so(self) {
            let left = until.saturating_duration_since(Instant::now());
            let Some((code, f, _)) = self.t.next(left).map_err(Not::Yet)? else {
                return Err(Not::Yet(format!("{}: {what}", self.t.line.host)));
            };
            if let Some(no) = self.hear(code, &f) {
                return Err(no);
            }
        }
        Ok(())
    }
}

/// A message, as its parts are written one after another.
fn written(m: &Out) -> Vec<u8> {
    let mut out = vec![];
    let of = |out: &mut Vec<u8>, code: u64, v: V| V::Of(code, Box::new(v)).write(out);
    of(&mut out, 0x70, V::List(vec![V::Bool(true)]));
    let kind = m.headers.iter().find(|(k, _)| k == "content-type");
    let mut p = vec![V::Null; 11];
    p[0] = V::Text(m.id.into());
    p[2] = V::Text(m.to.into());
    if let Some((_, v)) = kind {
        p[6] = V::Symbol(v.clone());
    }
    if let Some(k) = m.key {
        p[10] = V::Text(k.into());
    }
    let own = [(4, "reply-to"), (5, "correlation-id")].map(|(at, name)| {
        let (which, v) = m.own(name, |_| true)?;
        p[at] = V::Text(v.into());
        Some(which)
    });
    of(&mut out, 0x73, V::List(p));
    let heads = m.headers.iter().enumerate();
    let heads = heads.filter(|(at, (k, _))| k != "content-type" && !own.contains(&Some(*at)));
    let heads = heads.map(|(_, (k, v))| {
        let k = match k.strip_prefix("ce-") {
            Some(rest) => format!("cloudEvents:{rest}"),
            None => k.clone(),
        };
        (V::Text(k), V::Text(v.clone()))
    });
    let heads: Vec<(V, V)> = heads.collect();
    if !heads.is_empty() {
        of(&mut out, 0x74, V::Map(heads));
    }
    of(&mut out, 0x75, V::Bytes(m.body.to_vec()));
    out
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        if !self.to.contains_key(m.to) {
            let handle = (0..).find(|n| self.to.values().all(|t| t.handle != *n));
            let handle = handle.unwrap_or(0);
            let name = format!("{}-{handle}", self.own);
            let f = (self.t.attach(handle, &name, false, m.to)).map_err(|(_, m)| Not::Yet(m))?;
            let largest = f.get(10).and_then(V::n).unwrap_or(0);
            let to = To {
                handle,
                credit: 0,
                count: 0,
                largest,
            };
            self.to.insert(m.to.to_string(), to);
        }
        let body = written(m);
        let largest = self.to[m.to].largest;
        if largest > 0 && body.len() as u64 > largest {
            return Err(Not::Refused(format!(
                "it is of {} bytes, and {} takes {largest} at most there",
                body.len(),
                self.t.line.host
            )));
        }
        self.until("it takes no message now", |s| {
            s.to.get(m.to).is_none_or(|t| t.credit > 0)
        })?;
        let to = self.to.get_mut(m.to).expect("it is joined");
        (to.credit, to.count) = (to.credit - 1, to.count.wrapping_add(1));
        let (handle, id) = (to.handle, self.next);
        self.next = self.next.wrapping_add(1);
        let room = self.t.largest - 128;
        let mut pieces = body.chunks(room).peekable();
        while let Some(piece) = pieces.next() {
            self.until("it takes no message now", |s| s.t.window > 0)?;
            let f = vec![
                V::Uint(handle),
                V::Uint(id),
                V::Bytes(id.to_be_bytes().to_vec()),
                V::Uint(0),
                V::Bool(false),
                V::Bool(pieces.peek().is_some()),
            ];
            let mut b = said(TRANSFER, f);
            b.extend_from_slice(piece);
            self.t.line.send(&frame(0, &b)).map_err(Not::Yet)?;
            self.t.spoke = Instant::now();
            self.t.sent = self.t.sent.wrapping_add(1);
            self.t.window -= 1;
        }
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some((code, f, _)) = self.t.next(left).map_err(Not::Yet)? else {
                return Err(Not::Yet(format!(
                    "{}: it does not say that it has the message",
                    self.t.line.host
                )));
            };
            if let Some(no) = self.hear(code, &f) {
                return Err(no);
            }
            let n = |i: usize| f.get(i).and_then(V::n);
            let first = n(1).unwrap_or(u64::MAX);
            if code != DISPOSITION || !(first..=n(2).unwrap_or(first)).contains(&(id as u64)) {
                continue;
            }
            return match f.get(4) {
                Some(V::Of(ACCEPTED, _)) => Ok(()),
                Some(V::Of(REJECTED, v)) => {
                    let e = match &**v {
                        V::List(f) => error(f.first()),
                        _ => None,
                    };
                    Err(Not::Refused(format!("\"{}\": {}", m.to, why(e))))
                }
                // (One that is settled with no word of how: it has it.)
                None | Some(V::Null) => Ok(()),
                Some(_) => Err(Not::Yet(format!("\"{}\": it gave the message back", m.to))),
            };
        }
    }
}

/// A message, read from its parts.
fn came(b: &[u8], place: &str, i: usize, mark: u32) -> Option<Came> {
    let mut topic = place.to_string();
    let mut r = Reader { b, at: 0 };
    let mut headers: HashMap<String, String> = HashMap::new();
    let (mut id, mut key) = (None, None);
    let (mut body, mut several) = (vec![], vec![]);
    while r.at < b.len() {
        let V::Of(kind, v) = r.value(0)? else {
            return None;
        };
        match (kind, *v) {
            (0x73, V::List(f)) => {
                let text = |i: usize| f.get(i).and_then(V::text).filter(|s| !s.is_empty());
                (id, key) = (text(0), text(10));
                // Which of those a filter names it was sent to.
                if let Some(to) = text(2).filter(|_| is_shared_out(place)) {
                    topic = to;
                }
                for (at, name) in [
                    (3, "subject"),
                    (4, "reply-to"),
                    (5, "correlation-id"),
                    (6, "content-type"),
                    (7, "content-encoding"),
                ] {
                    if let Some(v) = text(at) {
                        headers.insert(name.into(), v);
                    }
                }
            }
            (0x74, V::Map(all)) => {
                let all = all.into_iter();
                headers.extend(all.filter_map(|(k, v)| Some((header_name(&k.text()?), v.text()?))));
            }
            (0x75, V::Bytes(b)) => body.extend(b),
            // A value of the protocol's own: a text is its words, and
            // anything else is JSON.
            (0x76, v) => several.push(v.json()),
            (0x77, V::Text(s)) => body.extend(s.into_bytes()),
            (0x77, V::Bytes(b)) => body.extend(b),
            (0x77, V::Null) => {}
            (0x77, v) => body.extend(v.json().to_string().into_bytes()),
            _ => {}
        }
    }
    if !several.is_empty() {
        body = Value::Array(several).to_string().into_bytes();
    }
    Some(Came {
        topic,
        key,
        by: Some(i),
        id,
        headers,
        body,
        mark: Mark::Number(mark as u64),
    })
}

/// One place that is heard.
struct From {
    place: String,
    /// How many have come, and how many more may.
    count: u32,
    credit: u32,
    /// Of the message that is on its way: its number, and what came of it.
    part: Option<(u32, Vec<u8>)>,
}

pub struct Hearing {
    t: Talk,
    from: Vec<From>,
    ready: VecDeque<Came>,
    /// Given to who asked, and not dealt with yet.
    given: Vec<u32>,
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let mut h = Hearing {
            t: Talk::open(a, who.name())?,
            from: vec![],
            ready: VecDeque::new(),
            given: vec![],
        };
        for (i, place) in topics.iter().enumerate() {
            let name = format!("{}-{place}", who.name());
            let f = (h.t)
                .attach(i as u32, &name, true, place)
                .map_err(|(_, m)| format!("{}: {m}", h.t.line.host))?;
            h.from.push(From {
                place: place.clone(),
                count: f.get(9).and_then(V::n).unwrap_or(0) as u32,
                credit: 0,
                part: None,
            });
        }
        // (Not before each is joined: what comes is not to be lost.)
        for i in 0..h.from.len() {
            h.ask(i)?;
        }
        Ok(h)
    }

    /// Lets more come, once half of what was asked for has.
    fn ask(&mut self, i: usize) -> Result<(), String> {
        let held = (self.ready.iter().filter(|m| m.by == Some(i)).count()) as u32;
        let from = &mut self.from[i];
        if from.credit + held > AHEAD / 2 {
            return Ok(());
        }
        from.credit = AHEAD - held;
        let mut f = self.t.flow();
        f.extend([V::Uint(i as u32), V::Uint(from.count), V::Uint(from.credit)]);
        self.t.say(FLOW, f)
    }

    fn settle(&mut self, id: u32, how: u64, words: Option<&str>) -> Result<(), String> {
        let state = match words {
            Some(w) => {
                let e = vec![V::Symbol("amqp:decode-error".into()), V::Text(w.into())];
                vec![V::Of(ERROR, Box::new(V::List(e)))]
            }
            None => vec![],
        };
        let f = vec![
            V::Bool(true),
            V::Uint(id),
            V::Uint(id),
            V::Bool(true),
            V::Of(how, Box::new(V::List(state))),
        ];
        self.t.say(DISPOSITION, f)
    }

    /// One piece of a message.
    fn piece(&mut self, f: &[V], rest: Vec<u8>) -> Result<(), String> {
        let n = |i: usize| f.get(i).and_then(V::n);
        let is = |i: usize| matches!(f.get(i), Some(V::Bool(true)));
        let Some(i) = n(0).map(|n| n as usize).filter(|i| *i < self.from.len()) else {
            return Ok(());
        };
        let from = &mut self.from[i];
        let (id, mut b) = match (from.part.take(), n(1)) {
            (Some(p), _) => p,
            (None, Some(id)) => (id as u32, vec![]),
            (None, None) => return Ok(()),
        };
        b.extend(rest);
        if b.len() > super::MOST + 64 * 1024 {
            // It is too long to be read here, now or later.
            from.count = from.count.wrapping_add(1);
            return Err(format!(
                "{}: a message of \"{}\" is longer than {} bytes",
                self.t.line.host,
                from.place,
                super::MOST
            ));
        }
        if is(5) {
            from.part = Some((id, b));
            return Ok(());
        }
        from.count = from.count.wrapping_add(1);
        from.credit = from.credit.saturating_sub(1);
        // (One that is taken back in the middle.)
        if is(9) {
            return Ok(());
        }
        match came(&b, &from.place, i, id) {
            Some(m) => self.ready.push_back(m),
            None => self.settle(id, REJECTED, Some("it cannot be read"))?,
        }
        Ok(())
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        let left = self.ready.drain(..).filter_map(|m| match m.mark {
            Mark::Number(n) => Some(n as u32),
            _ => None,
        });
        let all: Vec<u32> = self.given.drain(..).chain(left).collect();
        for id in all {
            if self.settle(id, RELEASED, None).is_err() {
                return;
            }
        }
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let until = Instant::now() + wait;
        loop {
            if let Some(m) = self.ready.pop_front() {
                if let Mark::Number(n) = m.mark {
                    self.given.push(n as u32);
                }
                self.ask(m.by.unwrap_or(0))?;
                return Ok(Some(m));
            }
            let left = until.saturating_duration_since(Instant::now());
            let Some((code, f, rest)) = self.t.next(left)? else {
                return Ok(None);
            };
            match code {
                TRANSFER => self.piece(&f, rest)?,
                DETACH => {
                    let i = f.first().and_then(V::n).unwrap_or(0) as usize;
                    let at = self.from.get(i).map_or("", |f| &f.place);
                    let e = why(error(f.get(2)));
                    return Err(format!("{}: \"{at}\": {e}", self.t.line.host));
                }
                _ => {}
            }
        }
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        let Mark::Number(n) = m else { return Ok(()) };
        self.given.retain(|g| *g as u64 != *n);
        self.settle(*n as u32, ACCEPTED, None)
    }

    fn threw(&mut self, m: &Mark) -> Result<(), String> {
        let Mark::Number(n) = m else { return Ok(()) };
        self.given.retain(|g| *g as u64 != *n);
        self.settle(
            *n as u32,
            REJECTED,
            Some("it is not what this program hears"),
        )
    }
}

pub fn bad_address(place: &str, hears: bool) -> Option<String> {
    // RabbitMQ makes a queue for each who asks at one, and keeps it when they
    // are gone, with no name to find it by.
    let own = ["/exchange/", "/exchanges/", "/topic/", "/amq/"];
    if hears && own.iter().any(|p| place.starts_with(p)) {
        return Some("of RabbitMQ a queue is heard, `/queue/orders`: it is bound there to what it is to have (or `amqp://` hears an exchange)".into());
    }
    if place.chars().any(char::is_control) || place.len() > 1000 {
        return Some("an address there is one line of text".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_read_as_it_was_written() {
        let all = V::List(vec![
            V::Null,
            V::Bool(true),
            V::Bool(false),
            V::Ubyte(7),
            V::Ushort(300),
            V::Uint(70_000),
            V::Ulong(1 << 40),
            V::Int(-5),
            V::Float(2.5),
            V::Text("é".repeat(200)),
            V::Symbol("amqp:x".into()),
            V::Bytes(vec![0, 255]),
            V::Map(vec![(V::Text("a".into()), V::List(vec![]))]),
            V::Of(0x24, Box::new(V::List(vec![]))),
        ]);
        let mut b = vec![];
        all.write(&mut b);
        let mut r = Reader { b: &b, at: 0 };
        assert_eq!(r.value(0), Some(all));
        assert_eq!(r.at, b.len());
        // Cut short anywhere, it is none.
        for n in 0..b.len() {
            assert_eq!(Reader { b: &b[..n], at: 0 }.value(0), None, "{n}");
        }
    }

    #[test]
    fn the_short_forms_of_others_are_read() {
        for (b, want) in [
            (&[0x43][..], V::Uint(0)),
            (&[0x52, 9], V::Uint(9)),
            (&[0x44], V::Ulong(0)),
            (&[0x54, 0xfe], V::Int(-2)),
            (&[0x45], V::List(vec![])),
            (
                &[0xc0, 3, 2, 0x41, 0x40],
                V::List(vec![V::Bool(true), V::Null]),
            ),
            (
                &[0xc1, 4, 2, 0xa1, 0, 0x41],
                V::Map(vec![(V::Text(String::new()), V::Bool(true))]),
            ),
            (
                &[0xe0, 6, 2, 0xa3, 1, b'a', 1, b'b'],
                V::List(vec![V::Symbol("a".into()), V::Symbol("b".into())]),
            ),
            (
                &[0x83, 0, 0, 0, 0, 0, 0, 0, 0],
                V::Text("1970-01-01T00:00:00Z".into()),
            ),
        ] {
            assert_eq!(Reader { b, at: 0 }.value(0), Some(want), "{b:?}");
        }
        // One that says it holds more than it does, and one without end.
        for bad in [
            &[0xc0u8, 200, 2, 0x40][..],
            &[0xd0, 255, 255, 255, 255, 0, 0, 0, 1],
            &[0xb1, 255, 255, 255, 255, 1],
            &[0xc1, 2, 1, 0x40],
            &[0u8; 200],
            &[0x99],
        ] {
            assert_eq!(Reader { b: bad, at: 0 }.value(0), None, "{bad:?}");
        }
        let many = [0xf0, 0, 0, 0, 5, 255, 255, 255, 255, 0x40];
        let Some(V::List(all)) = (Reader { b: &many, at: 0 }).value(0) else {
            panic!("it is a list")
        };
        assert!(all.len() < 10);
    }

    #[test]
    fn a_message_is_its_parts() {
        let hs = [
            ("content-type".to_string(), "application/json".to_string()),
            ("ce-type".into(), "x.y".into()),
        ];
        let m = Out {
            to: "orders",
            key: Some("ana"),
            id: "e-1",
            headers: &hs,
            body: b"{}",
        };
        let c = came(&written(&m), "orders", 1, 4).unwrap();
        assert_eq!(
            (c.id.as_deref(), c.key.as_deref()),
            (Some("e-1"), Some("ana"))
        );
        assert_eq!(c.headers["ce-type"], "x.y");
        assert_eq!(c.headers["content-type"], "application/json");
        assert_eq!((c.body.as_slice(), c.mark), (&b"{}"[..], Mark::Number(4)));
        // Bodies that are values of the protocol's own.
        let of = |code: u64, v: V| {
            let mut b = vec![];
            V::Of(code, Box::new(v)).write(&mut b);
            String::from_utf8(came(&b, "x", 0, 0).unwrap().body).unwrap()
        };
        assert_eq!(of(0x77, V::Text("words".into())), "words");
        let map = V::Map(vec![(V::Text("a".into()), V::Int(-1))]);
        assert_eq!(of(0x77, map), "{\"a\":-1}");
        assert_eq!(of(0x76, V::List(vec![V::Uint(1), V::Null])), "[[1,null]]");
    }
}
