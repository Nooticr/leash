//! A NATS client of the size Leash needs: plain TCP, a thread that reads, and
//! just enough JetStream (a stream, durable push consumers with explicit
//! acknowledgements, publishing with a message id, and a key-value bucket for
//! who is up). It is written here and not taken from a crate because the
//! engine is synchronous and threaded, links nothing it does not need, and is
//! held to `cargo deny`: the clients there are asynchronous (a runtime) or
//! unmaintained.
//!
//! Not here: TLS (`tls://` is refused: run it inside a private network, or
//! behind a proxy that terminates TLS), clusters (the first address of a
//! comma-separated list that answers is used), JWT and NKey credentials (a
//! user and password, or a token, in the URL: `nats://user:pass@host`).

use crate::transport::{self, Consumer, Message, Presence, Transport};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long JetStream remembers ids it has seen: a publisher that crashed and
/// publishes again within it is deduplicated by the server.
const DUPLICATE_WINDOW: Duration = Duration::from_secs(24 * 3600);
/// How long a signal is kept in the stream: as long as an inbox keeps it.
const KEPT: Duration = Duration::from_secs(7 * 86_400);
/// How long a delivery may go unacknowledged before it is offered again.
const ACK_WAIT: Duration = Duration::from_secs(30);

fn ns(d: Duration) -> u64 {
    d.as_nanos() as u64
}

/// A message from the server.
struct Msg {
    subject: String,
    reply: Option<String>,
    headers: HashMap<String, String>,
    /// The status of a message that is only a status: 503 (nobody is
    /// listening), 408 (a request timed out).
    status: Option<u16>,
    payload: Vec<u8>,
}

struct Conn {
    writer: Mutex<TcpStream>,
    subs: Mutex<HashMap<u64, Sender<Msg>>>,
    next_sid: AtomicU64,
    alive: Mutex<bool>,
    inbox: String,
}

static CONN_COUNT: AtomicU64 = AtomicU64::new(0);

fn token() -> String {
    format!(
        "{:x}{:x}{:x}",
        crate::inbox::now_ms(),
        std::process::id(),
        CONN_COUNT.fetch_add(1, Ordering::SeqCst)
    )
}

