//! Redis: a message goes to a stream, which keeps it, and is heard at least
//! once by a group that the stream knows (`XADD`, `XREADGROUP`, `XACK`); or
//! to a channel, which gives it to who listens at that moment (`PUBLISH`,
//! `SUBSCRIBE`). The address says which: `redis://` or `redis+pubsub://`.
//!
//! An entry of a stream is a list of names and values. What goes in is the
//! message's headers by their names and its body as `data`; of what comes, an
//! entry with no `data` is a record of its own, of texts.

use super::{header_name, Address, Came, Hearer, Kind, Line, Mark, Not, Out, Sender, Who, ANSWER};
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The field an entry's body stands in.
const BODY: &str = "data";
/// How many are asked for at once.
const AHEAD: usize = 16;
/// How long another of the group may have a message before it is taken over.
const AGAIN: Duration = Duration::from_secs(60);
/// The deepest answer that is read.
const DEEP: usize = 16;

/// What the server says.
#[derive(Debug, Clone, PartialEq)]
enum Said {
    Text(Vec<u8>),
    Number(i64),
    List(Vec<Said>),
    None,
    Error(String),
}

impl Said {
    fn text(&self) -> String {
        match self {
            Said::Text(b) => String::from_utf8_lossy(b).into_owned(),
            Said::Number(n) => n.to_string(),
            _ => String::new(),
        }
    }

    fn list(self) -> Vec<Said> {
        match self {
            Said::List(all) => all,
            _ => vec![],
        }
    }
}

/// The answer that begins at `at`, and where the next one does; none if more
/// is to come.
fn read(b: &[u8], at: usize, deep: usize) -> Result<Option<(Said, usize)>, String> {
    let Some(end) = b[at..].windows(2).position(|w| w == b"\r\n") else {
        return Ok(None);
    };
    let line = &b[at + 1..at + end.max(1)];
    let next = at + end + 2;
    let number = || -> Result<i64, String> {
        (std::str::from_utf8(line).ok())
            .and_then(|s| s.parse().ok())
            .ok_or_else(odd)
    };
    Ok(Some(match b[at] {
        b'+' => (Said::Text(line.to_vec()), next),
        b'-' => (
            Said::Error(String::from_utf8_lossy(line).into_owned()),
            next,
        ),
        b':' => (Said::Number(number()?), next),
        b'$' => match usize::try_from(number()?) {
            Err(_) => (Said::None, next),
            Ok(n) if n > super::MOST => return Err(format!("a value of {n} bytes")),
            Ok(n) if b.len() < next + n + 2 => return Ok(None),
            Ok(n) => (Said::Text(b[next..next + n].to_vec()), next + n + 2),
        },
        b'*' => {
            let Ok(n) = usize::try_from(number()?) else {
                return Ok(Some((Said::None, next)));
            };
            if deep == 0 {
                return Err(odd());
            }
            let (mut all, mut at) = (vec![], next);
            for _ in 0..n {
                if at >= b.len() {
                    return Ok(None);
                }
                match read(b, at, deep - 1)? {
                    None => return Ok(None),
                    Some((one, to)) => {
                        all.push(one);
                        at = to;
                    }
                }
            }
            (Said::List(all), at)
        }
        _ => return Err(odd()),
    }))
}

/// How long the answer at the beginning is, if it is whole. (It is asked each
/// time that more has come: nothing is copied for it.)
fn length(b: &[u8]) -> Result<Option<usize>, String> {
    fn end(b: &[u8], at: usize, deep: usize) -> Result<Option<usize>, String> {
        if at >= b.len() {
            return Ok(None);
        }
        let line = b[at..].windows(2).position(|w| w == b"\r\n");
        let Some(line) = line else { return Ok(None) };
        let next = at + line + 2;
        let (many, list) = match b[at] {
            b'$' => (true, false),
            b'*' => (true, true),
            _ => (false, false),
        };
        if !many {
            return Ok(read(&b[at..next], 0, 1)?.map(|_| next));
        }
        let n = std::str::from_utf8(&b[at + 1..at + line]).ok();
        let n: i64 = (n.and_then(|n| n.parse().ok())).ok_or_else(odd)?;
        let Ok(n) = usize::try_from(n) else {
            return Ok(Some(next));
        };
        if !list {
            return match n > super::MOST {
                true => Err(format!("it holds a value of {n} bytes")),
                false => Ok((b.len() >= next + n + 2).then_some(next + n + 2)),
            };
        }
        if deep == 0 {
            return Err(odd());
        }
        let mut at = next;
        for _ in 0..n {
            match end(b, at, deep - 1)? {
                Some(to) => at = to,
                None => return Ok(None),
            }
        }
        Ok(Some(at))
    }
    end(b, 0, DEEP)
}

