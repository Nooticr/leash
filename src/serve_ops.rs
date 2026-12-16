//! What `leash serve` needs to run in production, beside the routes:
//!
//! * **Stopping.** `SIGTERM` or `SIGINT` drains the server: `/ready` says
//!   `draining` (503), a call that would begin or change something is
//!   refused with 503 and `Retry-After`, what is being read is still
//!   answered, and the requests and runs under way are given the drain time
//!   (`--drain-timeout`, 25 s by default) to end. Then the process exits. A
//!   run still walking at that moment is left in its journal, as a crash
//!   would leave it, and is resumed where it stands at the next start. A
//!   second signal exits at once.
//! * **Limits.** At most `--max-connections` connections are served at once
//!   (1024 by default): one more is answered 503 with `Retry-After` and
//!   closed. A request's head must arrive within 10 seconds and its body
//!   within 60 more: a caller that trickles bytes does not hold a thread.
//! * **Request ids.** Every answer carries `x-request-id`: the caller's own,
//!   if it sent a sensible one, or one made here.
//! * **Metrics.** `GET /metrics`, in the Prometheus text format: requests by
//!   method and status and their durations, connections, runs started, by
//!   state, walking and queued, how long runs took, model turns, tokens and
//!   money, tool calls and the ones that failed.
//! * **Logs.** `--log json`: every line the server writes is one JSON object
//!   (`ts`, `level`, `msg`), and each request is logged with its id, status
//!   and duration.

use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Who may read `/metrics`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetricsAccess {
    /// Whoever may call the server's own routes (the `LEASH_TOKEN`).
    Token,
    /// Anyone who can reach the server.
    Open,
    /// Not served.
    Off,
}

/// How the server is run, as the command line set it.
#[derive(Clone, Debug)]
pub struct Settings {
    pub max_connections: usize,
    pub drain: Duration,
    pub log_json: bool,
    pub metrics: MetricsAccess,
}

static SETTINGS: Mutex<Settings> = Mutex::new(Settings {
    max_connections: 1024,
    drain: Duration::from_secs(25),
    log_json: false,
    metrics: MetricsAccess::Token,
});

pub fn settings() -> Settings {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_max_connections(n: usize) {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).max_connections = n.max(1);
}

pub fn set_drain(d: Duration) {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).drain = d;
}

pub fn set_metrics(m: MetricsAccess) {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).metrics = m;
}

/// How long the head of a request may take to arrive, and then its body.
pub const HEAD_WITHIN: Duration = Duration::from_secs(10);
pub const BODY_WITHIN: Duration = Duration::from_secs(60);

// ---- stopping ----

/// How many times the process was told to stop.
static STOP: AtomicU32 = AtomicU32::new(0);
/// Set once the server stops taking new work.
static DRAINING: AtomicBool = AtomicBool::new(false);
/// Requests being answered (a stream that follows a run is not counted: it
/// has no end of its own).
static IN_FLIGHT: AtomicI64 = AtomicI64::new(0);
/// Connections open.
static CONNECTIONS: AtomicI64 = AtomicI64::new(0);
/// Runs being walked, and runs waiting for a place (`--max-runs`).
static WALKING: AtomicI64 = AtomicI64::new(0);
static QUEUED: AtomicI64 = AtomicI64::new(0);

#[cfg(unix)]
extern "C" fn on_signal(_: libc::c_int) {
    // Atomics and `_exit` only: what a signal handler may do.
    if STOP.fetch_add(1, Ordering::SeqCst) >= 1 {
        unsafe { libc::_exit(130) };
    }
}

/// `SIGTERM` and `SIGINT` drain the server instead of killing it; a second
/// one kills it. Only `leash serve` asks for this: a program that serves
/// from a thread of its own keeps its own signals.
pub fn stop_on_signals() {
    #[cfg(unix)]
    unsafe {
        let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
    }
}

/// Tells the server to stop, as a signal would.
pub fn ask_to_stop() {
    STOP.fetch_add(1, Ordering::SeqCst);
}

/// Whether the server has stopped taking new work.
pub fn draining() -> bool {
    DRAINING.load(Ordering::SeqCst)
}

