//! A WebSocket of a service: what the service says there is heard, and what
//! is sent goes over a connection of its own. Nothing is kept: a message is
//! for who is there when it is sent.
//!
//! ```text
//! url:       "wss://feed.example/v1"
//! key:       FEED_KEY                       // Authorization: Bearer, or `header:`
//! subscribe: r"""{"op": "subscribe", "channels": ["trades"]}"""
//! ```
//!
//! A place is a path under the address: each that is heard is a connection.

use super::cloud::{self, Brought};
use super::{Address, Came, Hearer, Line, Mark, Not, Out, Sender, ANSWER};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MORE: u8 = 0;
const TEXT: u8 = 1;
const BYTES: u8 = 2;
const BYE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// What is said of a service that does not know the key or the token.
pub(crate) const NOT_IN: &str = "it does not let this program in";

/// How long a service may be silent before it is asked whether it is there.
const ALIVE: Duration = Duration::from_secs(30);

fn chance<const N: usize>() -> [u8; N] {
    use ring::rand::SecureRandom as _;
    let mut b = [7; N];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b
}

/// One frame, as a client writes it: masked, with a number nobody guesses.
fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | kind];
    match body.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n < 65_536 => {
            out.push(0x80 | 126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    let mask: [u8; 4] = chance();
    out.extend(mask);
    out.extend(body.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

/// How long the frame is that begins here, and where its body does; none if
/// that is not known yet.
fn length(b: &[u8]) -> Result<Option<(usize, usize)>, String> {
    let (Some(first), Some(n)) = (b.first(), b.get(1)) else {
        return Ok(None);
    };
    if first & 0x70 != 0 || n & 0x80 != 0 {
        return Err("a frame that a server does not send: this is no WebSocket".into());
    }
    let wide = |n: usize| {
        let all = b.get(2..2 + n)?;
        Some(all.iter().fold(0u64, |a, x| a << 8 | *x as u64))
    };
    Ok(match n & 0x7f {
        126 => wide(2).map(|n| (4 + n as usize, 4)),
        127 => match wide(8) {
            Some(n) if n > super::MOST as u64 => {
                return Err(format!(
                    "a message of {n} bytes: {} is the most",
                    super::MOST
                ))
            }
            n => n.map(|n| (10 + n as usize, 10)),
        },
        n => Some((2 + n as usize, 2)),
    })
}

/// What a connection says.
enum Said {
    Message(Vec<u8>),
    Pong(Vec<u8>),
}

struct Conn {
    line: Line,
    /// What came of a message that is in several frames.
    part: Vec<u8>,
    heard: Instant,
    asked: Option<Instant>,
}

/// The path of a place under the address, with what both ask.
fn at(a: &Address, place: &str) -> String {
    let (path, more) = place.split_once('?').unwrap_or((place, ""));
    let base = a.path.trim_end_matches('/');
    let path = match (base, path) {
        ("", p) => p.to_string(),
        (_, "/") => format!("/{}", a.path),
        (b, p) => format!("/{b}{p}"),
    };
    let asks: Vec<&str> = [a.query.as_str(), more]
        .into_iter()
        .filter(|q| !q.is_empty())
        .collect();
    match asks.is_empty() {
        true => path,
        false => format!("{path}?{}", asks.join("&")),
    }
}

impl Conn {
    fn open(a: &Address, place: &str) -> Result<Conn, String> {
        let mut line = a.connect()?;
        let host = line.host.clone();
        // (The port that everybody means is not said.)
        let named = match (a.tls, host.rsplit_once(':')) {
            (true, Some((h, "443"))) | (false, Some((h, "80"))) => h,
            _ => &host,
        };
        let key = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(chance::<16>())
        };
        let mut ask = format!(
            "GET {} HTTP/1.1\r\nHost: {named}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n",
            at(a, place)
        );
        if a.ws.whole {
            // (An event goes whole: a service that knows the word says so.)
            ask += "Sec-WebSocket-Protocol: cloudevents.json\r\n";
        }
        if let Some(k) = a.key.as_deref() {
            if k.chars().any(char::is_control) {
                return Err(format!("{host}: the key is of more than one line"));
            }
            ask += &match &a.ws.header {
                Some(h) => format!("{h}: {k}\r\n"),
                None => format!("Authorization: Bearer {k}\r\n"),
            };
        } else if let (Some(u), p) = (&a.user, &a.password) {
            use base64::Engine as _;
            let who = format!("{u}:{}", p.as_deref().unwrap_or(""));
            let who = base64::engine::general_purpose::STANDARD.encode(who);
            ask += &format!("Authorization: Basic {who}\r\n");
        }
        ask += "\r\n";
        line.send(ask.as_bytes())?;
        let whole = |b: &[u8]| match b.windows(4).position(|w| w == b"\r\n\r\n") {
            Some(i) => Ok(Some(i + 4)),
            None if b.len() > 64 * 1024 => Err("an answer without an end".to_string()),
            None => Ok(None),
        };
        let Some(head) = line.piece(ANSWER, whole)? else {
            return Err(format!("{host}: no answer to the greeting"));
        };
        let head = String::from_utf8_lossy(&head).into_owned();
        let code = head.split(' ').nth(1).unwrap_or("");
        if code != "101" {
            let first = head.lines().next().unwrap_or("").trim();
            return Err(match code {
                "401" | "403" => format!("{host}: {NOT_IN} ({first})"),
                _ => format!(
                    "{host}: no WebSocket at {} ({first})",
                    at(a, place).split('?').next().unwrap_or("")
                ),
            });
        }
        let accept = head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("sec-websocket-accept")
                .then(|| v.trim().to_string())
        });
        if accept.as_deref() != Some(&crate::endpoint::accept_key(&key)) {
            return Err(format!("{host}: it does not answer as a WebSocket does"));
        }
        Ok(Conn {
            line,
            part: vec![],
            heard: Instant::now(),
            asked: None,
        })
    }

    /// The next it says, or none in this time.
    fn next(&mut self, wait: Duration) -> Result<Option<Said>, String> {
        let until = Instant::now() + wait;
        loop {
            if self.asked.is_some_and(|t| t.elapsed() > ALIVE) {
                return Err(format!("{}: it does not answer any more", self.line.host));
            }
            if self.heard.elapsed() > ALIVE && self.asked.is_none() {
                self.line.send(&frame(PING, b"there?"))?;
                self.asked = Some(Instant::now());
            }
            let left = until.saturating_duration_since(Instant::now());
            let host = self.line.host.clone();
            let whole = |b: &[u8]| {
                let n = length(b).map_err(|m| format!("{host}: {m}"))?;
                Ok(n.map(|(n, _)| n))
            };
            let Some(b) = self.line.piece(left.min(ALIVE / 2), whole)? else {
                if until <= Instant::now() {
                    return Ok(None);
                }
                continue;
            };
            (self.heard, self.asked) = (Instant::now(), None);
            let from = length(&b)?.map_or(2, |(_, from)| from);
            let body = &b[from..];
            match b[0] & 0x0f {
                PING => self.line.send(&frame(PONG, body))?,
                PONG => return Ok(Some(Said::Pong(body.to_vec()))),
                BYE => {
                    let _ = self.line.send(&frame(BYE, body.get(..2).unwrap_or(&[])));
                    let code = body.get(..2).map(|c| u16::from_be_bytes([c[0], c[1]]));
                    let why = String::from_utf8_lossy(body.get(2..).unwrap_or(&[])).into_owned();
                    return Err(match (code, why.is_empty()) {
                        (None, _) | (Some(1000), true) => {
                            format!("{host}: it ended the connection")
                        }
                        (Some(c), true) => format!("{host}: it ended the connection ({c})"),
                        (Some(c), false) => format!("{host}: it ended the connection: {why} ({c})"),
                    });
                }
                MORE | TEXT | BYTES => {
                    self.part.extend_from_slice(body);
                    if self.part.len() > super::MOST {
                        return Err(format!(
                            "{host}: a message of more than {} bytes",
                            super::MOST
                        ));
                    }
                    if b[0] & 0x80 != 0 {
                        return Ok(Some(Said::Message(std::mem::take(&mut self.part))));
                    }
                }
                _ => return Err(format!("{host}: a frame of no kind: this is no WebSocket")),
            }
        }
    }

    /// `coded`: it is in bytes, also where they happen to be a text.
    fn say(&mut self, body: &[u8], coded: bool) -> Result<(), String> {
        let kind = match std::str::from_utf8(body) {
            Ok(_) if !coded => TEXT,
            _ => BYTES,
        };
        self.line.send(&frame(kind, body))
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.line.send(&frame(BYE, &1000u16.to_be_bytes()));
    }
}

