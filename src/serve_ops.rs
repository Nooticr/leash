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
//!   within 60 more: a caller that trickles bytes does not hold a thread. One
//!   that is turned away before it has said everything can still read why.
//! * **Request ids.** Every answer carries `x-request-id`: the caller's own,
//!   if it sent a sensible one, or one made here.
//! * **Metrics.** `GET /metrics`, in the Prometheus text format: requests by
//!   method and status and their durations, connections, runs started, by
//!   state, walking and queued, how long runs took, model turns, tokens and
//!   money, tool calls and the ones that failed.
//! * **Logs.** `--log json`: every line the server writes is one JSON object
//!   (`ts`, `level`, `msg`), and each request is logged with its id, status
//!   and duration.
//! * **Connections kept.** An HTTP/1.1 connection answers request after
//!   request (`--keep-alive`, 5 s idle by default; at most
//!   `--keep-alive-requests`, 1000), unless the caller says
//!   `Connection: close`. A feed (`/events`) or a socket keeps its
//!   connection to itself, and ends it.
//! * **Rate.** `--rate-limit 50/s`: each caller of the owner's routes (its
//!   token and role, or its address) has a bucket of that many calls a
//!   second (`--rate-burst` at once); one more is 429 with `Retry-After`.
//! * **Locks.** The server's shared tables are locked with [`lock`]: a
//!   thread that panicked while holding one does not make every later
//!   request panic too.

use crate::serve_tls::Conn;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Locks a table the server shares between its threads. A thread that
/// panicked while holding it leaves it poisoned; what it holds is a map or a
/// set changed one whole insert or remove at a time, so it is still sound,
/// and is taken as it is rather than making every later caller panic too.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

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
    /// How long a connection may wait idle for its next request. Zero: one
    /// request a connection.
    pub keep_alive: Duration,
    /// How many requests one connection answers before it is closed.
    pub keep_alive_requests: usize,
    /// Calls a second each caller of the owner's routes may make, and how
    /// many at once. None: no limit.
    pub rate: Option<Rate>,
    /// How long one write of an answer may wait for the caller to read
    /// (`WRITE_WITHIN`).
    pub write_within: Duration,
    /// `--view yes`: the page to look at runs (`page.rs`).
    pub view: bool,
    /// `--says yes`: what the runs say is written in the log too.
    pub says: bool,
}

/// A rate: `per_sec` calls a second, `burst` of them at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub per_sec: f64,
    pub burst: f64,
}

static SETTINGS: Mutex<Settings> = Mutex::new(Settings {
    max_connections: 1024,
    drain: Duration::from_secs(25),
    log_json: false,
    metrics: MetricsAccess::Token,
    keep_alive: Duration::from_secs(5),
    keep_alive_requests: 1000,
    rate: None,
    write_within: WRITE_WITHIN,
    view: false,
    says: false,
});

pub fn settings() -> Settings {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How long a write may wait for a caller that does not read: a minute,
/// shorter only where a test must see the end of it.
pub fn set_write_within(d: Duration) {
    SETTINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .write_within = d;
}

pub fn set_max_connections(n: usize) {
    SETTINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .max_connections = n.max(1);
}

pub fn set_drain(d: Duration) {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).drain = d;
}

pub fn set_metrics(m: MetricsAccess) {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).metrics = m;
}

pub fn set_view(on: bool) {
    lock(&SETTINGS).view = on;
}

pub fn set_says(on: bool) {
    lock(&SETTINGS).says = on;
}

/// A line a run said, in the log: one line of it, with the run's id. It is
/// taken as its journal has it, with what the data policy masks masked.
pub fn said(run: &str, ev: &Value) {
    if let Some(text) = ev["data"]["text"].as_str() {
        let text = text.trim_end();
        if settings().log_json {
            println!(
                "{}",
                json!({
                    "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    "level": "info", "msg": text, "run": run,
                })
            );
        } else {
            println!("leash: run {run} says: {}", text.replace('\n', "\n  "));
        }
    }
}

/// A run that failed, in the log: which, of what workflow, at which step, and
/// the kind of the failure. Its reason may hold words of the person it works
/// for: they are written where the run's own words are (`--says yes`).
pub(crate) fn fell(journal: &str, written: &str, why: &str) {
    let run = std::path::Path::new(journal)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let events: Vec<Value> = written
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let fell = |e: &&Value| matches!(e["kind"].as_str(), Some("task.failed" | "call.failed"));
    let last = events.iter().rev().find(fell).cloned().unwrap_or_default();
    let step = last["path"].as_str().unwrap_or("").to_string();
    let kind = last["data"]["kind"].as_str().unwrap_or("").to_string();
    let says = settings().says;
    if settings().log_json {
        let mut line = json!({
            "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "level": "warn", "msg": "run failed", "run": run,
        });
        for (key, value) in [("step", step), ("kind", kind)] {
            if !value.is_empty() {
                line[key] = json!(value);
            }
        }
        if says {
            line["why"] = json!(why);
        }
        eprintln!("{line}");
        return;
    }
    let at = match step.is_empty() {
        true => String::new(),
        false => format!(" at {step}"),
    };
    let of = match kind.is_empty() {
        true => String::new(),
        false => format!(" ({kind})"),
    };
    let told = match says {
        true => format!(": {}", why.replace('\n', "\n  ")),
        false => format!(". Why: leash status {journal}"),
    };
    eprintln!("leash: run {run} failed{at}{of}{told}");
}