impl Conn {
    fn connect(addr: &str, auth: &Auth) -> Result<Arc<Conn>, String> {
        let sock = std::net::ToSocketAddrs::to_socket_addrs(addr)
            .map_err(|e| format!("{addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("{addr}: no address"))?;
        let stream = TcpStream::connect_timeout(&sock, Duration::from_secs(5))
            .map_err(|e| format!("{addr}: {e}"))?;
        let _ = stream.set_nodelay(true);
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        // The server speaks first.
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| format!("{addr}: {e}"))?;
        let info: Value = line
            .strip_prefix("INFO ")
            .and_then(|j| serde_json::from_str(j.trim()).ok())
            .ok_or_else(|| {
                format!(
                    "{addr}: this is not a NATS server (it said `{}`)",
                    line.trim()
                )
            })?;
        if info["tls_required"] == true {
            return Err(format!(
                "{addr}: the server requires TLS, which this Leash does not speak yet: reach it inside a private network, or through a proxy that ends TLS"
            ));
        }
        if info["headers"] != true || info["jetstream"] != true {
            return Err(format!(
                "{addr}: the server has no JetStream (start it with `nats-server -js`)"
            ));
        }
        let mut connect = json!({
            "verbose": false, "pedantic": false, "headers": true, "no_responders": true,
            "lang": "rust", "version": transport::VERSION, "protocol": 1,
            "name": format!("leash-{}", transport::VERSION),
        });
        match auth {
            Auth::None => {}
            Auth::Token(t) => connect["auth_token"] = json!(t),
            Auth::User(u, p) => {
                connect["user"] = json!(u);
                connect["pass"] = json!(p);
            }
        }
        let mut writer = stream;
        writer
            .write_all(format!("CONNECT {connect}\r\nPING\r\n").as_bytes())
            .map_err(|e| format!("{addr}: {e}"))?;
        // The answer to the PING says the server took the CONNECT.
        loop {
            line.clear();
            reader
                .read_line(&mut line)
                .map_err(|e| format!("{addr}: {e}"))?;
            let l = line.trim();
            if l == "PONG" {
                break;
            }
            if l.starts_with("-ERR") {
                return Err(format!("{addr}: {l}"));
            }
            if l.is_empty() {
                return Err(format!("{addr}: the server closed the connection"));
            }
        }
        let conn = Arc::new(Conn {
            writer: Mutex::new(writer),
            subs: Mutex::new(HashMap::new()),
            next_sid: AtomicU64::new(1),
            alive: Mutex::new(true),
            inbox: format!("_INBOX.{}", token()),
        });
        let c = conn.clone();
        std::thread::spawn(move || {
            let _ = c.read_loop(reader);
            *c.alive.lock().unwrap_or_else(|e| e.into_inner()) = false;
            // Whoever waits on a subscription is let go.
            c.subs.lock().unwrap_or_else(|e| e.into_inner()).clear();
        });
        Ok(conn)
    }

    fn alive(&self) -> bool {
        *self.alive.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_loop(&self, mut r: BufReader<TcpStream>) -> Result<(), String> {
        let mut line = String::new();
        loop {
            line.clear();
            if r.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                return Ok(());
            }
            let l = line.trim_end();
            let mut w = l.split(' ');
            match w.next() {
                Some("PING") => {
                    self.send(b"PONG\r\n")?;
                }
                Some("MSG") => {
                    // MSG <subject> <sid> [reply] <bytes>
                    let p: Vec<&str> = w.collect();
                    let (subject, sid, reply, n) = match p.as_slice() {
                        [s, sid, n] => (*s, *sid, None, *n),
                        [s, sid, rp, n] => (*s, *sid, Some(*rp), *n),
                        _ => return Err(format!("bad MSG line `{l}`")),
                    };
                    let n: usize = n.parse().map_err(|_| format!("bad MSG line `{l}`"))?;
                    let payload = read_exact(&mut r, n)?;
                    self.deliver(
                        sid,
                        Msg {
                            subject: subject.to_string(),
                            reply: reply.map(String::from),
                            headers: HashMap::new(),
                            status: None,
                            payload,
                        },
                    );
                }
                Some("HMSG") => {
                    // HMSG <subject> <sid> [reply] <hdr bytes> <total bytes>
                    let p: Vec<&str> = w.collect();
                    let (subject, sid, reply, h, t) = match p.as_slice() {
                        [s, sid, h, t] => (*s, *sid, None, *h, *t),
                        [s, sid, rp, h, t] => (*s, *sid, Some(*rp), *h, *t),
                        _ => return Err(format!("bad HMSG line `{l}`")),
                    };
                    let (h, t): (usize, usize) = match (h.parse(), t.parse()) {
                        (Ok(h), Ok(t)) if h <= t => (h, t),
                        _ => return Err(format!("bad HMSG line `{l}`")),
                    };
                    let body = read_exact(&mut r, t)?;
                    let (headers, status) = parse_headers(&body[..h]);
                    self.deliver(
                        sid,
                        Msg {
                            subject: subject.to_string(),
                            reply: reply.map(String::from),
                            headers,
                            status,
                            payload: body[h..].to_vec(),
                        },
                    );
                }
                Some("-ERR") => eprintln!("leash: nats: {l}"),
                // INFO again (a cluster changed), +OK, PONG.
                _ => {}
            }
        }
    }

    fn deliver(&self, sid: &str, m: Msg) {
        let Ok(sid) = sid.parse::<u64>() else { return };
        let to = self
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&sid)
            .cloned();
        if let Some(to) = to {
            let _ = to.send(m);
        }
    }

    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        if !self.alive() {
            return Err("the connection to NATS is gone".into());
        }
        self.writer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .write_all(bytes)
            .map_err(|e| {
                *self.alive.lock().unwrap_or_else(|e| e.into_inner()) = false;
                format!("the connection to NATS is gone: {e}")
            })
    }

    fn subscribe(&self, subject: &str) -> Result<(u64, Receiver<Msg>), String> {
        let sid = self.next_sid.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(sid, tx);
        self.send(format!("SUB {subject} {sid}\r\n").as_bytes())?;
        Ok((sid, rx))
    }

    fn unsubscribe(&self, sid: u64) {
        self.subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&sid);
        let _ = self.send(format!("UNSUB {sid}\r\n").as_bytes());
    }

    fn publish(
        &self,
        subject: &str,
        reply: Option<&str>,
        headers: &[(&str, &str)],
        payload: &[u8],
    ) -> Result<(), String> {
        let mut out = Vec::with_capacity(payload.len() + 128);
        let reply = reply.map(|r| format!("{r} ")).unwrap_or_default();
        if headers.is_empty() {
            out.extend_from_slice(format!("PUB {subject} {reply}{}\r\n", payload.len()).as_bytes());
        } else {
            let mut h = String::from("NATS/1.0\r\n");
            for (k, v) in headers {
                h.push_str(&format!("{k}: {v}\r\n"));
            }
            h.push_str("\r\n");
            out.extend_from_slice(
                format!(
                    "HPUB {subject} {reply}{} {}\r\n",
                    h.len(),
                    h.len() + payload.len()
                )
                .as_bytes(),
            );
            out.extend_from_slice(h.as_bytes());
        }
        out.extend_from_slice(payload);
        out.extend_from_slice(b"\r\n");
        self.send(&out)
    }

    /// One request, one answer.
    fn request(
        &self,
        subject: &str,
        headers: &[(&str, &str)],
        payload: &[u8],
        wait: Duration,
    ) -> Result<Msg, String> {
        let reply = format!("{}.{}", self.inbox, token());
        let (sid, rx) = self.subscribe(&reply)?;
        let sent = self.publish(subject, Some(&reply), headers, payload);
        let got = match sent {
            Ok(()) => rx.recv_timeout(wait).map_err(|e| match e {
                RecvTimeoutError::Timeout => format!("no answer from NATS to `{subject}`"),
                RecvTimeoutError::Disconnected => "the connection to NATS is gone".to_string(),
            }),
            Err(e) => Err(e),
        };
        self.unsubscribe(sid);
        let m = got?;
        if m.status == Some(503) {
            return Err(format!("nothing answers `{subject}` (is JetStream on?)"));
        }
        Ok(m)
    }

    /// A JetStream API call: the answer's JSON, or the error it carries.
    fn api(&self, subject: &str, body: &Value) -> Result<Value, String> {
        let m = self.request(
            subject,
            &[],
            body.to_string().as_bytes(),
            Duration::from_secs(10),
        )?;
        let v: Value = serde_json::from_slice(&m.payload)
            .map_err(|e| format!("`{subject}`: not JSON: {e}"))?;
        if let Some(e) = v.get("error") {
            return Err(format!(
                "{}\u{1}{}",
                e["err_code"].as_u64().unwrap_or(0),
                e["description"].as_str().unwrap_or("an error")
            ));
        }
        Ok(v)
    }
}