pub struct Sending {
    a: Address,
    open: HashMap<String, Conn>,
    count: u64,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending {
            a: a.clone(),
            open: HashMap::new(),
            count: 0,
        })
    }

    /// Whether the service has read all that was said before: it answers what
    /// comes after it.
    fn sent(&mut self, m: &Out) -> Result<(), Not> {
        self.count += 1;
        let mark = self.count.to_be_bytes();
        let conn = self.open.get_mut(m.to).expect("it is open");
        let coded = (m.headers.iter()).any(|(k, v)| {
            k.eq_ignore_ascii_case("content-type") && crate::coded::Sort::of_content(v).is_some()
        });
        conn.say(m.body, coded).map_err(Not::Yet)?;
        conn.line.send(&frame(PING, &mark)).map_err(Not::Yet)?;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match conn.next(left) {
                Ok(Some(Said::Pong(b))) if b == mark => return Ok(()),
                // (What it says on a connection that sends is nobody's.)
                Ok(Some(_)) => {}
                Ok(None) => {
                    return Err(Not::Yet(format!(
                        "{}: it does not say that it has the message",
                        conn.line.host
                    )))
                }
                // What it will not have, now or later.
                Err(e)
                    if ["(1003)", "(1007)", "(1009)"]
                        .iter()
                        .any(|c| e.ends_with(c)) =>
                {
                    return Err(Not::Refused(e))
                }
                Err(e) => return Err(Not::Yet(e)),
            }
        }
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        // One that was silent for long may be gone, with nobody to say so.
        if self
            .open
            .get(m.to)
            .is_none_or(|c| c.heard.elapsed() > ALIVE)
        {
            let conn = Conn::open(&self.a, m.to).map_err(Not::Yet)?;
            self.open.insert(m.to.to_string(), conn);
        }
        let done = self.sent(m);
        if done.is_err() {
            self.open.remove(m.to);
        }
        done
    }
}