fn odd() -> String {
    "what answers is no Redis server".into()
}

fn command(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = format!("*{}\r\n", parts.len()).into_bytes();
    for p in parts {
        out.extend(format!("${}\r\n", p.len()).into_bytes());
        out.extend_from_slice(p);
        out.extend_from_slice(b"\r\n");
    }
    out
}

struct Conn {
    line: Line,
    a: Address,
}

impl Conn {
    fn open(a: &Address) -> Result<Conn, String> {
        let line = a.connect()?;
        Conn { line, a: a.clone() }.greeted()
    }

    /// Signs in, and says which of the databases is meant.
    fn greeted(mut self) -> Result<Conn, String> {
        // (Several messages come in one answer.)
        self.line.most = (AHEAD + 1) * super::MOST;
        let (user, password) = (self.a.user.clone(), self.a.password.clone());
        let said = match (&user, &password) {
            // (A user alone is a password in the place of one: no server
            // knows a user that has none.)
            (Some(u), Some(p)) if !u.is_empty() => Some(self.asks(&["AUTH", u, p])),
            (_, Some(p)) => Some(self.asks(&["AUTH", p])),
            _ => None,
        };
        if let Some(Err(m)) = said {
            return Err(format!("it does not let us in: {m}"));
        }
        let db = self.a.path.trim_matches('/').to_string();
        if !db.is_empty() && db != "0" {
            self.asks(&["SELECT", &db])
                .map_err(|m| format!("its database `{db}`: {m}"))?;
        }
        Ok(self)
    }

    /// The next thing said, or none after this long.
    fn next(&mut self, wait: Duration) -> Result<Option<Said>, String> {
        let got = self.line.piece(wait, length)?;
        let said = got.map(|b| read(&b, 0, DEEP)).transpose()?.flatten();
        Ok(said.map(|(s, _)| s))
    }

    fn told(&mut self, parts: &[&[u8]], wait: Duration) -> Result<Said, String> {
        self.line.send(&command(parts))?;
        match self.next(wait + ANSWER)? {
            Some(Said::Error(m)) => Err(m),
            Some(said) => Ok(said),
            None => Err(format!("{} does not answer", self.line.host)),
        }
    }

    fn asks(&mut self, parts: &[&str]) -> Result<Said, String> {
        let parts: Vec<&[u8]> = parts.iter().map(|p| p.as_bytes()).collect();
        self.told(&parts, Duration::ZERO)
    }

    /// The same of one stream: a cluster says which of its servers has it.
    fn of_a_stream(&mut self, parts: &[&[u8]], wait: Duration) -> Result<Said, String> {
        for _ in 0..4 {
            let why = match self.told(parts, wait) {
                Err(m) if m.starts_with("MOVED ") => m,
                said => return said,
            };
            let to = why.rsplit(' ').next().unwrap_or("").to_string();
            // (With no host, it is another port of the same.)
            let to = match to.strip_prefix(':') {
                Some(port) => format!("{}:{port}", crate::natsauth::host_of(&self.line.host)),
                None => to,
            };
            let c = Conn {
                line: self.a.connect_to(&to)?,
                a: self.a.clone(),
            };
            *self = c.greeted()?;
        }
        Err("the servers of its cluster each name another".into())
    }
}

pub struct Sending {
    c: Conn,
    channel: bool,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending {
            c: Conn::open(a)?,
            channel: a.kind == Kind::RedisChannel,
        })
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let yet = |e: String| Not::Yet(format!("\"{}\": {e}", m.to));
        if self.channel {
            let parts: [&[u8]; 3] = [b"PUBLISH", m.to.as_bytes(), m.body];
            return self
                .c
                .of_a_stream(&parts, Duration::ZERO)
                .map(|_| ())
                .map_err(yet);
        }
        let mut parts: Vec<&[u8]> = vec![b"XADD", m.to.as_bytes(), b"*"];
        for (k, v) in m.headers.iter().filter(|(k, _)| k != BODY) {
            parts.extend([k.as_bytes(), v.as_bytes()]);
        }
        if let Some(k) = m.key {
            parts.extend([&b"partitionkey"[..], k.as_bytes()]);
        }
        parts.extend([BODY.as_bytes(), m.body]);
        self.c
            .of_a_stream(&parts, Duration::ZERO)
            .map(|_| ())
            .map_err(yet)
    }
}