/// A walk of a run, counted from the moment it has a place until it ends.
pub(crate) struct Walk;

impl Walk {
    pub(crate) fn queued() -> Queued {
        QUEUED.fetch_add(1, Ordering::SeqCst);
        Queued
    }
}

pub(crate) struct Queued;

impl Queued {
    /// The run has its place: it walks now.
    pub(crate) fn walks(self) -> Walk {
        WALKING.fetch_add(1, Ordering::SeqCst);
        Walk
    }
}

impl Drop for Queued {
    fn drop(&mut self) {
        QUEUED.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Drop for Walk {
    fn drop(&mut self) {
        WALKING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Takes connections until the server is told to stop, then drains: see the
/// top of this file. Each connection is served on a thread of its own.
pub(crate) fn accept(listener: TcpListener, serve: Arc<dyn Fn(TcpStream) + Send + Sync>) {
    // The marks of the runs this process plays are kept fresh, so that a
    // replica on another machine never takes one for abandoned.
    static BEAT: std::sync::Once = std::sync::Once::new();
    BEAT.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(60));
            crate::journal::beat_marks();
        });
    });
    let _ = listener.set_nonblocking(true);
    let mut until: Option<Instant> = None;
    let mut said_error = false;
    loop {
        if until.is_none() && STOP.load(Ordering::SeqCst) > 0 {
            DRAINING.store(true, Ordering::SeqCst);
            let drain = settings().drain;
            until = Some(Instant::now() + drain);
            eprintln!(
                "leash: stopping: no new work is taken; {} request(s) and {} run(s) under way have {}s to end",
                IN_FLIGHT.load(Ordering::SeqCst).max(0),
                WALKING.load(Ordering::SeqCst).max(0),
                drain.as_secs()
            );
        }
        if let Some(until) = until {
            let requests = IN_FLIGHT.load(Ordering::SeqCst).max(0);
            let runs = WALKING.load(Ordering::SeqCst).max(0);
            if requests + runs == 0 {
                eprintln!("leash: stopped: what was under way has ended");
                return;
            }
            if Instant::now() >= until {
                eprintln!(
                    "leash: stopped at the end of the drain time: {requests} request(s) cut; {runs} run(s) still walking are left in their journals and resumed at the next start"
                );
                return;
            }
        }
        if !readable(&listener, 200) {
            continue;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                said_error = false;
                admit(stream, &serve);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => {
                // Out of file descriptors, most often: said once, tried again.
                if !said_error {
                    eprintln!("leash: cannot take a connection: {e}");
                    said_error = true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Whether a connection waits to be taken, after at most `ms`.
#[cfg(unix)]
fn readable(listener: &TcpListener, ms: i32) -> bool {
    use std::os::fd::AsRawFd;
    let mut p = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe { libc::poll(&mut p, 1, ms) > 0 }
}

#[cfg(not(unix))]
fn readable(_: &TcpListener, ms: i32) -> bool {
    std::thread::sleep(Duration::from_millis((ms as u64).min(20)));
    true
}

struct Connection;

impl Drop for Connection {
    fn drop(&mut self) {
        CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn admit(stream: TcpStream, serve: &Arc<dyn Fn(TcpStream) + Send + Sync>) {
    let _ = stream.set_nonblocking(false);
    let open = CONNECTIONS.fetch_add(1, Ordering::SeqCst) + 1;
    if open as usize > settings().max_connections {
        CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
        refuse_busy(stream, "connections");
        return;
    }
    let conn = Connection;
    let serve = serve.clone();
    let spawned = std::thread::Builder::new().spawn(move || {
        let _conn = conn;
        serve(stream);
    });
    // No thread to be had: the connection was dropped with the closure, and
    // its count with it. Nothing else to do; the caller sees it closed.
    if spawned.is_err() {
        record_refused("threads");
    }
}

/// 503 and `Retry-After`, written from the thread that accepts: short, and
/// on a socket that takes it at once.
fn refuse_busy(stream: TcpStream, why: &'static str) {
    use std::io::Write;
    record_refused(why);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let body = json!({"error": "the server is busy: try again in a moment"}).to_string();
    let _ = write!(
        &stream,
        "HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\ncontent-length: {}\r\nretry-after: 1\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

// ---- one request ----

struct Ctx {
    id: String,
    method: String,
    path: String,
    began: Instant,
    status: u16,
    counted: bool,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

/// The id a caller gave its request, if it is one worth echoing.
fn sensible_id(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/' | b'+' | b'='))
}

fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    static SALT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let salt = *SALT.get_or_init(|| {
        let mut b = [0u8; 8];
        let _ = std::fs::File::open("/dev/urandom")
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b));
        u64::from_le_bytes(b) ^ (std::process::id() as u64).rotate_left(32)
    });
    let n = N.fetch_add(1, Ordering::SeqCst);
    let now = chrono::Utc::now().timestamp_millis() as u64;
    format!("{:08x}{:08x}", (salt ^ now) as u32, (salt >> 32) as u32 ^ n as u32)
}

/// A request being answered: counted until it is dropped, then logged and
/// measured.
pub(crate) struct Answering;

/// The request has been read: its id is taken from `x-request-id` or made.
pub(crate) fn answering(method: &str, path: &str, headers: &HashMap<String, String>) -> Answering {
    let id = headers
        .get("x-request-id")
        .map(|v| v.trim())
        .filter(|v| sensible_id(v))
        .map(String::from)
        .unwrap_or_else(new_id);
    IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
    CTX.with(|c| {
        *c.borrow_mut() = Some(Ctx {
            id,
            method: method.to_string(),
            path: path.to_string(),
            began: Instant::now(),
            status: 0,
            counted: true,
        })
    });
    Answering
}

impl Drop for Answering {
    fn drop(&mut self) {
        let Some(ctx) = CTX.with(|c| c.borrow_mut().take()) else {
            return;
        };
        if ctx.counted {
            IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        }
        let took = ctx.began.elapsed();
        if ctx.status != 0 {
            record_http(&ctx.method, ctx.status, took);
        }
        if settings().log_json {
            println!(
                "{}",
                json!({
                    "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    "level": "info", "msg": "request", "request_id": ctx.id,
                    "method": ctx.method, "path": ctx.path, "status": ctx.status,
                    "ms": took.as_millis() as u64,
                })
            );
        }
    }
}

/// The id of the request this thread answers.
pub(crate) fn request_id() -> Option<String> {
    CTX.with(|c| c.borrow().as_ref().map(|c| c.id.clone()))
}

/// The status this thread answered with.
pub(crate) fn answered(status: u16) {
    CTX.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            if c.status == 0 {
                c.status = status;
            }
        }
    });
}

/// The request became a stream (events, a socket): it no longer holds the
/// server from stopping.
pub(crate) fn streaming(status: u16) {
    answered(status);
    CTX.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            if c.counted {
                c.counted = false;
                IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
            }
        }
    });
}