pub fn set_keep_alive(idle: Duration) {
    lock(&SETTINGS).keep_alive = idle;
}

pub fn set_keep_alive_requests(n: usize) {
    lock(&SETTINGS).keep_alive_requests = n.max(1);
}

pub fn set_rate(rate: Option<Rate>) {
    lock(&SETTINGS).rate = rate;
    *lock(&BUCKETS) = None;
}

/// `50/s`, `600/min`, `10000/h`, or a bare number of calls a second; `off`
/// for none. The burst is what one second allows, at least 1, unless
/// `burst` says otherwise.
pub fn parse_rate(text: &str, burst: Option<&str>) -> Result<Option<Rate>, String> {
    let t = text.trim();
    if matches!(t, "off" | "no" | "0") {
        return Ok(None);
    }
    let (n, per) = t.split_once('/').unwrap_or((t, "s"));
    let secs = match per.trim() {
        "s" | "sec" | "second" => 1.0,
        "m" | "min" | "minute" => 60.0,
        "h" | "hour" => 3600.0,
        other => {
            return Err(format!(
                "--rate-limit {t}: per `s`, `min` or `h`, not `{other}`"
            ))
        }
    };
    let n: f64 = n
        .trim()
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n > 0.0)
        .ok_or_else(|| {
            format!("--rate-limit {t}: a number of calls, as `50/s` or `600/min`, or `off`")
        })?;
    let per_sec = n / secs;
    let burst = match burst {
        Some(b) => b
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|b| b.is_finite() && *b >= 1.0)
            .ok_or_else(|| format!("--rate-burst {b}: a number of calls, 1 or more"))?,
        None => per_sec.ceil().max(1.0),
    };
    Ok(Some(Rate { per_sec, burst }))
}

/// How long the head of a request may take to arrive, and then its body.
pub const HEAD_WITHIN: Duration = Duration::from_secs(10);
pub const BODY_WITHIN: Duration = Duration::from_secs(60);
/// How long one write of an answer may wait for the caller to read.
pub const WRITE_WITHIN: Duration = Duration::from_secs(60);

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

/// Ctrl-C, Ctrl-Break, and the end of the console or of the machine: Windows
/// calls this on a thread of its own.
#[cfg(windows)]
extern "system" fn on_console(what: u32) -> i32 {
    let before = STOP.fetch_add(1, Ordering::SeqCst);
    match what {
        0 | 1 if before >= 1 => std::process::exit(130),
        0 | 1 => 1,
        // The process is ended once this returns, or a few seconds later.
        _ => loop {
            std::thread::sleep(BODY_WITHIN);
        },
    }
}

/// `SIGTERM` and `SIGINT` drain the server instead of killing it, and on
/// Windows Ctrl-C and Ctrl-Break; a second one kills it. Only `leash serve`
/// asks for this: a program that serves from a thread of its own keeps its
/// own signals.
pub fn stop_on_signals() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleCtrlHandler(
                handler: Option<extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }
        // SAFETY: the handler is a function of this program, there as long as
        // the process is.
        unsafe { SetConsoleCtrlHandler(Some(on_console), 1) };
    }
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

/// When a server that stops begins no new step: the last third of the time
/// it was given is for what is under way, so that a call is not sent only to
/// be cut.
static NO_NEW_STEP: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub(crate) fn no_new_step() -> bool {
    NO_NEW_STEP.get().is_some_and(|at| Instant::now() >= *at)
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

/// The marks of the runs this process plays are kept fresh, so that a
/// replica on another machine never takes one for abandoned.
pub(crate) fn keep_marks() {
    static BEAT: std::sync::Once = std::sync::Once::new();
    BEAT.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(60));
            crate::journal::beat_marks();
        });
    });
}

