//! MQTT 3.1.1, which every broker speaks: a message is sent at "at least
//! once" and heard so, in a session the broker keeps while nobody listens.
//!
//! An event goes whole in the payload: this version of the protocol has no
//! headers.

use super::{Address, Came, Hearer, Line, Mark, Not, Out, Sender, Who, ANSWER};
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

/// How long a listener may be silent before the broker gives it up; it says
/// that it is there twice as often.
const ALIVE: Duration = Duration::from_secs(30);

fn text(s: &str) -> Vec<u8> {
    let n = s.len().min(65_535);
    let mut out = (n as u16).to_be_bytes().to_vec();
    out.extend_from_slice(&s.as_bytes()[..n]);
    out
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    let mut n = body.len();
    loop {
        let more = n > 127;
        out.push((n % 128) as u8 | if more { 0x80 } else { 0 });
        n /= 128;
        if !more {
            break;
        }
    }
    out.extend_from_slice(body);
    out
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

fn open(a: &Address, id: &str, keep: bool, alive: Duration) -> Result<(Line, bool), String> {
    let mut line = a.connect()?;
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
    body.push(4);
    body.push(flags);
    body.extend((alive.as_secs() as u16).to_be_bytes());
    body.extend(rest);
    line.send(&packet(CONNECT, &body))?;
    match read(&mut line, ANSWER)? {
        Some((CONNACK, b)) if b.len() == 2 => match b[1] {
            0 => Ok((line, b[0] & 1 == 1)),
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
}

impl Sending {
    pub fn open(a: &Address, who: &Who) -> Result<Sending, String> {
        let id = format!("{}-out", who.own);
        let (line, _) = open(a, &id, false, Duration::ZERO)?;
        Ok(Sending { line, next: 0 })
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        self.next = self.next.checked_add(1).unwrap_or(1);
        let mut body = text(m.to);
        body.extend(self.next.to_be_bytes());
        body.extend_from_slice(m.body);
        self.line
            .send(&packet(PUBLISH | 0x02, &body))
            .map_err(Not::Yet)?;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match read(&mut self.line, left).map_err(Not::Yet)? {
                Some((PUBACK, b)) if b == self.next.to_be_bytes() => return Ok(()),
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

pub struct Hearing {
    line: Line,
    said: Instant,
    /// When a sign of life was asked for and has not come.
    asked: Option<Instant>,
    note: Option<String>,
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let (mut line, _) = open(a, &who.own, true, ALIVE)?;
        let mut body = 1u16.to_be_bytes().to_vec();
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
                Some((SUBACK, b)) if b.len() == 2 + topics.len() => break b[2..].to_vec(),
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
            said: Instant::now(),
            asked: None,
            note,
        })
    }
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
            if self.asked.is_some_and(|t| t.elapsed() > ALIVE) {
                return Err(format!("{}: it does not answer any more", self.line.host));
            }
            if self.said.elapsed() > ALIVE / 2 {
                self.line.send(&packet(PING, &[]))?;
                self.said = Instant::now();
                self.asked.get_or_insert_with(Instant::now);
            }
            let left = until.saturating_duration_since(Instant::now());
            let Some((kind, b)) = read(&mut self.line, left.min(ALIVE / 2))? else {
                if until <= Instant::now() {
                    return Ok(None);
                }
                continue;
            };
            self.asked = None;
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
                key: None,
                by: None,
                id,
                headers: HashMap::new(),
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
}