/// A request that could not be read: counted, under no method.
pub(crate) fn unread(status: u16) {
    record_http("other", status, Duration::ZERO);
}

// ---- metrics ----

struct Histogram {
    bounds: &'static [f64],
    counts: Vec<u64>,
    sum: f64,
    count: u64,
}

impl Histogram {
    fn new(bounds: &'static [f64]) -> Histogram {
        Histogram {
            bounds,
            counts: vec![0; bounds.len()],
            sum: 0.0,
            count: 0,
        }
    }
    fn observe(&mut self, v: f64) {
        for (i, b) in self.bounds.iter().enumerate() {
            if v <= *b {
                self.counts[i] += 1;
            }
        }
        self.sum += v;
        self.count += 1;
    }
    fn render(&self, out: &mut String, name: &str, labels: &str) {
        let sep = if labels.is_empty() { "" } else { "," };
        for (b, c) in self.bounds.iter().zip(&self.counts) {
            out.push_str(&format!("{name}_bucket{{{labels}{sep}le=\"{b}\"}} {c}\n"));
        }
        out.push_str(&format!("{name}_bucket{{{labels}{sep}le=\"+Inf\"}} {}\n", self.count));
        let l = if labels.is_empty() { String::new() } else { format!("{{{labels}}}") };
        out.push_str(&format!("{name}_sum{l} {}\n", self.sum));
        out.push_str(&format!("{name}_count{l} {}\n", self.count));
    }
}