/// What is in an entry: its headers, by their names, and its body.
fn entry(fields: Vec<Said>) -> (HashMap<String, String>, Vec<u8>) {
    let mut all: Vec<(String, Vec<u8>)> = vec![];
    let mut it = fields.into_iter();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        let v = match v {
            Said::Text(b) => b,
            v => v.text().into_bytes(),
        };
        all.push((k.text(), v));
    }
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    match all.iter().position(|(k, _)| k == BODY) {
        Some(i) => {
            let body = all.remove(i).1;
            let heads = all.iter().map(|(k, v)| (header_name(k), text(v)));
            (heads.collect(), body)
        }
        None => {
            let its = all.iter().map(|(k, v)| (k.clone(), Value::String(text(v))));
            let body = Value::Object(its.collect::<Map<_, _>>()).to_string();
            (HashMap::new(), body.into_bytes())
        }
    }
}

/// Whoever listens to a stream.
pub struct Hearing {
    c: Conn,
    topics: Vec<String>,
    group: String,
    own: String,
    /// Whether others of the group are looked after.
    shared: bool,
    /// The streams whose messages of before a stop were not given again yet,
    /// and after which of them to go on.
    old: Vec<(usize, String)>,
    looked: Instant,
    held: VecDeque<Came>,
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let mut c = Conn::open(a)?;
        let group = who.name().to_string();
        for t in topics {
            // What is sent from the first time it listens. (The stream is
            // made, if there is none: what comes then is not missed.)
            let make: Vec<&[u8]> = vec![
                b"XGROUP",
                b"CREATE",
                t.as_bytes(),
                group.as_bytes(),
                b"$",
                b"MKSTREAM",
            ];
            match c.of_a_stream(&make, Duration::ZERO) {
                Err(m) if !m.starts_with("BUSYGROUP") => return Err(format!("\"{t}\": {m}")),
                _ => {}
            }
        }
        Ok(Hearing {
            c,
            old: (0..topics.len()).map(|i| (i, "0".to_string())).collect(),
            topics: topics.to_vec(),
            shared: who.group.is_some(),
            group,
            own: who.own.clone(),
            looked: Instant::now(),
            held: VecDeque::new(),
        })
    }

    /// Entries as the server lists them, under the stream of this number.
    /// Answers the last one's place, or none where there was none.
    fn hold(&mut self, i: usize, entries: Vec<Said>) -> Result<Option<String>, String> {
        let mut last = None;
        for e in entries {
            let mut e = e.list().into_iter();
            let (Some(id), fields) = (e.next(), e.next()) else {
                continue;
            };
            let id = id.text();
            last = Some(id.clone());
            let mark = Mark::Text(format!("{i} {id}"));
            // One that the stream has let go of meanwhile is only its number.
            let Some(Said::List(fields)) = fields else {
                self.took(&mark)?;
                continue;
            };
            let (mut headers, body) = entry(fields);
            let key = headers.remove("partitionkey");
            self.held.push_back(Came {
                topic: self.topics[i].clone(),
                key,
                by: Some(i),
                id: Some(format!("{}/{id}", self.topics[i])),
                headers,
                body,
                mark,
            });
        }
        Ok(last)
    }

    /// Reads from the streams of these numbers, each from the place beside it.
    fn ask(&mut self, from: &[(usize, String)], wait: Duration) -> Result<Vec<usize>, String> {
        let ms = wait.as_millis().max(1).to_string();
        let count = AHEAD.to_string();
        let mut parts: Vec<&[u8]> = vec![
            b"XREADGROUP",
            b"GROUP",
            self.group.as_bytes(),
            self.own.as_bytes(),
            b"COUNT",
            count.as_bytes(),
            b"BLOCK",
            ms.as_bytes(),
            b"STREAMS",
        ];
        parts.extend(from.iter().map(|(i, _)| self.topics[*i].as_bytes()));
        parts.extend(from.iter().map(|(_, at)| at.as_bytes()));
        let said = self.c.of_a_stream(&parts, wait).map_err(|m| {
            match m.starts_with("CROSSSLOT") {
                true => format!("{m}: the servers of this cluster keep these streams apart. Hear each in an `events` block of its own"),
                false => m,
            }
        })?;
        let mut had = vec![];
        for one in said.list() {
            let mut one = one.list().into_iter();
            let name = one.next().map(|n| n.text()).unwrap_or_default();
            let entries = one.next().map(Said::list).unwrap_or_default();
            let Some((i, _)) = from.iter().find(|(i, _)| self.topics[*i] == name) else {
                continue;
            };
            let last = self.hold(*i, entries)?;
            if let Some(last) = last {
                had.push(*i);
                if let Some(o) = self.old.iter_mut().find(|o| o.0 == *i) {
                    o.1 = last;
                }
            }
        }
        Ok(had)
    }

    /// Takes over what another server of the group was given a while ago and
    /// has not dealt with: it is gone.
    fn take_over(&mut self) -> Result<(), String> {
        self.looked = Instant::now();
        let idle = AGAIN.as_millis().to_string();
        let count = AHEAD.to_string();
        for i in 0..self.topics.len() {
            let topic = self.topics[i].clone();
            let parts: Vec<&[u8]> = vec![
                b"XAUTOCLAIM",
                topic.as_bytes(),
                self.group.as_bytes(),
                self.own.as_bytes(),
                idle.as_bytes(),
                b"0",
                b"COUNT",
                count.as_bytes(),
            ];
            match self.c.of_a_stream(&parts, Duration::ZERO) {
                Ok(said) => {
                    let entries = said.list().into_iter().nth(1);
                    self.hold(i, entries.map(Said::list).unwrap_or_default())?;
                }
                // (Before 6.2, a server had no such word.)
                Err(m) if m.starts_with("ERR unknown command") => self.shared = false,
                Err(m) => return Err(m),
            }
        }
        Ok(())
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let end = Instant::now() + wait;
        loop {
            if let Some(m) = self.held.pop_front() {
                return Ok(Some(m));
            }
            if !self.old.is_empty() {
                let from = self.old.clone();
                let had = self.ask(&from, Duration::ZERO)?;
                self.old.retain(|(i, _)| had.contains(i));
                continue;
            }
            if self.shared && self.looked.elapsed() > AGAIN / 2 {
                self.take_over()?;
                continue;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let new = (0..self.topics.len()).map(|i| (i, ">".to_string()));
            let new: Vec<_> = new.collect();
            self.ask(&new, left)?;
        }
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        let Mark::Text(at) = m else { return Ok(()) };
        let Some((i, id)) = at.split_once(' ') else {
            return Ok(());
        };
        let topic = (i.parse().ok()).and_then(|i: usize| self.topics.get(i).cloned());
        let Some(topic) = topic else { return Ok(()) };
        let parts: Vec<&[u8]> = vec![
            b"XACK",
            topic.as_bytes(),
            self.group.as_bytes(),
            id.as_bytes(),
        ];
        self.c.of_a_stream(&parts, Duration::ZERO).map(|_| ())
    }
}