fn read_exact(r: &mut BufReader<TcpStream>, n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n + 2];
    r.read_exact(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(n);
    Ok(buf)
}

fn parse_headers(b: &[u8]) -> (HashMap<String, String>, Option<u16>) {
    let text = String::from_utf8_lossy(b);
    let mut lines = text.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.strip_prefix("NATS/1.0"))
        .and_then(|r| r.split_whitespace().next())
        .and_then(|c| c.parse().ok());
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    (headers, status)
}

/// The text of an error: its JetStream code and the description it carries.
fn api_code(e: &str) -> u64 {
    e.split_once('\u{1}')
        .and_then(|(c, _)| c.parse().ok())
        .unwrap_or(0)
}

fn api_text(e: &str) -> String {
    e.split_once('\u{1}')
        .map(|(_, d)| d)
        .unwrap_or(e)
        .to_string()
}

#[derive(Clone)]
enum Auth {
    None,
    Token(String),
    User(String, String),
}

/// NATS JetStream as a `Transport`.
pub struct Nats {
    addrs: Vec<String>,
    auth: Auth,
    shown: String,
    conn: Mutex<Option<Arc<Conn>>>,
    ack_wait: Duration,
}

impl Nats {
    /// How long a delivery may go unacknowledged before it is offered again
    /// (30 seconds; shorter for a test that loses acknowledgements on purpose).
    pub fn with_ack_wait(mut self, d: Duration) -> Nats {
        self.ack_wait = d;
        self
    }