const HTTP_BOUNDS: &[f64] = &[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0];
const RUN_BOUNDS: &[f64] = &[1.0, 5.0, 15.0, 60.0, 300.0, 900.0, 3600.0, 14400.0, 86400.0, 604800.0];

#[derive(Default)]
struct Registry {
    http: BTreeMap<(String, u16), u64>,
    http_time: Option<Histogram>,
    refused: BTreeMap<&'static str, u64>,
    started: u64,
    ended: BTreeMap<String, u64>,
    run_time: Option<Histogram>,
    walks: BTreeMap<String, u64>,
    turns: u64,
    tokens: BTreeMap<&'static str, u64>,
    money: BTreeMap<String, i64>,
    tools: BTreeMap<String, (u64, u64)>,
    /// The state of each run the server has looked at, by journal.
    states: HashMap<String, String>,
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    let mut g = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Registry::default))
}

fn record_http(method: &str, status: u16, took: Duration) {
    let method = match method {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS" => method,
        _ => "other",
    };
    with(|r| {
        *r.http.entry((method.to_string(), status)).or_default() += 1;
        r.http_time
            .get_or_insert_with(|| Histogram::new(HTTP_BOUNDS))
            .observe(took.as_secs_f64());
    });
}

fn record_refused(why: &'static str) {
    with(|r| *r.refused.entry(why).or_default() += 1);
}

/// A call refused because the server is stopping.
pub(crate) fn refused_draining() {
    record_refused("draining");
}

/// A run was begun.
pub(crate) fn run_started() {
    with(|r| r.started += 1);
}

/// What a run is now, as the server last saw it.
pub(crate) fn run_state(journal: &str, state: &str) {
    with(|r| {
        r.states.insert(journal.to_string(), state.to_string());
    });
}

/// A walk of a run ended: how (`waiting`, `done`, `failed`, `cancelled`,
/// `error`), and the lines it wrote, read for what they cost. A run that
/// ended is measured from its first line.
pub(crate) fn walked(journal: &str, outcome: &str, written: &str, began_ms: Option<u64>) {
    let mut turns = 0u64;
    let mut tokens: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut money: BTreeMap<String, i64> = BTreeMap::new();
    let mut tools: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for line in written.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let d = &e["data"];
        match e["kind"].as_str() {
            Some("agent.turn") => {
                turns += 1;
                for k in ["input_tokens", "output_tokens", "cache_read", "cache_write"] {
                    *tokens.entry(k).or_default() += d[k].as_u64().unwrap_or(0);
                }
                if let (Some(c), Some(m)) = (d["money"]["currency"].as_str(), d["money"]["micros"].as_i64()) {
                    *money.entry(c.to_string()).or_default() += m;
                }
            }
            Some("tool.called") if d["again"] != true => {
                if let Some(t) = d["tool"].as_str() {
                    tools.entry(t.to_string()).or_default().0 += 1;
                }
            }
            Some("tool.returned") if d["ok"] == false => {
                if let Some(t) = d["tool"].as_str() {
                    tools.entry(t.to_string()).or_default().1 += 1;
                }
            }
            _ => {}
        }
    }
    let ended = matches!(outcome, "done" | "failed" | "cancelled");
    let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
    with(|r| {
        *r.walks.entry(outcome.to_string()).or_default() += 1;
        if ended {
            *r.ended.entry(outcome.to_string()).or_default() += 1;
            if let Some(b) = began_ms {
                r.run_time
                    .get_or_insert_with(|| Histogram::new(RUN_BOUNDS))
                    .observe(now.saturating_sub(b) as f64 / 1000.0);
            }
        }
        if outcome != "error" {
            r.states.insert(journal.to_string(), outcome.to_string());
        }
        r.turns += turns;
        for (k, v) in tokens {
            *r.tokens.entry(k).or_default() += v;
        }
        for (c, m) in money {
            *r.money.entry(c).or_default() += m;
        }
        for (t, (calls, errors)) in tools {
            let e = r.tools.entry(t).or_default();
            e.0 += calls;
            e.1 += errors;
        }
    });
}