/// Whoever listens to a channel.
pub struct Listening {
    c: Conn,
    topics: Vec<String>,
    /// When the server was last asked whether it is there.
    asked: Instant,
}

/// Whether a name stands for several.
fn is_pattern(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

impl Listening {
    pub fn open(a: &Address, topics: &[String]) -> Result<Listening, String> {
        let mut c = Conn::open(a)?;
        for t in topics {
            let word = match is_pattern(t) {
                true => "PSUBSCRIBE",
                false => "SUBSCRIBE",
            };
            c.line.send(&command(&[word.as_bytes(), t.as_bytes()]))?;
        }
        Ok(Listening {
            c,
            topics: topics.to_vec(),
            asked: Instant::now(),
        })
    }
}

impl Hearer for Listening {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let end = Instant::now() + wait;
        loop {
            // A connection that is gone says nothing of itself.
            if self.asked.elapsed() > Duration::from_secs(20) {
                self.asked = Instant::now();
                self.c.line.send(&command(&[b"PING"]))?;
            }
            let left = end.saturating_duration_since(Instant::now());
            let said = match self.c.next(left)? {
                None => return Ok(None),
                Some(Said::Error(m)) => return Err(m),
                Some(said) => said.list(),
            };
            let words: Vec<String> = said.iter().take(3).map(Said::text).collect();
            let named = |t: &str| self.topics.iter().position(|x| x == t);
            let (topic, by) = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["message", at, _] => (at.to_string(), named(at)),
                ["pmessage", pattern, at] => (at.to_string(), named(pattern)),
                _ => continue,
            };
            let Some(Said::Text(body)) = said.into_iter().next_back() else {
                continue;
            };
            return Ok(Some(Came {
                topic,
                key: None,
                by,
                id: None,
                headers: HashMap::new(),
                body,
                mark: Mark::None,
            }));
        }
    }

    fn took(&mut self, _: &Mark) -> Result<(), String> {
        Ok(())
    }

    fn note(&self) -> Option<String> {
        Some("a channel of Redis keeps nothing: what is sent while this server is down is lost (a stream keeps it: `redis://`)".into())
    }
}