/// Takes no new work, and gives what is under way until `until` to end: how
/// many runs still walk then. They are in their journals.
pub(crate) fn wind_up(until: Instant) -> i64 {
    DRAINING.store(true, Ordering::SeqCst);
    loop {
        let runs = WALKING.load(Ordering::SeqCst).max(0);
        if runs == 0 || Instant::now() >= until {
            return runs;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Takes connections until the server is told to stop, then drains: see the
/// top of this file. Each connection is served on a thread of its own.
pub(crate) fn accept(listener: TcpListener, serve: Arc<dyn Fn(Conn) + Send + Sync>) {
    keep_marks();
    let _ = listener.set_nonblocking(true);
    let mut until: Option<Instant> = None;
    let mut said_error = false;
    loop {
        if until.is_none() && STOP.load(Ordering::SeqCst) > 0 {
            DRAINING.store(true, Ordering::SeqCst);
            let drain = settings().drain;
            until = Some(Instant::now() + drain);
            let _ = NO_NEW_STEP.set(Instant::now() + drain * 2 / 3);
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
                crate::trace_out::flush();
                eprintln!("leash: stopped: what was under way has ended");
                return;
            }
            if Instant::now() >= until {
                crate::trace_out::flush();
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

fn admit(stream: TcpStream, serve: &Arc<dyn Fn(Conn) + Send + Sync>) {
    let _ = stream.set_nonblocking(false);
    let open = CONNECTIONS.fetch_add(1, Ordering::SeqCst) + 1;
    if open as usize > settings().max_connections {
        CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
        refuse_busy(stream, "connections");
        return;
    }
    // Answers go out as they are written, not held for the next one (a
    // connection kept open would otherwise wait on the peer's delayed
    // acknowledgement); a caller that stops reading what it is sent does not
    // hold its thread: a minute in which the system takes nothing more for
    // it ends the connection (it may take a little once or twice first).
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(settings().write_within));
    let conn = Connection;
    let serve = serve.clone();
    let spawned = std::thread::Builder::new().spawn(move || {
        let _conn = conn;
        // In TLS, the handshake is this thread's: a slow caller holds no
        // other one.
        if let Ok(c) = Conn::accepted(stream) {
            serve(c);
        }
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
    // A TLS caller cannot read a plain answer: it is closed.
    if crate::serve_tls::on() {
        return;
    }
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let body = json!({"error": "the server is busy: try again in a moment"}).to_string();
    let _ = write!(
        &stream,
        "HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\ncontent-length: {}\r\nretry-after: 1\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.shutdown(std::net::Shutdown::Write);
    see_out(stream);
}

/// Connections whose caller was turned away before it had said all it had to
/// say, and since when.
static LEAVING: Mutex<Vec<(TcpStream, Instant)>> = Mutex::new(Vec::new());
static SOMEONE_LEAVES: Condvar = Condvar::new();
/// How long one is waited for, and how many at once: past that the oldest is
/// closed as it stands.
const LEAVES_WITHIN: Duration = Duration::from_secs(2);
const LEAVING_AT_MOST: usize = 256;

/// Closes a connection once its caller has closed it. A socket closed on
/// words that nobody read is reset, and the reset may reach the caller before
/// the answer that says why it was turned away: what it still sends is read
/// and thrown away, for a short while. The writing half is closed already.
pub(crate) fn see_out(stream: TcpStream) {
    static DOORMAN: std::sync::Once = std::sync::Once::new();
    if stream.set_nonblocking(true).is_err() {
        return;
    }
    let mut all = lock(&LEAVING);
    if all.len() >= LEAVING_AT_MOST {
        all.remove(0);
    }
    all.push((stream, Instant::now()));
    drop(all);
    SOMEONE_LEAVES.notify_one();
    DOORMAN.call_once(|| {
        let _ = std::thread::Builder::new().spawn(see_all_out);
    });
}

fn see_all_out() {
    use std::io::Read;
    let mut unheard = vec![0u8; 64 * 1024];
    loop {
        let mut all = lock(&LEAVING);
        while all.is_empty() {
            all = SOMEONE_LEAVES.wait(all).unwrap_or_else(|e| e.into_inner());
        }
        all.retain(|(stream, since)| {
            let mut from = stream;
            // A few reads a turn: one that sends without end is not the only one.
            let still = (0..4).all(|_| match from.read(&mut unheard) {
                Ok(n) => n > 0,
                Err(e) => e.kind() == std::io::ErrorKind::WouldBlock,
            });
            still && since.elapsed() < LEAVES_WITHIN
        });
        drop(all);
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ---- connections kept open ----

thread_local! {
    /// For the connection this thread serves: whether the answer being
    /// written leaves it open, and whether an answer was written.
    static CONN: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// A request was read, the `served`th on its connection: whether its answer
/// may leave the connection open for another. Not when the caller asked for
/// it closed, not past `--keep-alive-requests`, not while the server stops,
/// and not while three quarters of `--max-connections` are taken: an idle
/// connection would hold a place a new caller needs.
pub(crate) fn may_keep(caller_keeps: bool, served: usize) -> bool {
    let s = settings();
    let crowded = (CONNECTIONS.load(Ordering::SeqCst).max(0) as usize).saturating_mul(4)
        >= s.max_connections.saturating_mul(3);
    let keep = caller_keeps
        && !s.keep_alive.is_zero()
        && served < s.keep_alive_requests
        && !draining()
        && !crowded;
    CONN.with(|c| c.set((keep, false)));
    if served > 1 {
        with(|r| r.reused += 1);
    }
    keep
}

/// The connection is closed after this answer, whatever was said before.
pub(crate) fn close_after() {
    CONN.with(|c| c.set((false, c.get().1)));
}

/// The headers that say what becomes of the connection after an answer.
pub(crate) fn connection_headers() -> String {
    if CONN.with(|c| c.get().0) {
        format!(
            "connection: keep-alive\r\nkeep-alive: timeout={}\r\n",
            settings().keep_alive.as_secs().max(1)
        )
    } else {
        "connection: close\r\n".to_string()
    }
}

/// Whether the connection goes on to its next request: an answer was
/// written, whole, and said so.
pub(crate) fn goes_on() -> bool {
    CONN.with(|c| c.get() == (true, true))
}

/// Waits, at most `--keep-alive`, for the next request on a connection kept
/// open: whether one is coming (or the caller closed it, which the read
/// then finds). A server that stops closes its idle connections at once.
pub(crate) fn next_request(conn: &Conn) -> bool {
    if conn.pending() {
        return true;
    }
    let stream = conn.tcp();
    let until = Instant::now() + settings().keep_alive;
    loop {
        if draining() {
            return false;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match waits_to_be_read(stream, left.min(Duration::from_millis(200))) {
            Some(true) => return true,
            Some(false) => {}
            None => return false,
        }
    }
}

#[cfg(unix)]
fn waits_to_be_read(stream: &TcpStream, within: Duration) -> Option<bool> {
    use std::os::fd::AsRawFd;
    let mut p = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    match unsafe { libc::poll(&mut p, 1, within.as_millis() as i32) } {
        n if n > 0 => Some(true),
        0 => Some(false),
        _ => None,
    }
}

#[cfg(not(unix))]
fn waits_to_be_read(stream: &TcpStream, within: Duration) -> Option<bool> {
    let _ = stream.set_read_timeout(Some(within));
    let mut b = [0u8; 1];
    match stream.peek(&mut b) {
        Ok(_) => Some(true),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Some(false)
        }
        Err(_) => None,
    }
}

// ---- rate ----

/// Each caller's bucket: the calls it has left, and when it was last filled.
static BUCKETS: Mutex<Option<HashMap<String, (f64, Instant)>>> = Mutex::new(None);

/// One call of a caller of the owner's routes, against `--rate-limit`.
/// Refused, it answers in how many seconds a call will be let in.
pub(crate) fn take_rate(caller: &str) -> Result<(), u64> {
    let Some(rate) = settings().rate else {
        return Ok(());
    };
    let refused = take_from(&mut lock(&BUCKETS), rate, caller, Instant::now());
    if refused.is_err() {
        record_refused("rate");
    }
    refused
}

fn take_from(
    buckets: &mut Option<HashMap<String, (f64, Instant)>>,
    rate: Rate,
    caller: &str,
    now: Instant,
) -> Result<(), u64> {
    let b = buckets.get_or_insert_with(HashMap::new);
    // A table that only grew would be a way to fill the server's memory: a
    // bucket full again is the same as none.
    if b.len() > 50_000 {
        let full_after = rate.burst / rate.per_sec;
        b.retain(|_, (_, last)| now.duration_since(*last).as_secs_f64() < full_after);
    }
    let (left, last) = b.entry(caller.to_string()).or_insert((rate.burst, now));
    *left = (*left + now.duration_since(*last).as_secs_f64() * rate.per_sec).min(rate.burst);
    *last = now;
    if *left >= 1.0 {
        *left -= 1.0;
        Ok(())
    } else {
        Err(((1.0 - *left) / rate.per_sec).ceil().max(1.0) as u64)
    }
}

// ---- one request ----

struct Ctx {
    id: String,
    method: String,
    path: String,
    began: Instant,
    status: u16,
    counted: bool,
    /// The trace the caller is in (`traceparent`).
    trace: Option<String>,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

/// The id a caller gave its request, if it is one worth echoing.
fn sensible_id(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/' | b'+' | b'=')
        })
}

fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    static SALT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let salt = *SALT.get_or_init(|| {
        let mut b = [0u8; 8];
        let _ = getrandom::fill(&mut b);
        u64::from_le_bytes(b) ^ (std::process::id() as u64).rotate_left(32)
    });
    let n = N.fetch_add(1, Ordering::SeqCst);
    let now = chrono::Utc::now().timestamp_millis() as u64;
    format!(
        "{:08x}{:08x}",
        (salt ^ now) as u32,
        (salt >> 32) as u32 ^ n as u32
    )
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
            trace: headers
                .get("traceparent")
                .filter(|v| crate::trace::parent_of(v).is_some())
                .map(|v| v.trim().to_string()),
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

/// The trace the request this thread answers is part of.
pub(crate) fn trace_parent() -> Option<String> {
    CTX.with(|c| c.borrow().as_ref().and_then(|c| c.trace.clone()))
}

/// The status this thread answered with.
pub(crate) fn answered(status: u16) {
    CONN.with(|c| c.set((c.get().0, true)));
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
    // A feed or a socket has the connection to itself, to its end.
    close_after();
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
        out.push_str(&format!(
            "{name}_bucket{{{labels}{sep}le=\"+Inf\"}} {}\n",
            self.count
        ));
        let l = if labels.is_empty() {
            String::new()
        } else {
            format!("{{{labels}}}")
        };
        out.push_str(&format!("{name}_sum{l} {}\n", self.sum));
        out.push_str(&format!("{name}_count{l} {}\n", self.count));
    }
}

const HTTP_BOUNDS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0,
];
const RUN_BOUNDS: &[f64] = &[
    1.0, 5.0, 15.0, 60.0, 300.0, 900.0, 3600.0, 14400.0, 86400.0, 604800.0,
];

/// The figures of a team that are shown.
#[derive(Clone)]
struct Figures {
    /// The member of a workspace it is, or nothing.
    member: String,
    board: std::path::PathBuf,
    /// Each, and what it is before anyone moves it.
    of: Vec<(String, Value)>,
}

#[derive(Default)]
struct Registry {
    http: BTreeMap<(String, u16), u64>,
    http_time: Option<Histogram>,
    refused: BTreeMap<&'static str, u64>,
    /// Requests answered on a connection an earlier request had opened.
    reused: u64,
    /// The runs the sweeper looks at on each tick, and its full looks.
    sweep_watched: u64,
    sweep_full: u64,
    started: u64,
    ended: BTreeMap<String, u64>,
    run_time: Option<Histogram>,
    walks: BTreeMap<String, u64>,
    turns: u64,
    tokens: BTreeMap<&'static str, u64>,
    money: BTreeMap<String, i64>,
    tools: BTreeMap<String, (u64, u64)>,
    /// The program's own counters (`leash.count`): by name, then by labels
    /// as they are written on the page.
    counters: BTreeMap<String, BTreeMap<String, u64>>,
    /// What each of them counts, where the program says it.
    counted: BTreeMap<String, String>,
    figures: Vec<Figures>,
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

/// What the sweeper of one server watches now; `full`: it has just looked
/// at every journal. Servers of several tenants or members add theirs.
pub(crate) fn swept(watched_before: usize, watched: usize, full: bool) {
    with(|r| {
        r.sweep_watched = (r.sweep_watched + watched as u64).saturating_sub(watched_before as u64);
        if full {
            r.sweep_full += 1;
        }
    });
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

/// Of these journals, those this server has neither walked nor looked at.
pub(crate) fn unknown(journals: Vec<String>) -> Vec<String> {
    let mut left = journals;
    with(|r| left.retain(|j| !r.states.contains_key(j)));
    left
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
                turns += u64::from(d["replayed"] != true);
                for k in ["input_tokens", "output_tokens", "cache_read", "cache_write"] {
                    *tokens.entry(k).or_default() += d[k].as_u64().unwrap_or(0);
                }
                if let (Some(c), Some(m)) = (
                    d["money"]["currency"].as_str(),
                    d["money"]["micros"].as_i64(),
                ) {
                    *money.entry(c.to_string()).or_default() += m;
                }
            }
            Some("tool.called") if d["again"] != true && d["replayed"] != true => {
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
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// The most counts one counter is kept in, told apart by their labels: a
/// label that is another text each time (an id) would grow for ever.
const MOST_COUNTS: usize = 1000;

/// `call count(name: "refusals", labels: Map { "reason": why })`: adds to a
/// counter of the program. What cannot be a counter's name is refused, in a
/// test too, where nothing is counted.
pub(crate) fn count(
    name: &str,
    by: i64,
    labels: &Value,
    help: Option<&str>,
    really: bool,
) -> Result<(), String> {
    let word = |t: &str| {
        t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if !word(name) || name.starts_with("leash_") {
        return Err(format!(
            "a counter's name is letters, digits and `_`, and does not begin with `leash_`, which are the engine's: not `{name}`"
        ));
    }
    let Ok(by) = u64::try_from(by) else {
        return Err(format!("a counter only goes up: `{name}` by {by}"));
    };
    let mut told = vec![];
    for (k, v) in labels.as_object().into_iter().flatten() {
        if !word(k) || k.starts_with("__") {
            return Err(format!(
                "a label's name is letters, digits and `_`: not `{k}`, of `{name}`"
            ));
        }
        let v: String = v.as_str().unwrap_or("").chars().take(200).collect();
        told.push(format!("{k}=\"{}\"", label(&v)));
    }
    if really {
        let mut told = told.join(",");
        with(|r| {
            // (Names an agent makes up are held to as many.)
            if r.counters.len() >= MOST_COUNTS && !r.counters.contains_key(name) {
                return;
            }
            if let Some(help) = help.map(str::trim).filter(|h| !h.is_empty()) {
                let help: String = help.chars().take(500).collect();
                r.counted.insert(name.to_string(), help);
            }
            let of = r.counters.entry(name.to_string()).or_default();
            if of.len() >= MOST_COUNTS && !of.contains_key(&told) {
                told = "leash_more=\"true\"".into();
            }
            *of.entry(told).or_default() += by;
        });
    }
    Ok(())
}

/// The figures of a team, read from its board whenever the page is.
pub(crate) fn show_figures(member: &str, board: std::path::PathBuf, team: &crate::ast::Team) {
    let counted = |v: &Value| v.is_i64() || v.is_u64() || v.is_boolean();
    let of: Vec<(String, Value)> = (team.metrics.iter())
        .filter(|m| counted(&m.start))
        .map(|m| (m.name.clone(), m.start.clone()))
        .collect();
    if !of.is_empty() {
        with(|r| {
            r.figures.retain(|f| f.member != member || f.board != board);
            let member = member.to_string();
            r.figures.push(Figures { member, board, of });
        });
    }
}

/// The program's own part of the page: its counters, and its team's figures
/// as they stand.
fn own_metrics(
    counters: &BTreeMap<String, BTreeMap<String, u64>>,
    counted: &BTreeMap<String, String>,
    figures: &[Figures],
) -> String {
    let mut out = String::new();
    for (name, of) in counters {
        let help = (counted.get(name)).map_or("Counted by the program.".to_string(), |h| {
            h.replace('\\', "\\\\").replace('\n', "\\n")
        });
        out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} counter\n"));
        for (told, n) in of {
            match told.as_str() {
                "" => out.push_str(&format!("{name} {n}\n")),
                _ => out.push_str(&format!("{name}{{{told}}} {n}\n")),
            }
        }
    }
    if !figures.is_empty() {
        out.push_str("# HELP leash_figure The figures of the program's team, as they stand (a Bool is 0 or 1).\n# TYPE leash_figure gauge\n");
    }
    for Figures { member, board, of } in figures {
        use crate::board::Board;
        let now = crate::board::FileBoard(board.clone())
            .read()
            .unwrap_or_default();
        for (name, start) in of {
            let v = now.get(name).unwrap_or(start);
            let n = v.as_bool().map(i64::from).or(v.as_i64()).unwrap_or(0);
            let of = match member.as_str() {
                "" => String::new(),
                m => format!(",member=\"{}\"", label(m)),
            };
            out.push_str(&format!(
                "leash_figure{{name=\"{}\"{of}}} {n}\n",
                label(name)
            ));
        }
    }
    out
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
        head(
            &mut out,
            "leash_http_requests_total",
            "counter",
            "HTTP requests answered, by method and status.",
        );
        for ((m, s), n) in &r.http {
            out.push_str(&format!(
                "leash_http_requests_total{{method=\"{m}\",code=\"{s}\"}} {n}\n"
            ));
        }
        head(
            &mut out,
            "leash_http_request_duration_seconds",
            "histogram",
            "How long requests took to answer.",
        );
        r.http_time
            .get_or_insert_with(|| Histogram::new(HTTP_BOUNDS))
            .render(&mut out, "leash_http_request_duration_seconds", "");
        head(
            &mut out,
            "leash_http_requests_in_flight",
            "gauge",
            "Requests being answered (streams not counted).",
        );
        out.push_str(&format!(
            "leash_http_requests_in_flight {}\n",
            IN_FLIGHT.load(Ordering::SeqCst).max(0)
        ));
        head(
            &mut out,
            "leash_http_connections",
            "gauge",
            "Connections open.",
        );
        out.push_str(&format!(
            "leash_http_connections {}\n",
            CONNECTIONS.load(Ordering::SeqCst).max(0)
        ));
        head(
            &mut out,
            "leash_http_connection_reuses_total",
            "counter",
            "Requests answered on a connection kept open from an earlier one.",
        );
        out.push_str(&format!(
            "leash_http_connection_reuses_total {}\n",
            r.reused
        ));
        head(&mut out, "leash_http_refused_total", "counter", "Connections or calls refused: too many connections, no thread, the server stopping, or a caller over --rate-limit.");
        for why in ["connections", "draining", "rate", "threads"] {
            out.push_str(&format!(
                "leash_http_refused_total{{reason=\"{why}\"}} {}\n",
                r.refused.get(why).copied().unwrap_or(0)
            ));
        }
        head(
            &mut out,
            "leash_draining",
            "gauge",
            "1 while the server is stopping.",
        );
        out.push_str(&format!("leash_draining {}\n", draining() as u8));
        head(
            &mut out,
            "leash_runs_started_total",
            "counter",
            "Runs begun by this process.",
        );
        out.push_str(&format!("leash_runs_started_total {}\n", r.started));
        head(
            &mut out,
            "leash_runs_ended_total",
            "counter",
            "Runs that ended in this process, by outcome.",
        );
        for o in ["done", "failed", "cancelled"] {
            out.push_str(&format!(
                "leash_runs_ended_total{{outcome=\"{o}\"}} {}\n",
                r.ended.get(o).copied().unwrap_or(0)
            ));
        }
        head(&mut out, "leash_runs", "gauge", "Runs in the runs folder by state, as last seen (every journal as the server starts and every 10 minutes; the runs not ended every 30 seconds; a run when this process walks it).");
        let mut by: BTreeMap<&str, u64> = BTreeMap::new();
        for s in r.states.values() {
            *by.entry(s.as_str()).or_default() += 1;
        }
        for s in [
            "running",
            "waiting",
            "paused",
            "held",
            "done",
            "failed",
            "cancelled",
        ] {
            by.entry(s).or_default();
        }
        for (s, n) in by {
            out.push_str(&format!("leash_runs{{state=\"{}\"}} {n}\n", label(s)));
        }
        head(
            &mut out,
            "leash_sweep_watched_runs",
            "gauge",
            "Runs the sweeper looks at every 30 seconds: those not known to have ended.",
        );
        out.push_str(&format!("leash_sweep_watched_runs {}\n", r.sweep_watched));
        head(
            &mut out,
            "leash_sweep_full_scans_total",
            "counter",
            "Looks at every journal of the folder (at the start, then every 10 minutes).",
        );
        out.push_str(&format!("leash_sweep_full_scans_total {}\n", r.sweep_full));
        head(
            &mut out,
            "leash_runs_walking",
            "gauge",
            "Runs being played right now.",
        );
        out.push_str(&format!(
            "leash_runs_walking {}\n",
            WALKING.load(Ordering::SeqCst).max(0)
        ));
        head(
            &mut out,
            "leash_runs_queued",
            "gauge",
            "Runs waiting for a place (--max-runs).",
        );
        out.push_str(&format!(
            "leash_runs_queued {}\n",
            QUEUED.load(Ordering::SeqCst).max(0)
        ));
        head(
            &mut out,
            "leash_schedule_passed_over_total",
            "counter",
            "Scheduled moments a `when` passed over: no run was made for them.",
        );
        out.push_str(&format!(
            "leash_schedule_passed_over_total {}\n",
            crate::serve::passed_over()
        ));
        head(&mut out, "leash_run_walks_total", "counter", "Walks of runs, by how they stopped (a run waiting on a person or a moment stops walking).");
        for (o, n) in &r.walks {
            out.push_str(&format!(
                "leash_run_walks_total{{outcome=\"{}\"}} {n}\n",
                label(o)
            ));
        }
        head(
            &mut out,
            "leash_run_duration_seconds",
            "histogram",
            "From a run's first line to its end, for runs that ended in this process.",
        );
        r.run_time
            .get_or_insert_with(|| Histogram::new(RUN_BOUNDS))
            .render(&mut out, "leash_run_duration_seconds", "");
        head(
            &mut out,
            "leash_model_turns_total",
            "counter",
            "Model turns taken.",
        );
        out.push_str(&format!("leash_model_turns_total {}\n", r.turns));
        head(
            &mut out,
            "leash_model_tokens_total",
            "counter",
            "Model tokens, by kind.",
        );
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
        head(
            &mut out,
            "leash_model_cost_total",
            "counter",
            "What the model turns cost, by currency, where the agent declares a price.",
        );
        for (c, m) in &r.money {
            out.push_str(&format!(
                "leash_model_cost_total{{currency=\"{}\"}} {}\n",
                label(c),
                *m as f64 / 1_000_000.0
            ));
        }
        head(
            &mut out,
            "leash_tool_calls_total",
            "counter",
            "Tool calls, by tool.",
        );
        for (t, (calls, _)) in &r.tools {
            out.push_str(&format!(
                "leash_tool_calls_total{{tool=\"{}\"}} {calls}\n",
                label(t)
            ));
        }
        head(
            &mut out,
            "leash_tool_errors_total",
            "counter",
            "Tool calls that failed, by tool.",
        );
        for (t, (_, errors)) in &r.tools {
            out.push_str(&format!(
                "leash_tool_errors_total{{tool=\"{}\"}} {errors}\n",
                label(t)
            ));
        }
    });
    // (A board is read with nobody waiting on the registry.)
    let (counters, counted, figures) =
        with(|r| (r.counters.clone(), r.counted.clone(), r.figures.clone()));
    out + &own_metrics(&counters, &counted, &figures)
}

// ---- logs ----

/// The original standard output and error, and the threads that copy to
/// them, while `--log json` is on.
static LOGS: Mutex<Vec<(i32, standard::Behind, std::sync::mpsc::Receiver<()>)>> =
    Mutex::new(Vec::new());

/// `--log json`: from now on every line written on the standard output or
/// error (the server's, the engine's, a child process's) comes out as one
/// JSON object: `{"ts", "level", "msg"}`; a line that already is a JSON
/// object is passed as it is. `info` for the output, `warn` for the error.
pub fn log_json() -> Result<(), String> {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).log_json = true;
    for (fd, level) in [(1, "info"), (2, "warn")] {
        wrap(fd, level)?;
    }
    Ok(())
}

/// The standard output (1) and error (2) of the process, put on a pipe and
/// put back.
#[cfg(unix)]
mod standard {
    use std::fs::File;
    use std::os::fd::FromRawFd;

    /// What stood there before.
    pub type Behind = i32;

    /// The end the lines are read from, where they went, and what puts it
    /// back.
    pub fn take(fd: i32) -> Option<(File, File, Behind)> {
        let mut ends = [0i32; 2];
        // SAFETY: plain calls on descriptors that this function made.
        unsafe {
            let orig = libc::dup(fd);
            if orig < 0 || libc::pipe(ends.as_mut_ptr()) != 0 {
                return None;
            }
            libc::fcntl(orig, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(ends[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::dup2(ends[1], fd);
            libc::close(ends[1]);
            let out = File::from_raw_fd(libc::dup(orig));
            Some((File::from_raw_fd(ends[0]), out, orig))
        }
    }

    pub fn put_back(fd: i32, behind: Behind) {
        // SAFETY: `behind` is the copy that `take` made.
        unsafe { libc::dup2(behind, fd) };
    }
}

#[cfg(windows)]
mod standard {
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetStdHandle(which: u32, handle: *mut c_void) -> i32;
    }

    /// `STD_OUTPUT_HANDLE` is -11, `STD_ERROR_HANDLE` -12.
    fn which(fd: i32) -> u32 {
        (-10 - fd) as u32
    }

    /// A copy of what stood there before, and the end the lines go in.
    pub type Behind = (OwnedHandle, std::io::PipeWriter);

    pub fn take(fd: i32) -> Option<(File, File, Behind)> {
        // SAFETY: the handle is the process's own and open; the one put in its
        // place is kept in what is given back.
        unsafe {
            let there = GetStdHandle(which(fd));
            if there.is_null() || there as isize == -1 {
                return None;
            }
            let there = BorrowedHandle::borrow_raw(there);
            let (out, orig) = (there.try_clone_to_owned(), there.try_clone_to_owned());
            let (read, write) = std::io::pipe().ok()?;
            SetStdHandle(which(fd), write.as_raw_handle());
            let read = File::from(OwnedHandle::from(read));
            Some((read, File::from(out.ok()?), (orig.ok()?, write)))
        }
    }

    pub fn put_back(fd: i32, (orig, write): Behind) {
        // SAFETY: an open handle, that is left open for the process's life.
        unsafe { SetStdHandle(which(fd), orig.as_raw_handle()) };
        std::mem::forget(orig);
        drop(write);
    }
}

fn wrap(fd: i32, level: &'static str) -> Result<(), String> {
    use std::io::{BufRead, Read, Write};
    let Some((read, mut out, behind)) = standard::take(fd) else {
        return Err("--log json: cannot make a pipe for the logs".into());
    };
    let (done, finished) = std::sync::mpsc::channel();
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
        .push((fd, behind, finished));
    Ok(())
}

/// Before the process exits: what is still in the pipes is written out.
pub fn finish_logs() {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let taken: Vec<_> = std::mem::take(&mut *LOGS.lock().unwrap_or_else(|e| e.into_inner()));
    for (fd, behind, finished) in taken {
        // The pipe's last writer is closed: its reader reaches the end. A
        // child process still holding it is not waited for long.
        standard::put_back(fd, behind);
        let _ = finished.recv_timeout(Duration::from_millis(500));
    }
}

/// Takes the address a server listens on, and as many open files as the
/// system lets this process have: each connection and each run at work takes
/// a few, and the number a process begins with (1024, often) is meant for
/// programs that count them on their fingers.
pub(crate) fn listen(addr: &str) -> Result<TcpListener, String> {
    #[cfg(unix)]
    unsafe {
        /// No more than this: what is begun from here has the same.
        const ENOUGH: u64 = 65_536;
        let mut now = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut now) == 0 {
            // (macOS takes no more than 10,240, whatever it says is the most.)
            for want in [ENOUGH, 10_240] {
                let want = (want as libc::rlim_t).min(now.rlim_max);
                let more = libc::rlimit {
                    rlim_cur: want,
                    ..now
                };
                if want <= now.rlim_cur || libc::setrlimit(libc::RLIMIT_NOFILE, &more) == 0 {
                    break;
                }
            }
        }
    }
    TcpListener::bind(addr).map_err(|e| format!("{addr}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_left_by_a_thread_that_panicked_is_still_read_and_written() {
        let table: Arc<Mutex<std::collections::HashSet<String>>> = Arc::default();
        lock(&table).insert("before".into());
        let t = table.clone();
        let panicked = std::thread::spawn(move || {
            let mut g = t.lock().unwrap();
            g.insert("whole".into());
            panic!("a request thread fails while it holds the table");
        })
        .join();
        assert!(panicked.is_err());
        assert!(table.is_poisoned());
        // What `.lock().unwrap()` would have made a panic of every later
        // request: the table is taken as it is, and goes on being used.
        let mut g = lock(&table);
        assert!(g.contains("before") && g.contains("whole"));
        g.insert("after".into());
        drop(g);
        for _ in 0..3 {
            assert_eq!(lock(&table).len(), 3);
        }
    }

    #[test]
    fn a_bucket_lets_a_burst_in_then_the_rate() {
        let rate = Rate {
            per_sec: 2.0,
            burst: 3.0,
        };
        let mut b = None;
        let t0 = Instant::now();
        for _ in 0..3 {
            assert_eq!(take_from(&mut b, rate, "a", t0), Ok(()));
        }
        // The fourth at once: one call comes back in half a second, said as 1.
        assert_eq!(take_from(&mut b, rate, "a", t0), Err(1));
        // Another caller has its own bucket.
        assert_eq!(take_from(&mut b, rate, "b", t0), Ok(()));
        // Half a second later, one call more, and not two.
        let t1 = t0 + Duration::from_millis(500);
        assert_eq!(take_from(&mut b, rate, "a", t1), Ok(()));
        assert!(take_from(&mut b, rate, "a", t1).is_err());
        // Long after, the bucket is full again, and no fuller.
        let t2 = t1 + Duration::from_secs(60);
        for _ in 0..3 {
            assert_eq!(take_from(&mut b, rate, "a", t2), Ok(()));
        }
        assert!(take_from(&mut b, rate, "a", t2).is_err());
        // A slow rate says how long to wait.
        let slow = Rate {
            per_sec: 1.0 / 60.0,
            burst: 1.0,
        };
        let mut b = None;
        assert_eq!(take_from(&mut b, slow, "c", t0), Ok(()));
        assert_eq!(take_from(&mut b, slow, "c", t0), Err(60));
    }

    #[test]
    fn rates_as_the_command_line_says_them() {
        let r = parse_rate("50/s", None).unwrap().unwrap();
        assert_eq!((r.per_sec, r.burst), (50.0, 50.0));
        let r = parse_rate("600/min", Some("20")).unwrap().unwrap();
        assert_eq!((r.per_sec, r.burst), (10.0, 20.0));
        let r = parse_rate("30/h", None).unwrap().unwrap();
        assert!((r.per_sec - 30.0 / 3600.0).abs() < 1e-12 && r.burst == 1.0);
        assert_eq!(parse_rate("7", None).unwrap().unwrap().per_sec, 7.0);
        assert_eq!(parse_rate("off", None).unwrap(), None);
        for bad in ["x/s", "-1/s", "5/week", "/s"] {
            assert!(parse_rate(bad, None).is_err(), "{bad}");
        }
        assert!(parse_rate("5/s", Some("0")).is_err());
    }
}
