//! One call to a service that speaks gRPC: messages over HTTP/2.
//!
//! A call has a connection of its own, made for it and closed with it, as
//! one that is given up is then given up at the other end too. What the
//! messages are is no matter here (`proto`): this sends their bytes, reads
//! those that come, and says how the call ended.

use crate::quiet::Watch;
use bytes::{Buf, Bytes};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::{pin, Pin};
use std::task::Poll;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

/// How long a connection may take to be made, for each address of a name.
const CONNECT: Duration = Duration::from_secs(10);

/// The most a call may answer, all its messages together: what a step is
/// given of any tool.
const MOST: usize = crate::amount::STEP;

/// How long the head of an answer may be, and what comes after its end.
const MOST_HEAD: u32 = 256 * 1024;

pub(crate) struct Call<'a> {
    /// `https://host:port`, or `http://` for one that speaks without TLS.
    pub url: &'a str,
    /// `shop.v1.Orders/GetOrder`.
    pub path: &'a str,
    /// What is said beside, each under its name in small letters.
    pub said: Vec<(String, String)>,
    pub messages: Vec<Vec<u8>>,
    pub limit: Duration,
    pub watch: Option<Watch>,
    /// What it shows of itself, where the program says it of this host.
    pub certs: &'a crate::tls::Certs,
}

/// How a call ended that did not end well.
#[derive(Debug)]
pub(crate) enum Broke {
    /// The service said so.
    Said(Status),
    /// Nobody was reached: nothing was asked.
    Unreached(String),
    /// The connection was lost on the way, or no answer came in time: it may
    /// have done what it was asked.
    Lost(String),
    /// Nobody waits for it any more.
    Left(String),
    /// What came is no gRPC, or is not what the call may give.
    Odd(String),
}

/// What a service says of a call that failed.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Status {
    pub code: u32,
    pub message: String,
    /// A name for what happened (`OUT_OF_STOCK`), and what it says of the
    /// fields it was given, where it says so (`google.rpc.ErrorInfo`,
    /// `BadRequest`).
    pub reason: Option<String>,
    pub fields: Vec<(String, String)>,
    /// How long it asks to be left alone.
    pub after: Option<Duration>,
}

/// The sixteen ways a call may fail, each with the HTTP status that says the
/// same: the rest of the engine reads failures by those.
const CODES: [(&str, u16); 17] = [
    ("OK", 200),
    ("CANCELLED", 499),
    ("UNKNOWN", 500),
    ("INVALID_ARGUMENT", 400),
    ("DEADLINE_EXCEEDED", 504),
    ("NOT_FOUND", 404),
    ("ALREADY_EXISTS", 409),
    ("PERMISSION_DENIED", 403),
    ("RESOURCE_EXHAUSTED", 429),
    ("FAILED_PRECONDITION", 400),
    ("ABORTED", 409),
    ("OUT_OF_RANGE", 400),
    ("UNIMPLEMENTED", 501),
    ("INTERNAL", 500),
    ("UNAVAILABLE", 503),
    ("DATA_LOSS", 500),
    ("UNAUTHENTICATED", 401),
];

/// The status that says the same as the word a failure begins with, as a test
/// may write it: `INVALID_ARGUMENT: no such size`. (Those that are ordinary
/// words, `OK` or `UNKNOWN`, are not read so.)
pub fn named(msg: &str) -> Option<u16> {
    let word = msg.split([':', ' ']).next()?;
    let one = CODES.iter().find(|(n, _)| *n == word)?;
    (word.contains('_') || matches!(word, "UNAVAILABLE" | "UNIMPLEMENTED" | "UNAUTHENTICATED"))
        .then_some(one.1)
}

pub(crate) const NOT_FOUND: u32 = 5;
pub(crate) const EXHAUSTED: u32 = 8;
pub(crate) const UNAVAILABLE: u32 = 14;
pub(crate) const UNAUTHENTICATED: u32 = 16;

