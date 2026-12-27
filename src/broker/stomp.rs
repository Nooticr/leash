//! STOMP 1.1 and 1.2, a protocol of plain text that ActiveMQ, Artemis,
//! RabbitMQ and others take beside their own.
//!
//! ```text
//! url: "stomps://mq.example:61614"        // stomp://, on this machine
//! key: BROKER_KEY                          // user:password
//! ```
//!
//! A place is what the broker calls a destination: `/queue/orders`,
//! `/topic/orders.placed`. A queue is heard as it is, and is shared by who
//! hears it. Of a topic, a subscription of this server's own is kept by the
//! broker, so that what is sent while the server is down comes later.

use super::{header_name, Address, Came, Hearer, Line, Mark, Not, Out, Sender, Who, ANSWER};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How often each side says at least something where a program listens.
const BEAT: Duration = Duration::from_secs(20);
/// How many messages are given ahead.
const AHEAD: &str = "16";

/// What this protocol says of a message beside it, which is no header of the
/// message's own.
const ITS_OWN: [&str; 8] = [
    "destination",
    "message-id",
    "subscription",
    "ack",
    "content-length",
    "receipt",
    "redelivered",
    "amq-msg-type",
];

#[derive(Debug, PartialEq)]
struct Frame {
    word: String,
    heads: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Frame {
    /// The first of a name: one that was added on the way comes before.
    fn head(&self, name: &str) -> Option<&str> {
        let of = self.heads.iter().find(|(k, _)| k == name);
        of.map(|(_, v)| v.as_str())
    }

    /// Why the broker ends the connection.
    fn why(&self, host: &str) -> String {
        let said = self.head("message").unwrap_or("").trim().to_string();
        let more = String::from_utf8_lossy(&self.body);
        // (What follows the first line is how its own code got there.)
        let more = more.trim().lines().next().unwrap_or("").trim();
        let more: String = more.chars().take(300).collect();
        match (said.is_empty(), more.is_empty() || said.contains(&more)) {
            (true, true) => format!("{host}: it ended the connection"),
            (true, false) => format!("{host}: {more}"),
            (false, true) => format!("{host}: {said}"),
            (false, false) => format!("{host}: {said}: {more}"),
        }
    }
}

/// A header as it goes over the line. (Each side's first frame has them as
/// they are.)
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            ':' => out.push_str("\\c"),
            c => out.push(c),
        }
    }
    out
}

fn plain(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut all = s.chars();
    while let Some(c) = all.next() {
        out.push(match (c, c == '\\') {
            (c, false) => c,
            _ => match all.next() {
                Some('\\') => '\\',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('c') => ':',
                _ => return Err("a header that is not written as STOMP has it".into()),
            },
        });
    }
    Ok(out)
}

fn written(word: &str, heads: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("{word}\n");
    let greets = word == "CONNECT";
    for (k, v) in heads {
        out += &match greets {
            true => format!("{k}:{v}\n"),
            false => format!("{}:{}\n", escaped(k), escaped(v)),
        };
    }
    out.push('\n');
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out.push(0);
    out
}

