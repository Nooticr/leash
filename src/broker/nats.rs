//! NATS: a message goes to a subject, and is kept if a stream of JetStream
//! takes that subject. What is kept is heard at least once, from a durable
//! consumer; what no stream keeps is heard by who listens at that moment.
//!
//! The connection is that of `nats.rs`, which carries signals between the
//! members of a workspace.

use super::{header_name, Address, Came, Hearer, Mark, Not, Out, Sender, Who, ANSWER};
use crate::nats::{api_text, Conn, Msg};
use crate::natsauth::{self, Auth};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many messages are asked for at once, and for how long.
const AHEAD: usize = 32;
const ASKED: Duration = Duration::from_secs(25);
/// How long the server waits before it gives a message again.
const AGAIN: Duration = Duration::from_secs(30);

fn connect(a: &Address) -> Result<Arc<Conn>, String> {
    // The variable of `key:` may hold a credentials file, or an NKey's seed.
    let auth = match a.key.as_deref().map(str::trim) {
        Some(k) if k.contains("BEGIN NATS USER JWT") => {
            let (jwt, key) = natsauth::parse_creds(k)?;
            Auth::Jwt(jwt, key)
        }
        Some(k) if k.starts_with("SU") && !k.contains(':') && k.len() > 50 => {
            Auth::NKey(natsauth::NKey::from_seed(k)?)
        }
        _ if a.token.is_some() => Auth::Token(a.token.clone().unwrap_or_default()),
        _ => match (&a.user, &a.password) {
            (Some(u), Some(p)) => Auth::User(u.clone(), p.clone()),
            (Some(t), None) | (None, Some(t)) => Auth::Token(t.clone()),
            (None, None) => Auth::None,
        },
    };
    crate::nats::open(&a.hosts, a.tls, auth, super::clear_is_allowed())
}

pub struct Sending {
    c: Arc<Conn>,
    /// Whether a stream keeps a subject, as it was when it was asked.
    kept: HashMap<String, (bool, Instant)>,
}

/// The stream that keeps what is sent to a subject.
fn stream_of(c: &Conn, subject: &str) -> Result<Option<String>, String> {
    if !c.keeps {
        return Ok(None);
    }
    let got = c
        .api("$JS.API.STREAM.NAMES", &json!({"subject": subject}))
        .map_err(|e| format!("\"{subject}\": {}", api_text(&e)))?;
    Ok(got["streams"][0].as_str().map(String::from))
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.c.close();
    }
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending {
            c: connect(a)?,
            kept: HashMap::new(),
        })
    }

    fn is_kept(&mut self, subject: &str) -> Result<bool, String> {
        match self.kept.get(subject) {
            Some((k, at)) if at.elapsed() < Duration::from_secs(60) => return Ok(*k),
            _ => {}
        }
        let new = !self.kept.contains_key(subject);
        let k = stream_of(&self.c, subject)?.is_some();
        if !k && new {
            eprintln!(
                "leash: NATS: no stream keeps \"{subject}\": it reaches only who listens at that moment (`nats stream add` makes one)"
            );
        }
        self.kept.insert(subject.to_string(), (k, Instant::now()));
        Ok(k)
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let mut headers: Vec<(&str, &str)> = vec![];
        let kept = self.is_kept(m.to).map_err(Not::Yet)?;
        if kept {
            // (The stream takes one id once, for as long as its window.)
            headers.push(("Nats-Msg-Id", m.id));
        }
        headers.extend(m.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        if !kept {
            return (self.c.publish(m.to, None, &headers, m.body))
                .and_then(|_| self.c.flush(ANSWER))
                .map_err(Not::Yet);
        }
        let got = self.c.request(m.to, &headers, m.body, ANSWER);
        let got = got.map_err(|e| {
            self.kept.clear();
            Not::Yet(e)
        })?;
        let said: Value = serde_json::from_slice(&got.payload).unwrap_or(Value::Null);
        match said["error"]["description"].as_str() {
            Some(why) => Err(Not::Yet(format!("\"{}\": {why}", m.to))),
            None => Ok(()),
        }
    }
}

/// How one subject is heard.
enum From {
    /// A durable consumer of the stream that keeps it.
    Stream {
        stream: String,
        consumer: String,
        inbox: String,
        /// How many of the ones asked for are still to come, and until when.
        open: usize,
        until: Instant,
    },
    /// Whoever listens.
    Now,
}

pub struct Hearing {
    c: Arc<Conn>,
    rx: Receiver<Msg>,
    from: HashMap<u64, (usize, From)>,
    /// The one that was given and is not dealt with yet.
    given: Option<String>,
    note: Option<String>,
}