    /// `nats://[user:pass@|token@]host[:port][,host2[:port]]`.
    pub fn new(url: &str) -> Result<Nats, String> {
        if url.starts_with("tls://") {
            return Err("tls:// is not spoken yet: use `nats://` inside a private network, or a proxy that ends TLS".into());
        }
        let rest = url
            .strip_prefix("nats://")
            .ok_or_else(|| format!("`{url}` is not a nats:// address"))?;
        let (auth, hosts) = match rest.rsplit_once('@') {
            Some((a, h)) => (
                match a.split_once(':') {
                    Some((u, p)) => Auth::User(u.to_string(), p.to_string()),
                    None => Auth::Token(a.to_string()),
                },
                h,
            ),
            None => (Auth::None, rest),
        };
        let addrs: Vec<String> = hosts
            .trim_end_matches('/')
            .split(',')
            .filter(|h| !h.is_empty())
            .map(|h| {
                if h.contains(':') {
                    h.to_string()
                } else {
                    format!("{h}:4222")
                }
            })
            .collect();
        if addrs.is_empty() {
            return Err(format!("`{url}`: no host"));
        }
        Ok(Nats {
            shown: format!("nats://{}", addrs.join(",")),
            addrs,
            auth,
            conn: Mutex::new(None),
            ack_wait: ACK_WAIT,
        })
    }

