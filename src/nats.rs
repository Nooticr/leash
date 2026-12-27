//! A NATS client of the size Leash needs: plain TCP, a thread that reads, and
//! just enough JetStream (a stream, durable push consumers with explicit
//! acknowledgements, publishing with a message id, and a key-value bucket for
//! who is up). It is written here and not taken from a crate because the
//! engine is synchronous and threaded, links nothing it does not need, and is
//! held to `cargo deny`: the clients there are asynchronous (a runtime) or
//! unmaintained.
//!
//! TLS (`tls://`, and the upgrade a server asks for), NKey and JWT
//! credentials and the refusal of a password in clear text across a network
//! are in `natsauth.rs`; the credentials are named by environment variables,
//! not by flags (see there). Not here: clusters (the first address of a
//! comma-separated list that answers is used).

use crate::natsauth::{self, Auth, Options};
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
/// For how long a change to a document is tried again while others change it.
const CHANGE_WAIT: Duration = Duration::from_secs(30);
/// How large a document may be: under the largest message NATS takes unless
/// it is told otherwise (1 MB).
const DOC_MOST: usize = 1_000_000;
/// JetStream's codes: no such stream, no message on the subject, and a
/// subject written since the revision it was to be written over.
const NO_STREAM: u64 = 10059;
const NO_MESSAGE: u64 = 10037;
const WRONG_SEQUENCE: u64 = 10071;

fn ns(d: Duration) -> u64 {
    d.as_nanos() as u64
}

/// A message from the server.
pub(crate) struct Msg {
    /// The subscription it came for.
    pub(crate) sid: u64,
    pub(crate) subject: String,
    pub(crate) reply: Option<String>,
    pub(crate) headers: HashMap<String, String>,
    /// The status of a message that is only a status: 503 (nobody is
    /// listening), 408 (a request timed out).
    pub(crate) status: Option<u16>,
    pub(crate) payload: Vec<u8>,
}

/// One TLS stream, read by the thread that listens and written by whoever
/// publishes: the socket has a short read timeout, and each side holds the
/// stream only for the moment it uses it.
struct Shared(Arc<Mutex<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>>);

impl Read for Shared {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let r = self.0.lock().unwrap_or_else(|e| e.into_inner()).read(buf);
            match r {
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    std::thread::sleep(Duration::from_millis(2));
                }
                // A server that closes without a TLS goodbye is a closed
                // connection all the same.
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(0),
                other => return other,
            }
        }
    }
}

impl Shared {
    fn shut(&self) {
        let s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = s.sock.shutdown(std::net::Shutdown::Both);
    }
}

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).flush()
    }
}