impl Status {
    fn of(code: u32, message: impl Into<String>) -> Status {
        Status {
            code,
            message: message.into(),
            ..Status::default()
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        CODES.get(self.code as usize).map_or("UNKNOWN", |c| c.0)
    }

    pub(crate) fn http(&self) -> u16 {
        CODES.get(self.code as usize).map_or(500, |c| c.1)
    }

    /// What it says, as the JSON a failure is read from: `code` is the name
    /// the service gives it, or that of its status.
    pub(crate) fn body(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "code": self.reason.as_deref().unwrap_or(self.name()),
        });
        if self.reason.is_some() {
            v["status"] = self.name().into();
        }
        if !self.message.is_empty() {
            v["message"] = self.message.as_str().into();
        }
        if !self.fields.is_empty() {
            let all = self.fields.iter();
            v["fields"] = (all.map(|(f, why)| serde_json::json!({"field": f, "description": why})))
                .collect::<Vec<_>>()
                .into();
        }
        v
    }

    /// The details a service sends beside: a `google.rpc.Status`.
    fn detailed(mut self, bytes: &[u8]) -> Status {
        for (n, one) in parts(bytes) {
            let Part::Bytes(any) = one else { continue };
            if n != 3 {
                continue;
            }
            let (mut url, mut value) = (String::new(), &[][..]);
            for (n, p) in parts(any) {
                match (n, p) {
                    (1, Part::Bytes(b)) => url = text(b),
                    (2, Part::Bytes(b)) => value = b,
                    _ => {}
                }
            }
            match url.rsplit('/').next().unwrap_or("") {
                "google.rpc.ErrorInfo" => {
                    for (n, p) in parts(value) {
                        if let (1, Part::Bytes(b)) = (n, p) {
                            self.reason = Some(text(b)).filter(|t| !t.is_empty());
                        }
                    }
                }
                "google.rpc.RetryInfo" => {
                    for (n, p) in parts(value) {
                        let (1, Part::Bytes(b)) = (n, p) else {
                            continue;
                        };
                        let secs = parts(b).into_iter().find_map(|(n, p)| match (n, p) {
                            (1, Part::Number(s)) => Some(s),
                            _ => None,
                        });
                        let more = u64::from(parts(b).iter().any(|(n, _)| *n == 2));
                        let secs = secs.unwrap_or(0).saturating_add(more);
                        self.after = Some(Duration::from_secs(secs.min(86_400 * 365)));
                    }
                }
                "google.rpc.BadRequest" => {
                    for (n, p) in parts(value) {
                        let (1, Part::Bytes(b)) = (n, p) else {
                            continue;
                        };
                        let mut one = (String::new(), String::new());
                        for (n, p) in parts(b) {
                            match (n, p) {
                                (1, Part::Bytes(b)) => one.0 = text(b),
                                (2, Part::Bytes(b)) => one.1 = text(b),
                                _ => {}
                            }
                        }
                        if self.fields.len() < 50 {
                            self.fields.push(one);
                        }
                    }
                }
                _ => {}
            }
        }
        self
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

enum Part<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// The fields of a message whose form is known without its `.proto`. What
/// cannot be read ends it.
fn parts(mut b: &[u8]) -> Vec<(u64, Part<'_>)> {
    let mut out = vec![];
    fn number(b: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for i in 0..10 {
            let (first, rest) = b.split_first()?;
            *b = rest;
            n |= u64::from(first & 0x7f).checked_shl(i * 7)?;
            if first & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }
    while !b.is_empty() && out.len() < 1000 {
        let Some(tag) = number(&mut b) else { break };
        let part = match tag & 7 {
            0 => number(&mut b).map(Part::Number),
            1 | 5 => {
                let n = if tag & 7 == 1 { 8 } else { 4 };
                b.split_at_checked(n).map(|(_, rest)| {
                    b = rest;
                    Part::Number(0)
                })
            }
            2 => number(&mut b)
                .and_then(|n| b.split_at_checked(usize::try_from(n).ok()?))
                .map(|(one, rest)| {
                    b = rest;
                    Part::Bytes(one)
                }),
            _ => None,
        };
        let Some(part) = part else { break };
        out.push((tag >> 3, part));
    }
    out
}

/// Makes the call, and gives the messages that came.
pub(crate) fn call(c: Call) -> Result<Vec<Vec<u8>>, Broke> {
    let run = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Broke::Unreached(e.to_string()))?;
    let begun = Instant::now();
    let beat = std::cell::Cell::new(Instant::now());
    // Where it was when its time was over.
    let asked = std::cell::Cell::new(false);
    let made = run.block_on(async {
        let mut work = pin!(made(&c, &beat, &asked));
        loop {
            let left = c.limit.saturating_sub(begun.elapsed());
            let look = match &c.watch {
                Some(w) => w.glance(beat.get().elapsed()).min(left),
                None => left,
            };
            if let Some(done) = first(work.as_mut(), tokio::time::sleep(look)).await {
                return done;
            }
            if let Some(why) = c.watch.as_ref().and_then(|w| w.over(beat.get().elapsed())) {
                return Err(Broke::Left(why));
            }
            if begun.elapsed() >= c.limit {
                let long = crate::runtime::spelled(c.limit.as_millis() as u64);
                return Err(match asked.get() {
                    true => Broke::Lost(format!("no answer within {long}: timed out")),
                    false => Broke::Unreached(format!("no connection within {long}: timed out")),
                });
            }
        }
    });
    // The connection goes with it, at once.
    run.shutdown_background();
    made
}

/// What `a` gives, or nothing when `b` is over before it.
async fn first<T>(mut a: Pin<&mut impl Future<Output = T>>, b: impl Future) -> Option<T> {
    let mut b = pin!(b);
    std::future::poll_fn(move |cx| {
        if let Poll::Ready(v) = a.as_mut().poll(cx) {
            return Poll::Ready(Some(v));
        }
        b.as_mut().poll(cx).map(|_| None)
    })
    .await
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

async fn made(
    c: &Call<'_>,
    beat: &std::cell::Cell<Instant>,
    asked: &std::cell::Cell<bool>,
) -> Result<Vec<Vec<u8>>, Broke> {
    let io = connected(c.url, c.certs).await?;
    beat.set(Instant::now());
    let lost = |e: h2::Error| Broke::Lost(said_of(&e));
    let (mut to, conn) = h2::client::Builder::new()
        .initial_window_size(1024 * 1024)
        .initial_connection_window_size(2 * 1024 * 1024)
        .max_header_list_size(MOST_HEAD)
        .enable_push(false)
        .handshake::<_, Bytes>(io)
        .await
        .map_err(|e| Broke::Unreached(said_of(&e)))?;
    // It speaks for as long as the call goes on, and ends with it.
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let host = c.url.split_once("://").map_or(c.url, |(_, r)| r);
    let scheme = match c.url.to_ascii_lowercase().starts_with("http://") {
        true => "http",
        false => "https",
    };
    let mut req = http::Request::builder()
        .method("POST")
        .uri(format!(
            "{scheme}://{}/{}",
            host.trim_end_matches('/'),
            c.path
        ))
        .header("te", "trailers")
        .header("content-type", "application/grpc")
        .header("grpc-accept-encoding", "gzip, identity")
        .header("user-agent", concat!("leash/", env!("CARGO_PKG_VERSION")))
        .header("grpc-timeout", timeout_of(c.limit));
    for (name, v) in &c.said {
        req = req.header(name, v);
    }
    let req = req
        .body(())
        .map_err(|e| Broke::Unreached(format!("what is said beside it cannot be sent: {e}")))?;
    std::future::poll_fn(|cx| to.poll_ready(cx))
        .await
        .map_err(|e| no_answer(e, scheme))?;
    asked.set(true);
    let (answer, mut up) = to.send_request(req, false).map_err(lost)?;
    let last = c.messages.len();
    for (i, m) in c.messages.iter().enumerate() {
        let mut framed = Vec::with_capacity(m.len() + 5);
        framed.push(0);
        framed.extend((m.len() as u32).to_be_bytes());
        framed.extend(m);
        // One that has answered already hears no more.
        if up.send_data(framed.into(), i + 1 == last).is_err() {
            break;
        }
    }
    if last == 0 {
        let _ = up.send_data(Bytes::new(), true);
    }
    let answer = answer.await.map_err(|e| no_answer(e, scheme))?;
    beat.set(Instant::now());
    let (head, mut body) = answer.into_parts();
    let kind = head.headers.get("content-type");
    let kind = kind.and_then(|k| k.to_str().ok()).unwrap_or("").to_string();
    if !kind.starts_with("application/grpc") {
        return Err(not_grpc(head.status.as_u16(), &kind));
    }
    // One with nothing to give says so at once.
    if let Some(s) = status(&head.headers) {
        return if s.code == 0 {
            Ok(vec![])
        } else {
            Err(Broke::Said(s))
        };
    }
    let packed = head
        .headers
        .get("grpc-encoding")
        .and_then(|v| v.to_str().ok());
    let packed = packed.unwrap_or("identity").to_string();
    let (mut held, mut all, mut size) = (bytes::BytesMut::new(), vec![], 0usize);
    while let Some(piece) = body.data().await {
        let piece = piece.map_err(broken)?;
        beat.set(Instant::now());
        let _ = body.flow_control().release_capacity(piece.len());
        size += piece.len();
        if size > MOST {
            return Err(Broke::Odd(too_long()));
        }
        held.extend_from_slice(&piece);
        while held.len() >= 5 {
            let n = u32::from_be_bytes([held[1], held[2], held[3], held[4]]) as usize;
            if n > MOST {
                return Err(Broke::Odd(too_long()));
            }
            if held.len() < 5 + n {
                break;
            }
            let small = held[0] & 1 == 1;
            held.advance(5);
            let one = held.split_to(n).to_vec();
            all.push(match small {
                false => one,
                true => unpacked(&one, &packed, MOST.saturating_sub(size))?,
            });
            size += if small {
                all.last().map_or(0, Vec::len)
            } else {
                0
            };
        }
    }
    let end = body.trailers().await.map_err(broken)?;
    match end.as_ref().and_then(status) {
        Some(s) if s.code == 0 && held.is_empty() => Ok(all),
        Some(s) if s.code != 0 => Err(Broke::Said(s)),
        // Half a message, or no word of how it went.
        _ => Err(Broke::Lost(
            "the answer ended before its end: what had come is not kept as one".into(),
        )),
    }
}

fn too_long() -> String {
    "the answer is more than 10 MB, the most a step is given: ask for less of it at a time".into()
}

fn unpacked(b: &[u8], how: &str, most: usize) -> Result<Vec<u8>, Broke> {
    use std::io::Read;
    if how != "gzip" {
        return Err(Broke::Odd(format!(
            "it answers packed as `{how}`, which it was not asked for"
        )));
    }
    let mut out = vec![];
    flate2::read::GzDecoder::new(b)
        .take(most as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| Broke::Odd(format!("what it answered cannot be unpacked: {e}")))?;
    match out.len() > most {
        true => Err(Broke::Odd(too_long())),
        false => Ok(out),
    }
}

/// `grpc-timeout`: a number of at most eight digits, and its unit.
fn timeout_of(d: Duration) -> String {
    let ms = d.as_millis().max(1);
    match ms < 100_000_000 {
        true => format!("{ms}m"),
        false => format!("{}S", (ms / 1000).min(99_999_999)),
    }
}

/// How a call ended, by what comes after its answer.
fn status(h: &http::HeaderMap) -> Option<Status> {
    let of = |name: &str| h.get(name).and_then(|v| v.to_str().ok());
    let code: u32 = of("grpc-status")?.trim().parse().unwrap_or(2);
    let message = unescaped(of("grpc-message").unwrap_or(""));
    let mut s = Status::of(code, message);
    let details = of("grpc-status-details-bin").and_then(|v| {
        use base64::Engine;
        let v = v.trim_end_matches('=');
        base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(v)
            .ok()
    });
    if let Some(d) = details {
        s = s.detailed(&d);
    }
    if s.after.is_none() {
        let ms = of("grpc-retry-pushback-ms").and_then(|v| v.trim().parse::<u64>().ok());
        s.after = ms.map(|ms| Duration::from_millis(ms.min(86_400_000)));
    }
    Some(s)
}

/// `caf%C3%A9` as it is meant.
fn unescaped(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An answer that is none of gRPC: a gateway's, or that of a page.
fn not_grpc(status: u16, kind: &str) -> Broke {
    let kind = match kind {
        "" => "nothing it names".to_string(),
        k => format!("`{}`", k.chars().take(80).collect::<String>()),
    };
    let code = match status {
        401 => UNAUTHENTICATED,
        403 => 7,
        429 | 502 | 503 | 504 => UNAVAILABLE,
        _ => {
            return Broke::Odd(format!(
                "it answers {kind} (HTTP status {status}), and no gRPC: is that the address of the gRPC service, with its port?"
            ))
        }
    };
    Broke::Said(Status::of(
        code,
        format!("a gateway answered {status} with {kind}"),
    ))
}

/// Nothing came back at all: what is there may be no gRPC service.
fn no_answer(e: h2::Error, scheme: &str) -> Broke {
    // (The other end's word, that is: this one ends it too, on what it
    // cannot read.)
    let whole = e.is_reset() || (e.is_go_away() && e.is_remote());
    let hint = match (whole, e.is_io(), scheme) {
        (true, ..) | (_, true, "https") => return broken(e),
        (_, true, _) => ". A service that takes TLS alone has an address of `https://`",
        _ => ". What answers there speaks no HTTP/2, as a gRPC service does: is that its address, with its port?",
    };
    Broke::Lost(format!("{}{hint}", said_of(&e)))
}

/// A stream that was reset says why.
fn broken(e: h2::Error) -> Broke {
    use h2::Reason;
    let why = said_of(&e);
    match e.reason().filter(|_| e.is_reset()) {
        // Not begun, says the other end.
        Some(Reason::REFUSED_STREAM) => Broke::Said(Status::of(UNAVAILABLE, why)),
        Some(Reason::ENHANCE_YOUR_CALM) => Broke::Said(Status::of(EXHAUSTED, why)),
        Some(Reason::INADEQUATE_SECURITY) => Broke::Said(Status::of(7, why)),
        _ => Broke::Lost(why),
    }
}

fn said_of(e: &h2::Error) -> String {
    let said = e.to_string();
    match e.is_io() {
        true => format!("the connection was lost: {said}"),
        false => said,
    }
}

/// A connection to the service: through the proxy where that is the way,
/// and with TLS unless its address is `http://`.
async fn connected(url: &str, certs: &crate::tls::Certs) -> Result<Box<dyn Io>, Broke> {
    let host = crate::net::host_of(url);
    let port = crate::egress::port_of(url);
    let plain = url.to_ascii_lowercase().starts_with("http://");
    let its = certs.config(&host, !plain).map_err(Broke::Unreached)?;
    let through = crate::net::by_proxy(url).is_some();
    let up = match through {
        true => crate::way_out::proxy_of(plain).map_err(Broke::Unreached)?,
        false => None,
    };
    let to = match up {
        Some(up) => {
            let (at, ask) = up.asks(&host, port);
            let no = |e: String| {
                Broke::Unreached(format!(
                    "this machine's proxy does not lead to `{host}`: {e}{}",
                    crate::net::way(url)
                ))
            };
            let mut to = dialled(looked_up(&at).await.map_err(no)?)
                .await
                .map_err(no)?;
            to.write_all(ask.as_bytes())
                .await
                .map_err(|e| no(e.to_string()))?;
            let mut head = vec![];
            while !head.ends_with(b"\r\n\r\n") {
                let mut one = [0u8];
                match to.read(&mut one).await {
                    Ok(1) if head.len() < 16 * 1024 => head.push(one[0]),
                    _ => return Err(no("it cut the connection".into())),
                }
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let line = head.lines().next().unwrap_or("").to_string();
            if line.split(' ').nth(1).is_none_or(|c| !c.starts_with('2')) {
                return Err(no(crate::redact::text(&line)));
            }
            to
        }
        None => {
            // The address that was looked up and checked before the call.
            let addrs = match crate::egress::pinned(url).filter(|_| !through) {
                Some(a) => a,
                None => looked_up(&format!("{}:{port}", bracketed(&host)))
                    .await
                    .map_err(Broke::Unreached)?,
            };
            dialled(addrs).await.map_err(Broke::Unreached)?
        }
    };
    let _ = to.set_nodelay(true);
    if plain {
        return Ok(Box::new(to));
    }
    let name = crate::natsauth::server_name(&host).map_err(Broke::Unreached)?;
    let tls = match its {
        None => tls().map_err(Broke::Unreached)?,
        Some(c) => {
            let mut c = (*c).clone();
            c.alpn_protocols = vec![b"h2".to_vec()];
            std::sync::Arc::new(c)
        }
    };
    let io = tokio_rustls::TlsConnector::from(tls)
        .connect(name, to)
        .await
        .map_err(|e| Broke::Unreached(format!("TLS: {e}")))?;
    if io.get_ref().1.alpn_protocol() != Some(b"h2") {
        return Err(Broke::Unreached(
            "it does not speak HTTP/2, which gRPC goes over: is that the address of the gRPC service, with its port?".into(),
        ));
    }
    Ok(Box::new(io))
}

fn bracketed(host: &str) -> String {
    match host.contains(':') && !host.starts_with('[') {
        true => format!("[{host}]"),
        false => host.to_string(),
    }
}

async fn looked_up(at: &str) -> Result<Vec<SocketAddr>, String> {
    let all: Vec<SocketAddr> = tokio::net::lookup_host(at)
        .await
        .map_err(|e| format!("lookup of the host name: {e}"))?
        .collect();
    match all.is_empty() {
        true => Err("lookup of the host name: it has no address".into()),
        false => Ok(all),
    }
}

async fn dialled(addrs: Vec<SocketAddr>) -> Result<TcpStream, String> {
    let mut last = String::from("it has no address");
    for a in addrs {
        match tokio::time::timeout(CONNECT, TcpStream::connect(a)).await {
            Ok(Ok(s)) => return Ok(s),
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = "timed out".into(),
        }
    }
    Err(last)
}

/// The TLS of a call: the certificate is held to the roots of the machine
/// (`SSL_CERT_FILE` names others), and HTTP/2 is what is spoken inside.
fn tls() -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
    static HELD: std::sync::OnceLock<Result<std::sync::Arc<rustls::ClientConfig>, String>> =
        std::sync::OnceLock::new();
    HELD.get_or_init(|| {
        let mut c = (*crate::natsauth::Options::default().tls_config()?).clone();
        c.alpn_protocols = vec![b"h2".to_vec()];
        Ok(std::sync::Arc::new(c))
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_status_says_beside_is_read() {
        // code 9, "no stock", and an ErrorInfo { reason: OUT_OF_STOCK }, a
        // RetryInfo of two seconds and a bit, a BadRequest of one field.
        fn part(n: u8, b: &[u8]) -> Vec<u8> {
            [&[n << 3 | 2, b.len() as u8], b].concat()
        }
        fn any(url: &str, v: &[u8]) -> Vec<u8> {
            part(3, &[part(1, url.as_bytes()), part(2, v)].concat())
        }
        let all = [
            vec![8, 9],
            part(2, b"no stock"),
            any(
                "type.googleapis.com/google.rpc.ErrorInfo",
                &part(1, b"OUT_OF_STOCK"),
            ),
            any(
                "type.googleapis.com/google.rpc.RetryInfo",
                &part(1, &[8, 2, 16, 5]),
            ),
            any(
                "type.googleapis.com/google.rpc.BadRequest",
                &part(1, &[part(1, b"sku"), part(2, b"unknown")].concat()),
            ),
        ]
        .concat();
        let s = Status::of(9, "no stock").detailed(&all);
        assert_eq!(s.reason.as_deref(), Some("OUT_OF_STOCK"));
        assert_eq!(s.after, Some(Duration::from_secs(3)));
        assert_eq!(s.fields, [("sku".to_string(), "unknown".to_string())]);
        assert_eq!(s.body()["code"], "OUT_OF_STOCK");
        assert_eq!(s.body()["status"], "FAILED_PRECONDITION");
        // Cut anywhere, it is read as far as it goes.
        for n in 0..all.len() {
            let _ = Status::of(9, "").detailed(&all[..n]);
        }
    }

    #[test]
    fn a_time_limit_is_said_in_eight_digits() {
        assert_eq!(timeout_of(Duration::from_secs(60)), "60000m");
        assert_eq!(timeout_of(Duration::from_secs(400_000)), "400000S");
        assert_eq!(unescaped("caf%C3%A9 100%"), "café 100%");
    }
}