    /// The live connection, made again if the last one is gone.
    fn conn(&self) -> Result<Arc<Conn>, String> {
        let mut held = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = held.as_ref().filter(|c| c.alive()) {
            return Ok(c.clone());
        }
        let mut last = String::new();
        for a in &self.addrs {
            match Conn::connect(a, &self.auth) {
                Ok(c) => {
                    *held = Some(c.clone());
                    return Ok(c);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// The stream and the bucket exist, with the configuration every member
    /// asks for. An existing one with the same name is taken as it is.
    fn make_stream(&self, name: &str, config: Value) -> Result<(), String> {
        let c = self.conn()?;
        match c.api(&format!("$JS.API.STREAM.CREATE.{name}"), &config) {
            Ok(_) => Ok(()),
            // Another member made it first, perhaps with a newer Leash: it is
            // what the workspace has agreed on.
            Err(e) if api_code(&e) == 10058 => Ok(()),
            Err(e) => Err(format!("stream {name}: {}", api_text(&e))),
        }
    }
}

impl Transport for Nats {
    fn describe(&self) -> String {
        self.shown.clone()
    }

    fn prepare(&self, workspace: &str) -> Result<(), String> {
        let ws = transport::subject_of(workspace, "x");
        let base = ws.trim_end_matches(".signal.x");
        self.make_stream(
            &transport::stream_of(workspace),
            json!({
                "name": transport::stream_of(workspace),
                "subjects": [format!("{base}.signal.>"), format!("{base}.dead.>")],
                "retention": "limits", "storage": "file", "discard": "old",
                "max_age": ns(KEPT), "duplicate_window": ns(DUPLICATE_WINDOW),
                "num_replicas": 1,
            }),
        )?;
        let bucket = transport::bucket_of(workspace);
        self.make_stream(
            &format!("KV_{bucket}"),
            json!({
                "name": format!("KV_{bucket}"),
                "subjects": [format!("$KV.{bucket}.>")],
                "retention": "limits", "storage": "memory", "discard": "old",
                "max_msgs_per_subject": 1, "max_age": ns(transport::PRESENCE_TTL),
                "allow_direct": true, "num_replicas": 1, "max_msg_size": 4096,
            }),
        )
    }

    fn publish(&self, subject: &str, id: &str, payload: &[u8]) -> Result<(), String> {
        let c = self.conn()?;
        let headers: Vec<(&str, &str)> = if id.is_empty() {
            vec![]
        } else {
            vec![("Nats-Msg-Id", id)]
        };
        let m = c.request(subject, &headers, payload, Duration::from_secs(10))?;
        let v: Value = serde_json::from_slice(&m.payload)
            .map_err(|e| format!("`{subject}`: the log's answer is not JSON: {e}"))?;
        if let Some(e) = v.get("error") {
            return Err(format!(
                "`{subject}`: {}",
                e["description"].as_str().unwrap_or("refused")
            ));
        }
        // `"duplicate": true` is the log saying it has it already: published.
        Ok(())
    }

    fn consumer(
        &self,
        workspace: &str,
        durable: &str,
        filter: &str,
    ) -> Result<Box<dyn Consumer>, String> {
        let mut c = NatsConsumer {
            nats: Nats {
                addrs: self.addrs.clone(),
                auth: self.auth.clone(),
                shown: self.shown.clone(),
                // A connection of its own: a consumer that waits does not hold
                // up what publishes.
                conn: Mutex::new(None),
                ack_wait: self.ack_wait,
            },
            stream: transport::stream_of(workspace),
            durable: durable.to_string(),
            filter: filter.to_string(),
            deliver: format!(
                "_LEASH.deliver.{}.{}",
                transport::stream_of(workspace),
                durable
            ),
            sub: None,
        };
        c.attach()?;
        Ok(Box::new(c))
    }

    fn beat(&self, workspace: &str, member: &str, info: &Value) -> Result<(), String> {
        let bucket = transport::bucket_of(workspace);
        self.publish(
            &format!("$KV.{bucket}.{member}"),
            "",
            info.to_string().as_bytes(),
        )
    }

    fn presence(&self, workspace: &str, names: &[String]) -> Result<Vec<Presence>, String> {
        let bucket = transport::bucket_of(workspace);
        let c = self.conn()?;
        let mut out = vec![];
        for n in names {
            let got = c.api(
                &format!("$JS.API.STREAM.MSG.GET.KV_{bucket}"),
                &json!({"last_by_subj": format!("$KV.{bucket}.{n}")}),
            );
            match got {
                Ok(v) => {
                    let data = v["message"]["data"].as_str().unwrap_or("");
                    if let Some(info) =
                        base64(data).and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    {
                        out.push(Presence {
                            member: n.clone(),
                            info,
                        });
                    }
                }
                // No message: it expired (the member stopped), or never was.
                Err(e) if api_code(&e) == 10037 || api_code(&e) == 10059 => {}
                Err(e) => return Err(api_text(&e)),
            }
        }
        Ok(out)
    }
}

/// A durable push consumer: the server sends to a subject of its own, and each
/// message is acknowledged by a reply to the subject it came with.
struct NatsConsumer {
    nats: Nats,
    stream: String,
    durable: String,
    filter: String,
    deliver: String,
    sub: Option<(Arc<Conn>, u64, Receiver<Msg>)>,
}

impl NatsConsumer {
    /// The durable consumer exists, and this is subscribed to where it sends.
    fn attach(&mut self) -> Result<(), String> {
        let c = self.nats.conn()?;
        let (sid, rx) = c.subscribe(&self.deliver)?;
        let made = c.api(
            &format!(
                "$JS.API.CONSUMER.DURABLE.CREATE.{}.{}",
                self.stream, self.durable
            ),
            &json!({
                "stream_name": self.stream,
                "config": {
                    "durable_name": self.durable,
                    "deliver_subject": self.deliver,
                    "deliver_policy": "all",
                    "ack_policy": "explicit",
                    "ack_wait": ns(self.nats.ack_wait),
                    "max_deliver": transport::MAX_ATTEMPTS * 2,
                    "max_ack_pending": 256,
                    "filter_subject": self.filter,
                    "replay_policy": "instant",
                },
            }),
        );
        if let Err(e) = made {
            c.unsubscribe(sid);
            return Err(format!("consumer {}: {}", self.durable, api_text(&e)));
        }
        self.sub = Some((c, sid, rx));
        Ok(())
    }

    fn answer(&mut self, m: &Message, what: &[u8]) -> Result<(), String> {
        let Some((c, _, _)) = &self.sub else {
            return Err("not attached".into());
        };
        if !c.alive() {
            return Err("the connection to NATS is gone".into());
        }
        c.publish(&m.token, None, &[], what)
    }
}

impl Consumer for NatsConsumer {
    fn next(&mut self, wait: Duration) -> Result<Option<Message>, String> {
        if self.sub.as_ref().is_none_or(|(c, _, _)| !c.alive()) {
            self.sub = None;
            self.attach()?;
        }
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some((_, _, rx)) = &self.sub else {
                return Ok(None);
            };
            match rx.recv_timeout(left.max(Duration::from_millis(1))) {
                Ok(m) => {
                    // A status (idle heartbeat, flow control) has no payload
                    // and no ack subject.
                    let Some(reply) = m.reply.clone().filter(|r| r.starts_with("$JS.ACK.")) else {
                        if m.status.is_some() {
                            if let Some(r) = &m.reply {
                                if let Some((c, _, _)) = &self.sub {
                                    let _ = c.publish(r, None, &[], b"");
                                }
                            }
                        }
                        if Instant::now() >= until {
                            return Ok(None);
                        }
                        continue;
                    };
                    let parts: Vec<&str> = reply.split('.').collect();
                    let attempt = match parts.len() {
                        9 => parts[4].parse().unwrap_or(1),
                        n if n >= 11 => parts[n - 6].parse().unwrap_or(1),
                        _ => 1,
                    };
                    return Ok(Some(Message {
                        subject: m.subject,
                        id: m.headers.get("Nats-Msg-Id").cloned().unwrap_or_default(),
                        payload: m.payload,
                        attempt,
                        token: reply,
                    }));
                }
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    self.sub = None;
                    return Err("the connection to NATS is gone".into());
                }
            }
        }
    }

    fn ack(&mut self, m: &Message) -> Result<(), String> {
        self.answer(m, b"+ACK")
    }

    fn nak(&mut self, m: &Message, delay: Duration) -> Result<(), String> {
        let body = format!("-NAK {}", json!({"delay": ns(delay)}));
        self.answer(m, body.as_bytes())
    }

    fn term(&mut self, m: &Message) -> Result<(), String> {
        self.answer(m, b"+TERM")
    }
}

/// Base64, as the server gives a stored message's data.
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_headers_and_urls() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("eyJhIjoxfQ").unwrap(), b"{\"a\":1}");
        let (h, s) = parse_headers(b"NATS/1.0\r\nNats-Msg-Id: a:b\r\n\r\n");
        assert_eq!(h["Nats-Msg-Id"], "a:b");
        assert_eq!(s, None);
        let (_, s) = parse_headers(b"NATS/1.0 503\r\n\r\n");
        assert_eq!(s, Some(503));
        let n = Nats::new("nats://u:p@h1,h2:5000").unwrap();
        assert_eq!(n.addrs, vec!["h1:4222", "h2:5000"]);
        assert!(matches!(n.auth, Auth::User(..)));
        assert!(Nats::new("tls://x").is_err());
        assert_eq!(api_code("10058\u{1}in use"), 10058);
    }
}