fn label(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

/// Everything measured, in the Prometheus text format (version 0.0.4).
pub fn metrics_text() -> String {
    let mut out = String::new();
    let head = |out: &mut String, name: &str, kind: &str, help: &str| {
        out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} {kind}\n"));
    };
    with(|r| {
        // A journal deleted (kept long enough, a tenant removed) is no run.
        r.states.retain(|p, _| std::path::Path::new(p).exists());
        head(&mut out, "leash_http_requests_total", "counter", "HTTP requests answered, by method and status.");
        for ((m, s), n) in &r.http {
            out.push_str(&format!("leash_http_requests_total{{method=\"{m}\",code=\"{s}\"}} {n}\n"));
        }
        head(&mut out, "leash_http_request_duration_seconds", "histogram", "How long requests took to answer.");
        r.http_time
            .get_or_insert_with(|| Histogram::new(HTTP_BOUNDS))
            .render(&mut out, "leash_http_request_duration_seconds", "");
        head(&mut out, "leash_http_requests_in_flight", "gauge", "Requests being answered (streams not counted).");
        out.push_str(&format!("leash_http_requests_in_flight {}\n", IN_FLIGHT.load(Ordering::SeqCst).max(0)));
        head(&mut out, "leash_http_connections", "gauge", "Connections open.");
        out.push_str(&format!("leash_http_connections {}\n", CONNECTIONS.load(Ordering::SeqCst).max(0)));
        head(&mut out, "leash_http_refused_total", "counter", "Connections or calls refused: too many connections, no thread, or the server stopping.");
        for why in ["connections", "draining", "threads"] {
            out.push_str(&format!(
                "leash_http_refused_total{{reason=\"{why}\"}} {}\n",
                r.refused.get(why).copied().unwrap_or(0)
            ));
        }
        head(&mut out, "leash_draining", "gauge", "1 while the server is stopping.");
        out.push_str(&format!("leash_draining {}\n", draining() as u8));
        head(&mut out, "leash_runs_started_total", "counter", "Runs begun by this process.");
        out.push_str(&format!("leash_runs_started_total {}\n", r.started));
        head(&mut out, "leash_runs_ended_total", "counter", "Runs that ended in this process, by outcome.");
        for o in ["done", "failed", "cancelled"] {
            out.push_str(&format!(
                "leash_runs_ended_total{{outcome=\"{o}\"}} {}\n",
                r.ended.get(o).copied().unwrap_or(0)
            ));
        }
        head(&mut out, "leash_runs", "gauge", "Runs in the runs folder by state, as last seen (journals are looked at as the server starts and every 30 seconds).");
        let mut by: BTreeMap<&str, u64> = BTreeMap::new();
        for s in r.states.values() {
            *by.entry(s.as_str()).or_default() += 1;
        }
        for s in ["running", "waiting", "held", "done", "failed", "cancelled"] {
            by.entry(s).or_default();
        }
        for (s, n) in by {
            out.push_str(&format!("leash_runs{{state=\"{}\"}} {n}\n", label(s)));
        }
        head(&mut out, "leash_runs_walking", "gauge", "Runs being played right now.");
        out.push_str(&format!("leash_runs_walking {}\n", WALKING.load(Ordering::SeqCst).max(0)));
        head(&mut out, "leash_runs_queued", "gauge", "Runs waiting for a place (--max-runs).");
        out.push_str(&format!("leash_runs_queued {}\n", QUEUED.load(Ordering::SeqCst).max(0)));
        head(&mut out, "leash_run_walks_total", "counter", "Walks of runs, by how they stopped (a run waiting on a person or a moment stops walking).");
        for (o, n) in &r.walks {
            out.push_str(&format!("leash_run_walks_total{{outcome=\"{}\"}} {n}\n", label(o)));
        }
        head(&mut out, "leash_run_duration_seconds", "histogram", "From a run's first line to its end, for runs that ended in this process.");
        r.run_time
            .get_or_insert_with(|| Histogram::new(RUN_BOUNDS))
            .render(&mut out, "leash_run_duration_seconds", "");
        head(&mut out, "leash_model_turns_total", "counter", "Model turns taken.");
        out.push_str(&format!("leash_model_turns_total {}\n", r.turns));
        head(&mut out, "leash_model_tokens_total", "counter", "Model tokens, by kind.");
        for k in ["input_tokens", "output_tokens", "cache_read", "cache_write"] {
            let kind = match k {
                "input_tokens" => "input",
                "output_tokens" => "output",
                other => other,
            };
            out.push_str(&format!(
                "leash_model_tokens_total{{kind=\"{kind}\"}} {}\n",
                r.tokens.get(k).copied().unwrap_or(0)
            ));
        }
        head(&mut out, "leash_model_cost_total", "counter", "What the model turns cost, by currency, where the agent declares a price.");
        for (c, m) in &r.money {
            out.push_str(&format!(
                "leash_model_cost_total{{currency=\"{}\"}} {}\n",
                label(c),
                *m as f64 / 1_000_000.0
            ));
        }
        head(&mut out, "leash_tool_calls_total", "counter", "Tool calls, by tool.");
        for (t, (calls, _)) in &r.tools {
            out.push_str(&format!("leash_tool_calls_total{{tool=\"{}\"}} {calls}\n", label(t)));
        }
        head(&mut out, "leash_tool_errors_total", "counter", "Tool calls that failed, by tool.");
        for (t, (_, errors)) in &r.tools {
            out.push_str(&format!("leash_tool_errors_total{{tool=\"{}\"}} {errors}\n", label(t)));
        }
    });
    out
}