pub(crate) struct Conn {
    writer: Mutex<Box<dyn Write + Send>>,
    subs: Mutex<HashMap<u64, Sender<Msg>>>,
    next_sid: AtomicU64,
    alive: Mutex<bool>,
    pub(crate) inbox: String,
    /// Whether the server keeps messages (JetStream).
    pub(crate) keeps: bool,
    /// What waits for the server to say that it has read all before.
    pong: Mutex<Vec<Sender<()>>>,
    /// Ends the connection, and the thread that listens with it.
    shut: Box<dyn Fn() + Send + Sync>,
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
    fn connect(addr: &str, cfg: &Config) -> Result<Arc<Conn>, String> {
        let auth = &cfg.auth;
        let sock = std::net::ToSocketAddrs::to_socket_addrs(addr)
            .map_err(|e| format!("{addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("{addr}: no address"))?;
        let stream = TcpStream::connect_timeout(&sock, Duration::from_secs(5))
            .map_err(|e| format!("{addr}: {e}"))?;
        let _ = stream.set_nodelay(true);
        let mut first = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        // The server speaks first.
        let mut line = String::new();
        first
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
        let seen = natsauth::parse_info(&info);
        let tls = natsauth::upgrade(cfg.wants_tls, &seen, addr)?;
        let host = natsauth::host_of(addr);
        natsauth::check_cleartext(auth, tls, host, cfg.opts.allow_cleartext_auth, &cfg.shown)?;
        // Past INFO the server waits for the client: nothing is buffered.
        drop(first);
        type Ends = (
            BufReader<Box<dyn Read + Send>>,
            Box<dyn Write + Send>,
            Box<dyn Fn() + Send + Sync>,
        );
        let (reader, mut writer, shut): Ends = if tls {
            let name = natsauth::server_name(host)?;
            let mut c = rustls::ClientConnection::new(cfg.tls()?, name)
                .map_err(|e| format!("{addr}: TLS: {e}"))?;
            let mut sock = stream;
            while c.is_handshaking() {
                c.complete_io(&mut sock)
                    .map_err(|e| format!("{addr}: TLS handshake: {}", tls_error(&e)))?;
            }
            let _ = sock.set_read_timeout(Some(Duration::from_millis(20)));
            let shared = Arc::new(Mutex::new(rustls::StreamOwned::new(c, sock)));
            let last = Shared(shared.clone());
            (
                BufReader::new(Box::new(Shared(shared.clone()))),
                Box::new(Shared(shared)),
                Box::new(move || last.shut()),
            )
        } else {
            let last = stream.try_clone().map_err(|e| e.to_string())?;
            (
                BufReader::new(Box::new(stream.try_clone().map_err(|e| e.to_string())?)),
                Box::new(stream),
                Box::new(move || {
                    let _ = last.shutdown(std::net::Shutdown::Both);
                }),
            )
        };
        let mut reader = reader;
        let keeps = info["headers"] == true && info["jetstream"] == true;
        if !keeps && cfg.needs_stream {
            return Err(format!(
                "{addr}: the server has no JetStream (start it with `nats-server -js`)"
            ));
        }
        let mut connect = json!({
            "verbose": false, "pedantic": false,
            "headers": info["headers"] == true, "no_responders": info["headers"] == true,
            "lang": "rust", "version": transport::VERSION, "protocol": 1,
            "name": format!("leash-{}", transport::VERSION),
        });
        if tls {
            connect["tls_required"] = json!(true);
        }
        auth.apply(&mut connect, seen.nonce.as_deref())
            .map_err(|e| format!("{addr}: {e}"))?;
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
                return Err(format!("{addr}: {}", natsauth::scrub(l)));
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
            keeps,
            pong: Mutex::new(vec![]),
            shut,
        });
        let c = conn.clone();
        std::thread::spawn(move || {
            let _ = c.read_loop(reader);
            *c.alive.lock().unwrap_or_else(|e| e.into_inner()) = false;
            // Whoever waits on a subscription is let go.
            c.subs.lock().unwrap_or_else(|e| e.into_inner()).clear();
            c.pong.lock().unwrap_or_else(|e| e.into_inner()).clear();
        });
        Ok(conn)
    }

    pub(crate) fn close(&self) {
        (self.shut)();
    }