pub struct Hearing {
    brought: Brought,
}

impl Hearing {
    pub fn open(a: &Address, places: &[String]) -> Result<Hearing, String> {
        let mut all = vec![];
        for p in places {
            let mut conn = Conn::open(a, p)?;
            for s in &a.ws.first {
                conn.say(s.as_bytes(), false)?;
            }
            all.push(Mutex::new(conn));
        }
        let (all, names) = (Arc::new(all), places.to_vec());
        let get = move |i: usize| {
            let mut conn = all[i].lock().unwrap_or_else(|e| e.into_inner());
            Ok(match conn.next(Duration::from_secs(1))? {
                Some(Said::Message(body)) => vec![Came {
                    topic: names[i].clone(),
                    key: None,
                    by: Some(i),
                    id: None,
                    headers: HashMap::new(),
                    body,
                    mark: Mark::None,
                }],
                _ => vec![],
            })
        };
        Ok(Hearing {
            brought: cloud::each(places.len(), get, |_, _| {}),
        })
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        self.brought.next(wait)
    }

    fn took(&mut self, _: &Mark) -> Result<(), String> {
        Ok(())
    }

    fn note(&self) -> Option<String> {
        Some("a WebSocket keeps nothing: what is sent there while this server is down, or finds its way back to it, is lost".into())
    }
}

pub fn bad_path(place: &str) -> Option<String> {
    let odd = |c: char| c.is_control() || c.is_whitespace() || c == '#' || !c.is_ascii();
    (!place.starts_with('/') || place.contains(odd)).then(|| {
        "a place there is a path of its address: `\"/feed\"`, `\"/feed?symbol=eur\"`".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stands_under_the_address() {
        for (url, place, is) in [
            ("wss://h", "/", "/"),
            ("wss://h", "/feed", "/feed"),
            ("wss://h/v1", "/", "/v1"),
            ("wss://h/v1/", "/", "/v1/"),
            ("wss://h/v1/", "/feed?b=2", "/v1/feed?b=2"),
            ("wss://h/v1?a=1", "/feed?b=2", "/v1/feed?a=1&b=2"),
            ("wss://h?a=1", "/", "/?a=1"),
        ] {
            assert_eq!(
                at(&Address::read(url, None).unwrap(), place),
                is,
                "{url} {place}"
            );
        }
        assert!(bad_path("feed").is_some());
        assert!(bad_path("/a b").is_some());
        assert!(bad_path("/a\r\nHost: x").is_some());
        assert!(bad_path("/a?b=c").is_none());
    }

    #[test]
    fn a_frame_is_masked_and_a_servers_is_not() {
        for n in [0usize, 5, 125, 126, 65_535, 65_536] {
            let body = vec![b'x'; n];
            let f = frame(TEXT, &body);
            let head = match n {
                0..=125 => 2,
                126..=65_535 => 4,
                _ => 10,
            };
            assert_eq!((f[0], f[1] & 0x80), (0x81, 0x80));
            let mask = &f[head..head + 4];
            let read: Vec<u8> = f[head + 4..]
                .iter()
                .enumerate()
                .map(|(i, b)| b ^ mask[i % 4])
                .collect();
            assert_eq!(read, body);
            // (A server does not mask.)
            assert!(length(&f).is_err());
            let f = crate::endpoint::frame(TEXT, &body);
            assert_eq!(length(&f).unwrap(), Some((f.len(), head)));
        }
        assert_eq!(length(&[0x81]).unwrap(), None);
        assert_eq!(length(&[0x81, 126, 1]).unwrap(), None);
        assert!(length(&[0x81, 127, 255, 255, 255, 255, 255, 255, 255, 255]).is_err());
    }
}