// ---- logs ----

/// The original standard output and error, and the threads that copy to
/// them, while `--log json` is on.
static LOGS: Mutex<Vec<(i32, i32, std::sync::mpsc::Receiver<()>)>> = Mutex::new(Vec::new());

/// `--log json`: from now on every line written on the standard output or
/// error (the server's, the engine's, a child process's) comes out as one
/// JSON object: `{"ts", "level", "msg"}`; a line that already is a JSON
/// object is passed as it is. `info` for the output, `warn` for the error.
pub fn log_json() -> Result<(), String> {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).log_json = true;
    #[cfg(unix)]
    {
        for (fd, level) in [(1, "info"), (2, "warn")] {
            wrap(fd, level)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn wrap(fd: i32, level: &'static str) -> Result<(), String> {
    use std::io::{BufRead, Read, Write};
    use std::os::fd::FromRawFd;
    let mut ends = [0i32; 2];
    let orig = unsafe { libc::dup(fd) };
    if orig < 0 || unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return Err("--log json: cannot make a pipe for the logs".into());
    }
    unsafe {
        libc::fcntl(orig, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(ends[0], libc::F_SETFD, libc::FD_CLOEXEC);
        libc::dup2(ends[1], fd);
        libc::close(ends[1]);
    }
    let (done, finished) = std::sync::mpsc::channel();
    let read = unsafe { std::fs::File::from_raw_fd(ends[0]) };
    let mut out = unsafe { std::fs::File::from_raw_fd(libc::dup(orig)) };
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(read);
        loop {
            let mut line = Vec::new();
            // A line of more than 64 KiB is cut in pieces, not held whole.
            match reader.by_ref().take(64 * 1024).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                continue;
            }
            let shaped = if text.starts_with('{')
                && serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object())
            {
                text.to_string()
            } else {
                json!({
                    "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    "level": level,
                    "msg": text.strip_prefix("leash: ").unwrap_or(text),
                })
                .to_string()
            };
            let _ = writeln!(out, "{shaped}");
        }
        let _ = done.send(());
    });
    LOGS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((fd, orig, finished));
    Ok(())
}

/// Before the process exits: what is still in the pipes is written out.
pub fn finish_logs() {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let taken: Vec<_> = std::mem::take(&mut *LOGS.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(unix)]
    for (fd, orig, finished) in taken {
        // The pipe's last writer is closed: its reader reaches the end. A
        // child process still holding it is not waited for long.
        unsafe { libc::dup2(orig, fd) };
        let _ = finished.recv_timeout(Duration::from_millis(500));
    }
    #[cfg(not(unix))]
    drop(taken);
}