/// Where the headers end and the body begins, and how many bytes the body is
/// of, where its frame says it.
fn head_of(b: &[u8]) -> Option<(usize, Option<usize>)> {
    let mut from = 0;
    let mut long = None;
    loop {
        let end = from + b[from..].iter().position(|c| *c == b'\n')?;
        let line = &b[from..end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        from = end + 1;
        if line.is_empty() {
            return Some((from, long));
        }
        let n = line.strip_prefix(b"content-length:");
        let n = n.and_then(|n| std::str::from_utf8(n).ok());
        long = long.or(n.and_then(|n| n.trim().parse().ok()));
    }
}

/// How long the frame is that begins here, none if more is to come.
fn length(b: &[u8]) -> Result<Option<usize>, String> {
    let Some((from, long)) = head_of(b) else {
        return match b.len() > 1024 * 1024 {
            true => Err("headers without an end: this is no STOMP".into()),
            false => Ok(None),
        };
    };
    Ok(match long {
        Some(n) if n > super::MOST => {
            return Err(format!(
                "a message of {n} bytes: {} is the most",
                super::MOST
            ))
        }
        Some(n) => (b.len() > from + n).then_some(from + n + 1),
        None => b[from..].iter().position(|c| *c == 0).map(|n| from + n + 1),
    })
}

fn read(b: &[u8]) -> Result<Frame, String> {
    let (from, _) = head_of(b).ok_or("a frame that is cut off")?;
    let text = std::str::from_utf8(&b[..from]).map_err(|_| "headers that are no text")?;
    let mut lines = text.lines();
    let word = lines.next().unwrap_or("").to_string();
    let greets = word == "CONNECTED";
    let heads = lines.filter_map(|l| l.split_once(':'));
    let heads = heads.map(|(k, v)| match greets {
        true => Ok((k.to_string(), v.to_string())),
        false => Ok((plain(k)?, plain(v)?)),
    });
    Ok(Frame {
        word,
        heads: heads.collect::<Result<_, String>>()?,
        body: b[from..b.len() - 1].to_vec(),
    })
}

struct Conn {
    line: Line,
    /// Version 1.1, which names a message another way.
    old: bool,
    /// What the broker says that it is.
    server: String,
    /// How often this side says something, and how long the other may not.
    beats: Option<Duration>,
    quiet: Option<Duration>,
    said: Instant,
    heard: Instant,
    count: u64,
}

impl Conn {
    fn open(a: &Address, own: Option<&str>, beat: Duration) -> Result<Conn, String> {
        let line = a.connect()?;
        let mut c = Conn {
            line,
            old: false,
            server: String::new(),
            beats: None,
            quiet: None,
            said: Instant::now(),
            heard: Instant::now(),
            count: 0,
        };
        let there = match a.path.is_empty() {
            true => "/".to_string(),
            false => crate::db::percent_decoded(&a.path),
        };
        let every = beat.as_millis().to_string();
        let every = format!("{every},{every}");
        let mut heads = vec![
            ("accept-version", "1.1,1.2"),
            ("host", there.as_str()),
            ("heart-beat", every.as_str()),
        ];
        if a.user.is_some() || a.password.is_some() {
            heads.push(("login", a.user.as_deref().unwrap_or("")));
            heads.push(("passcode", a.password.as_deref().unwrap_or("")));
        }
        if let Some(own) = own {
            heads.push(("client-id", own));
        }
        let host = c.line.host.clone();
        if heads.iter().any(|(_, v)| v.contains(['\n', '\r', '\0'])) {
            return Err(format!("{host}: the key is of more than one line"));
        }
        c.say("CONNECT", &heads, b"")?;
        let greeted = c.next(ANSWER).map_err(|m| {
            // (An error is all it says before it greets back.)
            let why = m.strip_prefix(&format!("{host}: ")).map(String::from);
            match why {
                Some(why) => format!("{host}: {}: {why}", super::NOT_IN),
                None => m,
            }
        })?;
        let Some(f) = greeted else {
            return Err(format!("{host}: no answer to the greeting"));
        };
        if f.word != "CONNECTED" {
            return Err(format!("{host}: it does not greet back: {}", f.word));
        }
        match f.head("version") {
            Some("1.2") => {}
            Some("1.1") => c.old = true,
            v => {
                return Err(format!(
                    "{host}: it speaks STOMP {}, and 1.1 and 1.2 are spoken here",
                    v.unwrap_or("1.0")
                ))
            }
        }
        c.server = f.head("server").unwrap_or("").to_string();
        // (Each side says how often it can speak, and how often it wants to be
        // spoken to; none of either is no beat.)
        let its = f.head("heart-beat").and_then(|s| s.split_once(','));
        let its = its.map(|(x, y)| (millis(x), millis(y)));
        let (gives, wants) = its.unwrap_or_default();
        let of = |n: Duration| (!beat.is_zero() && !n.is_zero()).then_some(beat.max(n));
        (c.beats, c.quiet) = (of(wants), of(gives));
        Ok(c)
    }

    fn say(&mut self, word: &str, heads: &[(&str, &str)], body: &[u8]) -> Result<(), String> {
        self.said = Instant::now();
        self.line.send(&written(word, heads, body))
    }

    /// The next frame, or none in this time. One that ends the connection is
    /// what went wrong.
    fn next(&mut self, wait: Duration) -> Result<Option<Frame>, String> {
        let until = Instant::now() + wait;
        loop {
            // (Between two frames a line's end says that somebody is there.)
            let idle = self.line.has().iter();
            let idle = idle.take_while(|b| matches!(b, b'\n' | b'\r')).count();
            if idle > 0 {
                self.line.take(idle);
                self.heard = Instant::now();
            }
            if let Some(n) = length(self.line.has()).map_err(|m| self.of(&m))? {
                let b = self.line.take(n);
                self.heard = Instant::now();
                let f = read(&b).map_err(|m| self.of(&m))?;
                if f.word == "ERROR" {
                    return Err(f.why(&self.line.host));
                }
                return Ok(Some(f));
            }
            // (Half of what was agreed: the way there takes time too.)
            if self.beats.is_some_and(|b| self.said.elapsed() > b / 2) {
                self.said = Instant::now();
                self.line.send(b"\n")?;
            }
            if self.quiet.is_some_and(|q| self.heard.elapsed() > q * 3) {
                return Err(self.of("it does not answer any more"));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            if self.line.more(left.min(BEAT / 4))? {
                self.heard = Instant::now();
            }
        }
    }

    fn of(&self, m: &str) -> String {
        format!("{}: {m}", self.line.host)
    }

    fn is(&self, server: &str) -> bool {
        self.server.starts_with(server)
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.say("DISCONNECT", &[], b"");
    }
}

fn millis(s: &str) -> Duration {
    Duration::from_millis(s.trim().parse().unwrap_or(0))
}

pub struct Sending {
    c: Conn,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        let c = Conn::open(a, None, Duration::ZERO)?;
        Ok(Sending { c })
    }

    fn sent(&mut self, m: &Out) -> Result<(), String> {
        self.c.count += 1;
        let (n, long) = (self.c.count.to_string(), m.body.len().to_string());
        let mut heads = vec![
            ("destination", m.to),
            ("receipt", &n),
            ("content-length", &long),
            ("persistent", "true"),
        ];
        if self.c.is("RabbitMQ") {
            heads.push(("amqp-message-id", m.id));
        }
        // (What says how long it is, ActiveMQ hands to a Java program as
        // bytes, unless it is told.)
        let active = self.c.is("ActiveMQ/");
        if active && std::str::from_utf8(m.body).is_ok() {
            heads.push(("amq-msg-type", "text"));
        }
        if let Some(k) = m.key.filter(|_| self.c.is("ActiveMQ")) {
            heads.push(("JMSXGroupID", k));
        }
        heads.extend(m.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        self.c.say("SEND", &heads, m.body)?;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.c.next(left)? {
                Some(f) if f.word == "RECEIPT" && f.head("receipt-id") == Some(&n) => return Ok(()),
                Some(_) => {}
                None => return Err(self.c.of("it does not say that it has the message")),
            }
        }
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        self.sent(m).map_err(Not::Yet)
    }
}

pub struct Hearing {
    c: Conn,
}

/// Whether what is sent there is for all who hear it, and kept for none that
/// did not say so before.
fn is_topic(place: &str) -> bool {
    ["/topic/", "/exchange/"]
        .iter()
        .any(|p| place.starts_with(p))
}

impl Hearing {
    pub fn open(a: &Address, places: &[String], who: &Who) -> Result<Hearing, String> {
        let topics = places.iter().any(|p| is_topic(p));
        let mut c = Conn::open(a, topics.then_some(&who.own), BEAT)?;
        if who.group.is_some() && topics && !c.is("RabbitMQ") {
            return Err(c.of("`group`: the servers share a queue there, `/queue/...`, and each hears all of a topic"));
        }
        for (i, p) in places.iter().enumerate() {
            let (n, r) = (format!("h{i}"), format!("r{i}"));
            // (A name for the subscription, that the broker keeps it under:
            // each has a header of its own for it.)
            let name = crate::events::hash_of(&serde_json::json!(p));
            let name = format!("{}.{}", who.name(), &name[..name.len().min(12)]);
            let mut heads = vec![
                ("id", n.as_str()),
                ("destination", p),
                ("ack", "client-individual"),
                ("receipt", &r),
                ("prefetch-count", AHEAD),
                ("activemq.prefetchSize", AHEAD),
            ];
            if is_topic(p) {
                heads.extend([
                    ("durable", "true"),
                    ("auto-delete", "false"),
                    ("x-queue-name", name.as_str()),
                    ("activemq.subscriptionName", &name),
                    ("durable-subscription-name", &name),
                ]);
            }
            c.say("SUBSCRIBE", &heads, b"")?;
        }
        // (A message may come before the last of them is answered.)
        let mut early = vec![];
        let mut open = places.len();
        let until = Instant::now() + ANSWER;
        while open > 0 {
            let left = until.saturating_duration_since(Instant::now());
            match c.next(left)? {
                Some(f) if f.word == "RECEIPT" => open -= 1,
                Some(f) => early.push(f),
                None => return Err(c.of("it does not say that this program listens")),
            }
        }
        for f in early.iter().rev() {
            c.line.put_back(&again(f));
        }
        Ok(Hearing { c })
    }

    fn deal(&mut self, word: &str, m: &Mark) -> Result<(), String> {
        let Mark::Text(m) = m else { return Ok(()) };
        // (1.2 has a name for it; 1.1 has the message's and the
        // subscription's.)
        let two = m.split_once('\n');
        let mut heads = match two {
            Some((of, id)) => vec![("subscription", of), ("message-id", id)],
            None => vec![("id", m.as_str())],
        };
        if word == "NACK" {
            heads.push(("requeue", "false"));
        }
        self.c.say(word, &heads, b"")
    }
}

/// A frame as it came, to be read once more.
fn again(f: &Frame) -> Vec<u8> {
    let heads: Vec<(&str, &str)> = (f.heads.iter())
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    written(&f.word, &heads, &f.body)
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some(f) = self.c.next(left)? else {
                return Ok(None);
            };
            if f.word != "MESSAGE" {
                continue;
            }
            let of = f.head("subscription").unwrap_or("").to_string();
            let id = f.head("message-id").unwrap_or("").to_string();
            let mark = match (self.c.old, f.head("ack")) {
                (false, Some(a)) => Mark::Text(a.to_string()),
                _ => Mark::Text(format!("{of}\n{id}")),
            };
            // (RabbitMQ numbers what it gives, and gives another number
            // when it gives it again.)
            let known = match f.head("amqp-message-id") {
                Some(own) => Some(own.to_string()),
                None => (!self.c.is("RabbitMQ")).then_some(id),
            };
            let mut headers = HashMap::new();
            for (k, v) in &f.heads {
                if !ITS_OWN.contains(&k.as_str()) {
                    headers.entry(header_name(k)).or_insert_with(|| v.clone());
                }
            }
            return Ok(Some(Came {
                topic: f.head("destination").unwrap_or("").to_string(),
                key: f.head("JMSXGroupID").map(String::from),
                by: of.strip_prefix('h').and_then(|n| n.parse().ok()),
                id: known.filter(|k| !k.is_empty()),
                headers,
                body: f.body,
                mark,
            }));
        }
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        self.deal("ACK", m)
    }

    fn threw(&mut self, m: &Mark) -> Result<(), String> {
        self.deal("NACK", m)
    }
}