impl Drop for Hearing {
    /// What came and was not dealt with goes back at once: the server would
    /// wait a while before it gives it again.
    fn drop(&mut self) {
        let left = self.rx.try_iter().filter_map(|m| m.reply);
        for reply in self.given.take().into_iter().chain(left) {
            if reply.starts_with("$JS.ACK.") {
                let _ = self.c.publish(&reply, None, &[], b"-NAK");
            }
        }
        let _ = self.c.flush(Duration::from_secs(2));
        self.c.close();
    }
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let c = connect(a)?;
        let (tx, rx) = channel();
        let mut from = HashMap::new();
        let mut lost = vec![];
        for (i, t) in topics.iter().enumerate() {
            let Some(stream) = stream_of(&c, t)? else {
                let sid = c.subscribe_to(t, Some(who.name()), tx.clone())?;
                from.insert(sid, (i, From::Now));
                lost.push(format!("\"{t}\""));
                continue;
            };
            let whole = crate::events::hash_of(&json!(t));
            let consumer = format!("{}-{}", plain(who.name()), &whole[whole.len() - 8..]);
            c.api(
                &format!("$JS.API.CONSUMER.DURABLE.CREATE.{stream}.{consumer}"),
                &json!({
                    "stream_name": stream,
                    "config": {
                        "durable_name": consumer,
                        // What is sent from the first time it listens.
                        "deliver_policy": "new",
                        "ack_policy": "explicit",
                        "ack_wait": AGAIN.as_nanos() as u64,
                        "max_ack_pending": 256,
                        "filter_subject": t,
                        "replay_policy": "instant",
                    },
                }),
            )
            .map_err(|e| format!("\"{t}\", in the stream {stream}: {}", api_text(&e)))?;
            let inbox = format!("{}.hear.{i}", c.inbox);
            let sid = c.subscribe_to(&inbox, None, tx.clone())?;
            from.insert(
                sid,
                (
                    i,
                    From::Stream {
                        stream,
                        consumer,
                        inbox,
                        open: 0,
                        until: Instant::now(),
                    },
                ),
            );
        }
        c.flush(ANSWER)?;
        let note = (!lost.is_empty()).then(|| {
            format!(
                "no stream keeps what is sent to {}: what comes while this server is down is lost (`nats stream add` makes one)",
                lost.join(", ")
            )
        });
        Ok(Hearing {
            c,
            rx,
            from,
            given: None,
            note,
        })
    }

    /// Asks each stream for more, where few are still to come.
    fn ask(&mut self) -> Result<(), String> {
        for (_, f) in self.from.values_mut() {
            if let From::Stream {
                stream,
                consumer,
                inbox,
                open,
                until,
            } = f
            {
                if *open > 0 && Instant::now() < *until {
                    continue;
                }
                let want = json!({"batch": AHEAD, "expires": ASKED.as_nanos() as u64});
                self.c.publish(
                    &format!("$JS.API.CONSUMER.MSG.NEXT.{stream}.{consumer}"),
                    Some(inbox),
                    &[],
                    want.to_string().as_bytes(),
                )?;
                *open = AHEAD;
                *until = Instant::now() + ASKED + Duration::from_secs(5);
            }
        }
        Ok(())
    }
}

/// A name a consumer may have.
fn plain(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The place in the stream that a reply to a delivery names:
/// `$JS.ACK.<stream>.<consumer>.<times>.<seq>.<seq>.<time>.<left>`, with a
/// domain and an account before the stream on some servers.
fn place(reply: &str) -> Option<String> {
    let w: Vec<&str> = reply.strip_prefix("$JS.ACK.")?.split('.').collect();
    let w = match w.len() {
        7 => &w[..],
        n if n >= 9 => &w[2..9],
        _ => return None,
    };
    // The time as well: a stream made anew counts from one again.
    Some(format!("{}/{}/{}", w[0], w[3], w[5]))
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let end = Instant::now() + wait;
        loop {
            if !self.c.alive() {
                return Err("the connection to NATS is gone".into());
            }
            self.ask()?;
            let left = end.saturating_duration_since(Instant::now());
            let m = match self.rx.recv_timeout(left) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("the connection to NATS is gone".into())
                }
            };
            let Some((i, from)) = self.from.get_mut(&m.sid) else {
                continue;
            };
            let mark = match from {
                From::Now => Mark::None,
                From::Stream {
                    consumer,
                    open,
                    until,
                    ..
                } => {
                    if let Some(status) = m.status {
                        match status {
                            100 => {}
                            // The time asked for is over, or there are none.
                            404 | 408 => *open = 0,
                            503 => return Err(format!("the consumer {consumer} is gone")),
                            // Too many ask, or the server is changing over.
                            _ => {
                                *open = 1;
                                *until = Instant::now() + Duration::from_secs(1);
                            }
                        }
                        continue;
                    }
                    *open = open.saturating_sub(1);
                    match &m.reply {
                        Some(r) => Mark::Text(r.clone()),
                        None => continue,
                    }
                }
            };
            let id = match &mark {
                Mark::Text(r) => {
                    self.given = Some(r.clone());
                    place(r)
                }
                _ => None,
            };
            return Ok(Some(Came {
                topic: m.subject,
                key: None,
                by: Some(*i),
                id,
                headers: (m.headers.into_iter())
                    .map(|(k, v)| (header_name(&k), v))
                    .collect(),
                body: m.payload,
                mark,
            }));
        }
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        self.given = None;
        match m {
            Mark::Text(reply) => self.c.publish(reply, None, &[], b"+ACK"),
            _ => Ok(()),
        }
    }

    fn threw(&mut self, m: &Mark) -> Result<(), String> {
        self.given = None;
        match m {
            Mark::Text(reply) => self.c.publish(reply, None, &[], b"+TERM"),
            _ => Ok(()),
        }
    }

    fn note(&self) -> Option<String> {
        self.note.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delivery_names_its_place() {
        assert_eq!(
            place("$JS.ACK.ORDERS.desk.1.42.7.1700000000000000000.3").as_deref(),
            Some("ORDERS/42/1700000000000000000")
        );
        assert_eq!(
            place("$JS.ACK.hub.ACC.ORDERS.desk.1.42.7.17.3.tok").as_deref(),
            Some("ORDERS/42/17")
        );
        assert_eq!(place("$JS.FC.x"), None);
    }
}