/// Whether a pattern of channels takes this one in, as Redis reads one: `*`
/// is any text, `?` a character, `[ab]` and `[a-c]` one of these, `\` before
/// a sign is the sign.
pub fn fits(pattern: &str, name: &str) -> bool {
    fn at(p: &[char], n: &[char]) -> bool {
        let (mut i, mut j) = (0, 0);
        // Where the last `*` stood, and how much it took.
        let mut star: Option<(usize, usize)> = None;
        while j < n.len() {
            match one(&p[i..], n[j]) {
                Some(used) if p[i] != '*' => {
                    i += used;
                    j += 1;
                }
                _ if p.get(i) == Some(&'*') => {
                    star = Some((i + 1, j));
                    i += 1;
                }
                _ => match star {
                    Some((after, took)) => {
                        star = Some((after, took + 1));
                        i = after;
                        j = took + 1;
                    }
                    None => return false,
                },
            }
        }
        p[i..].iter().all(|c| *c == '*')
    }
    /// How much of the pattern this character takes, if it is of it.
    fn one(p: &[char], c: char) -> Option<usize> {
        match p {
            [] => None,
            ['*', ..] => Some(1),
            ['?', ..] => Some(1),
            ['\\', x, ..] => (*x == c).then_some(2),
            ['[', rest @ ..] => {
                let (not, rest, before) = match rest {
                    ['^', r @ ..] => (true, r, 2),
                    r => (false, r, 1),
                };
                let end = rest.iter().position(|x| *x == ']').unwrap_or(rest.len());
                let set = &rest[..end];
                let mut is = false;
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        let (a, b) = (set[k].min(set[k + 2]), set[k].max(set[k + 2]));
                        is |= (a..=b).contains(&c);
                        k += 3;
                    } else {
                        is |= set[k] == c;
                        k += 1;
                    }
                }
                (is != not).then_some((before + end + 1).min(p.len()))
            }
            [x, ..] => (*x == c).then_some(1),
        }
    }
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    at(&p, &n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_once_it_is_whole() {
        let all = b"*2\r\n$3\r\nabc\r\n*2\r\n:7\r\n$-1\r\n+OK\r\n";
        let first = all.len() - 5;
        for n in 1..first {
            assert_eq!(length(&all[..n]).unwrap(), None, "{n}");
        }
        assert_eq!(length(all).unwrap(), Some(first));
        let (said, _) = read(all, 0, DEEP).unwrap().unwrap();
        let of = |s: &str| Said::Text(s.into());
        let inner = Said::List(vec![Said::Number(7), Said::None]);
        assert_eq!(said, Said::List(vec![of("abc"), inner]));
        assert!(length(b"HTTP/1.1 400 Bad Request\r\n").is_err());
        assert!(length(&b"*1\r\n".repeat(40)).is_err());
        assert!(length(b"$99999999999\r\n").is_err());
        assert_eq!(
            length(b"\r\n").unwrap_err(),
            "what answers is no Redis server"
        );
    }

    #[test]
    fn an_entry_is_a_message_or_a_record() {
        let of = |all: &[&str]| entry(all.iter().map(|s| Said::Text((*s).into())).collect());
        let (h, b) = of(&[
            "Content-Type",
            "text/plain",
            "ce_type",
            "x",
            "data",
            "hello",
        ]);
        assert_eq!(b, b"hello");
        assert_eq!(h["content-type"], "text/plain");
        assert_eq!(h["ce-type"], "x");
        let (h, b) = of(&["number", "P1", "weight", "3"]);
        assert!(h.is_empty());
        assert_eq!(b, br#"{"number":"P1","weight":"3"}"#);
    }

    #[test]
    fn a_pattern_names_its_channels() {
        for (p, n, yes) in [
            ("news", "news", true),
            ("news", "new", false),
            ("news.*", "news.art", true),
            ("news.*", "news.", true),
            ("news.*", "news", false),
            ("*", "", true),
            ("h?llo", "hello", true),
            ("h?llo", "hllo", false),
            ("h[ae]llo", "hallo", true),
            ("h[^e]llo", "hello", false),
            ("h[a-c]llo", "hbllo", true),
            ("h[a-c]llo", "hdllo", false),
            ("a*b*c", "a1b2b3c", true),
            ("a*b*c", "a1b2b3", false),
            (r"a\*", "a*", true),
            (r"a\*", "ab", false),
            ("[", "[", false),
        ] {
            assert_eq!(fits(p, n), yes, "{p} {n}");
        }
    }
}