    pub(crate) fn alive(&self) -> bool {
        *self.alive.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_loop(&self, mut r: BufReader<Box<dyn Read + Send>>) -> Result<(), String> {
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
                Some("PONG") => {
                    let mut all = self.pong.lock().unwrap_or_else(|e| e.into_inner());
                    if !all.is_empty() {
                        let _ = all.remove(0).send(());
                    }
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
                            sid: 0,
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
                            sid: 0,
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

    fn deliver(&self, sid: &str, mut m: Msg) {
        let Ok(sid) = sid.parse::<u64>() else { return };
        m.sid = sid;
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
        let (tx, rx) = channel();
        Ok((self.subscribe_to(subject, None, tx)?, rx))
    }

    /// Several subscriptions may give to one listener; those of one `group`
    /// share what comes.
    pub(crate) fn subscribe_to(
        &self,
        subject: &str,
        group: Option<&str>,
        to: Sender<Msg>,
    ) -> Result<u64, String> {
        let sid = self.next_sid.fetch_add(1, Ordering::SeqCst);
        self.subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(sid, to);
        let group = group.map(|g| format!("{g} ")).unwrap_or_default();
        self.send(format!("SUB {subject} {group}{sid}\r\n").as_bytes())?;
        Ok(sid)
    }

    /// Waits until the server has read all that was sent.
    pub(crate) fn flush(&self, wait: Duration) -> Result<(), String> {
        let (tx, rx) = channel();
        {
            // (In one step, so that the answers come in the order asked.)
            let mut all = self.pong.lock().unwrap_or_else(|e| e.into_inner());
            all.push(tx);
            self.send(b"PING\r\n")?;
        }
        rx.recv_timeout(wait)
            .map_err(|_| "the connection to NATS is gone".to_string())
    }

    fn unsubscribe(&self, sid: u64) {
        self.subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&sid);
        let _ = self.send(format!("UNSUB {sid}\r\n").as_bytes());
    }

    pub(crate) fn publish(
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
    pub(crate) fn request(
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
    pub(crate) fn api(&self, subject: &str, body: &Value) -> Result<Value, String> {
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

fn read_exact(r: &mut BufReader<Box<dyn Read + Send>>, n: usize) -> Result<Vec<u8>, String> {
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
pub(crate) fn api_code(e: &str) -> u64 {
    e.split_once('\u{1}')
        .and_then(|(c, _)| c.parse().ok())
        .unwrap_or(0)
}

pub(crate) fn api_text(e: &str) -> String {
    e.split_once('\u{1}')
        .map(|(_, d)| d)
        .unwrap_or(e)
        .to_string()
}

/// How to connect, apart from where.
struct Config {
    auth: Auth,
    wants_tls: bool,
    opts: Options,
    /// The address as it may be shown: no credentials.
    shown: String,
    tls: Mutex<Option<Arc<rustls::ClientConfig>>>,
    /// Whether a server that keeps nothing will not do.
    needs_stream: bool,
}

/// A connection for an `events` block (`broker/nats.rs`), to the first of
/// these that answers.
pub(crate) fn open(
    addrs: &[String],
    wants_tls: bool,
    auth: Auth,
    allow_cleartext_auth: bool,
) -> Result<Arc<Conn>, String> {
    let cfg = Config {
        auth,
        wants_tls,
        opts: Options {
            allow_cleartext_auth,
            ..Options::default()
        },
        shown: addrs.join(","),
        tls: Mutex::new(None),
        needs_stream: false,
    };
    let mut said = vec![];
    for a in addrs {
        match Conn::connect(a, &cfg) {
            Ok(c) => return Ok(c),
            Err(m) => said.push(m),
        }
    }
    Err(said.join("; "))
}

impl Config {
    fn tls(&self) -> Result<Arc<rustls::ClientConfig>, String> {
        let mut held = self.tls.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_none() {
            *held = Some(self.opts.tls_config()?);
        }
        Ok(held.clone().expect("just set"))
    }
}

/// What went wrong in a handshake, said so that the cause is the first word.
fn tls_error(e: &std::io::Error) -> String {
    let text = e.to_string();
    if text.contains("UnknownIssuer") {
        format!("{text} (the server's certificate is not signed by a CA this machine trusts: LEASH_NATS_CA names one)")
    } else if text.contains("NotValidForName") {
        format!("{text} (the certificate is not for the host named in the address)")
    } else {
        text
    }
}

/// NATS JetStream as a `Transport`.
pub struct Nats {
    addrs: Vec<String>,
    cfg: Arc<Config>,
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

    /// `nats://` or `tls://` `[user:pass@|token@]host[:port][,host2[:port]]`,
    /// with the TLS and credential files `LEASH_NATS_*` name.
    pub fn new(url: &str) -> Result<Nats, String> {
        Nats::with_options(url, Options::from_env())
    }

    pub fn with_options(url: &str, opts: Options) -> Result<Nats, String> {
        let (wants_tls, rest) = match (url.strip_prefix("tls://"), url.strip_prefix("nats://")) {
            (Some(r), _) => (true, r),
            (_, Some(r)) => (false, r),
            _ => {
                return Err(format!(
                    "`{}` is not a nats:// or tls:// address",
                    natsauth::scrub(url)
                ))
            }
        };
        let had_userinfo = rest.contains('@');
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
        let file_auth = opts.file_auth()?;
        let auth = match (auth, file_auth) {
            (a, Auth::None) => a,
            (Auth::None, f) => f,
            _ => {
                return Err("the address has a user or token, and LEASH_NATS_NKEY/LEASH_NATS_CREDS name credentials too: a connection has one kind".into())
            }
        };
        if had_userinfo {
            // A journal or a log that would hold the whole spec holds no secret.
            crate::redact::register(["LEASH_TRANSPORT".to_string()]);
        }
        let addrs: Vec<String> = hosts
            .trim_end_matches('/')
            .split(',')
            .filter(|h| !h.is_empty())
            .map(|h| {
                let port = if h.starts_with('[') {
                    h.contains("]:")
                } else {
                    h.contains(':')
                };
                if port {
                    h.to_string()
                } else {
                    format!("{h}:4222")
                }
            })
            .collect();
        if addrs.is_empty() {
            return Err(format!("`{url}`: no host"));
        }
        let shown = format!(
            "{}://{}",
            if wants_tls { "tls" } else { "nats" },
            addrs.join(",")
        );
        // A bad file or a half-set pair is said now, not at the first publish.
        if wants_tls {
            opts.tls_config()?;
        }
        Ok(Nats {
            cfg: Arc::new(Config {
                auth,
                wants_tls,
                opts,
                shown: shown.clone(),
                tls: Mutex::new(None),
                needs_stream: true,
            }),
            shown,
            addrs,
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
            match Conn::connect(a, &self.cfg) {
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
                cfg: self.cfg.clone(),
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

    /// A key of a bucket, written only over the revision that was read.
    fn change(
        &self,
        workspace: &str,
        doc: &str,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let bucket = transport::locks_of(workspace);
        let (stream, subject) = (format!("KV_{bucket}"), format!("$KV.{bucket}.{doc}"));
        let until = Instant::now() + CHANGE_WAIT;
        let mut nap = 2;
        loop {
            let c = self.conn()?;
            let got = c.api(
                &format!("$JS.API.STREAM.MSG.GET.{stream}"),
                &json!({"last_by_subj": subject}),
            );
            let (seq, was) = match got {
                Ok(v) => {
                    let data = base64(v["message"]["data"].as_str().unwrap_or(""));
                    // Emptied by hand (`nats kv del`): nothing is held.
                    let was = match data.unwrap_or_default() {
                        b if b.is_empty() => Value::Null,
                        b => serde_json::from_slice(&b)
                            .map_err(|e| format!("`{subject}` is not JSON: {e}"))?,
                    };
                    (v["message"]["seq"].as_u64().unwrap_or(0), was)
                }
                Err(e) if api_code(&e) == NO_MESSAGE => (0, Value::Null),
                Err(e) if api_code(&e) == NO_STREAM && Instant::now() < until => {
                    self.make_stream(
                        &stream,
                        json!({
                            "name": stream, "subjects": [format!("$KV.{bucket}.>")],
                            "retention": "limits", "storage": "file", "discard": "new",
                            "max_msgs_per_subject": 1, "allow_rollup_hdrs": true,
                            "allow_direct": true, "num_replicas": 1,
                        }),
                    )?;
                    continue;
                }
                Err(e) => return Err(api_text(&e)),
            };
            let mut now = was.clone();
            let out = f(&mut now)?;
            // What only asks writes nothing.
            if now == was {
                return Ok(out);
            }
            let body = now.to_string();
            if body.len() > DOC_MOST {
                return Err(format!(
                    "`{subject}` would take {} KB, more than one message holds",
                    body.len() / 1024
                ));
            }
            let m = c.request(
                &subject,
                &[("Nats-Expected-Last-Subject-Sequence", &seq.to_string())],
                body.as_bytes(),
                Duration::from_secs(10),
            )?;
            let v: Value = serde_json::from_slice(&m.payload)
                .map_err(|e| format!("`{subject}`: the answer is not JSON: {e}"))?;
            let Some(e) = v.get("error") else {
                return Ok(out);
            };
            // Somebody wrote it meanwhile: it is read again.
            if e["err_code"] != WRONG_SEQUENCE || Instant::now() >= until {
                return Err(format!(
                    "`{subject}`: {}",
                    e["description"].as_str().unwrap_or("refused")
                ));
            }
            std::thread::sleep(Duration::from_millis(
                nap + u64::from(std::process::id() % 7),
            ));
            nap = (nap * 2).min(100);
        }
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

/// What `leash doctor` says of a transport that is configured: the address
/// with no credentials in it, how TLS will go, which credentials are sent and
/// whether they may be. Nothing is connected: it is what this machine is set
/// to do, and the first line says so when it is wrong.
pub fn report(spec: &str) -> Vec<String> {
    report_with(spec, Options::from_env())
}

pub fn report_with(spec: &str, opts: Options) -> Vec<String> {
    if spec.starts_with("memory://") {
        return vec![format!("transport {spec}: in this process only")];
    }
    let n = match Nats::with_options(spec, opts) {
        Ok(n) => n,
        Err(e) => {
            return vec![format!(
                "transport {}: PROBLEM: {}",
                natsauth::scrub(spec),
                natsauth::scrub(&e)
            )]
        }
    };
    let c = &n.cfg;
    let mut out = vec![format!("transport {}", n.shown)];
    let roots = match &c.opts.ca {
        Some(p) => format!("trusting only the CA in {}", p.display()),
        None => "trusting this machine's CA roots".to_string(),
    };
    let mutual = if c.opts.cert.is_some() {
        ", with a client certificate (mutual TLS)"
    } else {
        ""
    };
    out.push(if c.wants_tls {
        format!("  TLS: required, server certificate verified, {roots}{mutual}")
    } else {
        format!("  TLS: not asked for; if the server requires it, the connection is upgraded ({roots}{mutual}); the server's certificate is always verified")
    });
    out.push(format!("  credentials: {}", c.auth.kind()));
    let all_local = n
        .addrs
        .iter()
        .all(|a| natsauth::is_loopback(natsauth::host_of(a)));
    if c.auth.sends_a_secret() && !c.wants_tls {
        out.push(if all_local {
            "  note: a password or token goes without TLS, to this machine only".to_string()
        } else if c.opts.allow_cleartext_auth {
            "  WARNING: LEASH_NATS_ALLOW_CLEARTEXT_AUTH is set: a password or token may cross the network unencrypted unless the server requires TLS".to_string()
        } else {
            "  a password or token is sent only if the server requires TLS (otherwise it is refused: use tls://, or an NKey)".to_string()
        });
    }
    out
}

/// Base64, as the server gives a stored message's data.
pub(crate) fn base64(s: &str) -> Option<Vec<u8>> {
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
        assert!(matches!(n.cfg.auth, Auth::User(..)));
        assert_eq!(n.shown, "nats://h1:4222,h2:5000");
        assert_eq!(Nats::new("tls://h").unwrap().shown, "tls://h:4222");
        assert_eq!(Nats::new("nats://[::1]").unwrap().addrs, vec!["[::1]:4222"]);
        let e = Nats::new("http://u:p@x").err().unwrap();
        assert!(!e.contains("u:p"), "{e}");
        assert_eq!(api_code("10058\u{1}in use"), 10058);
    }
}