/// Whether what is sent to `at` is heard at `filter`: of a topic, `*` is one
/// word, and `>` (ActiveMQ) or `#` (RabbitMQ) all that follow.
pub fn fits(filter: &str, at: &str) -> bool {
    if !is_topic(filter) {
        return filter == at;
    }
    let (Some((f, words)), Some((a, all))) = (filter.rsplit_once('/'), at.rsplit_once('/')) else {
        return filter == at;
    };
    let words: Vec<&str> = words.split('.').collect();
    let all: Vec<&str> = all.split('.').collect();
    f == a && of_words(&words, &all)
}

fn of_words(f: &[&str], all: &[&str]) -> bool {
    match f.split_first() {
        None => all.is_empty(),
        Some((&"#", rest)) => (0..=all.len()).any(|n| of_words(rest, &all[n..])),
        Some((&">", [])) => !all.is_empty(),
        Some((w, rest)) => match all.split_first() {
            Some((one, more)) => (*w == "*" || w == one) && of_words(rest, more),
            None => false,
        },
    }
}

pub fn bad_place(place: &str, hears: bool) -> Option<String> {
    if place.len() > 1000 {
        return Some("it is too long".into());
    }
    let several = is_topic(place) && place.contains(['*', '#', '>']);
    if !hears && several {
        return Some("`*`, `#` and `>` are for who hears: a message goes to one topic".into());
    }
    if hears && place.split(['/', '.']).any(|w| w == "+") {
        return Some(
            "`+` is MQTT's sign: here `*` is one word between points, `\"/topic/parcels.*\"`"
                .into(),
        );
    }
    ["/temp-queue/", "/temp-topic/", "/reply-queue/"]
        .iter()
        .any(|p| place.starts_with(p))
        .then(|| "it is there for one connection alone: a place there is a `/queue/...` or a `/topic/...`".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_read_as_it_was_written() {
        let heads = [
            ("a:b", "x\ny\\z"),
            ("content-length", "3"),
            ("a:b", "later"),
        ];
        let b = written("MESSAGE", &heads, b"a\0b");
        assert_eq!(length(&b).unwrap(), Some(b.len()));
        for cut in 0..b.len() {
            assert_eq!(length(&b[..cut]).unwrap(), None, "{cut}");
        }
        let f = read(&b).unwrap();
        assert_eq!(
            (f.word.as_str(), f.body.as_slice()),
            ("MESSAGE", &b"a\0b"[..])
        );
        assert_eq!(f.head("a:b"), Some("x\ny\\z"));
        // One that does not say how long it is ends where a zero is.
        let b = b"RECEIPT\r\nreceipt-id:7\r\n\r\n\0\n\nMESSAGE";
        assert_eq!(length(b).unwrap(), Some(26));
        assert_eq!(read(&b[..26]).unwrap().head("receipt-id"), Some("7"));
        assert!(plain("a\\tb").is_err());
        let long = format!("MESSAGE\ncontent-length:{}\n\n", usize::MAX);
        assert!(length(long.as_bytes()).is_err());
    }

    #[test]
    fn the_greeting_is_written_as_it_is() {
        let b = written("CONNECT", &[("passcode", "a:b\\c")], b"");
        assert_eq!(b, b"CONNECT\npasscode:a:b\\c\n\n\0");
        let f = read(b"CONNECTED\nserver:a:b\\c\n\n\0").unwrap();
        assert_eq!(f.head("server"), Some("a:b\\c"));
    }

    #[test]
    fn a_topic_is_heard_by_its_words() {
        for (f, at, is) in [
            ("/queue/a", "/queue/a", true),
            ("/queue/a.*", "/queue/a.b", false),
            ("/topic/a.*.c", "/topic/a.b.c", true),
            ("/topic/a.*", "/topic/a.b.c", false),
            ("/topic/a.>", "/topic/a.b.c", true),
            ("/topic/a.>", "/topic/a", false),
            ("/topic/a.#", "/topic/a", true),
            ("/topic/#.c", "/topic/a.b.c", true),
            ("/exchange/x/a.*", "/exchange/x/a.b", true),
            ("/exchange/x/a.*", "/exchange/y/a.b", false),
        ] {
            assert_eq!(fits(f, at), is, "{f} {at}");
        }
        assert!(bad_place("/topic/a.*", false).is_some());
        assert!(bad_place("/topic/a.*", true).is_none());
        assert!(bad_place("/temp-queue/a", true).is_some());
    }
}
