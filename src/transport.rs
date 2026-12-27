//! What carries a signal from one employee to another when they do not run in
//! the same process.
//!
//! A workspace served in one process hands a signal from member to member by
//! a call (`serve::hand_over`); nothing here is used, and nothing changes for
//! a program that does not ask for more. Run each member on a machine of its
//! own (`leash serve <member> --transport nats://host:4222`) and the signal
//! goes through a **transport**: a message log with deduplication on
//! publishing and acknowledgements on consuming (NATS JetStream; `nats.rs`).
//! The same code is tested against an in-memory log with the same semantics
//! (`MemoryTransport`).
//!
//! The rules are the ones the journal already lives by:
//!
//! * **The journal is the outbox.** An `emit` writes `signal.emitted` on the
//!   run's journal, as ever. A publisher reads the journals for such lines
//!   whose signal other members may hear, and publishes each under an id made
//!   from the member, the run and the step (`Nats-Msg-Id`), so that
//!   publishing it again, after a crash, is the same message. What has been
//!   published is written beside the journals (`transport/published.jsonl`),
//!   never in the journal, which is hashed and written by its run alone. A
//!   run played again from its journal publishes nothing: the publisher
//!   reads lines, it does not play runs.
//! * **At least once in, once in effect.** A consumer is durable, one for each
//!   signal the member hears. A delivery is acknowledged only after what it
//!   does is on record: the signal in the member's inbox (whose file, named
//!   by the message id, is the record that this id was taken), the runs it
//!   begins under ids made from that id, the runs it wakes played. A message
//!   delivered again finds all of it done and does nothing twice.
//! * **A signal that is not what it says is not taken.** The receiver holds
//!   the payload to the type its own program declares for the signal (the
//!   declaration the sender `use`s is the same one). One that is not, or
//!   cannot be read, is written to `transport/dead-letters.jsonl`, is
//!   published on `leash.<workspace>.dead.<signal>` for whoever watches, and
//!   is acknowledged so that it is not offered again.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How many times a message is offered before it is given up on and
/// dead-lettered, whatever the reason it could not be taken.
pub const MAX_ATTEMPTS: u32 = 8;

/// A message as the consumer is given it.
#[derive(Debug, Clone)]
pub struct Message {
    pub subject: String,
    /// The id the publisher gave it (`Nats-Msg-Id`).
    pub id: String,
    pub payload: Vec<u8>,
    /// How many times it has been offered, this one included.
    pub attempt: u32,
    /// What the transport needs to answer for it (an ack subject, a sequence).
    pub token: String,
}

/// A member's durable place in the log, read one message at a time.
pub trait Consumer: Send {
    /// The next message, or none after `wait`.
    fn next(&mut self, wait: Duration) -> Result<Option<Message>, String>;
    /// The effect is on record: do not offer it again.
    fn ack(&mut self, m: &Message) -> Result<(), String>;
    /// It could not be taken now: offer it again after `delay`.
    fn nak(&mut self, m: &Message, delay: Duration) -> Result<(), String>;
    /// Never offer it again.
    fn term(&mut self, m: &Message) -> Result<(), String>;
}

/// Who is up, as a member says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Presence {
    pub member: String,
    pub info: Value,
}

/// The wire between members: publishes with an id that makes a second
/// publication the same message, gives out durable consumers, and keeps who
/// is up.
pub trait Transport: Send + Sync {
    /// What it is, for a line on the console: `nats://host:4222`.
    fn describe(&self) -> String;
    /// Makes what the workspace needs exist (the stream, the presence
    /// bucket). The same call from every member, any number of times.
    fn prepare(&self, workspace: &str) -> Result<(), String>;
    /// Publishes, answered once the log has it. `id` deduplicates: the same id
    /// again, within the log's window, is not a second message.
    fn publish(&self, subject: &str, id: &str, payload: &[u8]) -> Result<(), String>;
    /// The durable consumer of this name, created with this filter or taken
    /// up as it was left.
    fn consumer(
        &self,
        workspace: &str,
        durable: &str,
        filter: &str,
    ) -> Result<Box<dyn Consumer>, String>;
    /// A member says it is up. Said again every few seconds; a member that
    /// stops saying it goes from `presence` after `PRESENCE_TTL`.
    fn beat(&self, workspace: &str, member: &str, info: &Value) -> Result<(), String>;
    /// The members of `names` that are up.
    fn presence(&self, workspace: &str, names: &[String]) -> Result<Vec<Presence>, String>;
    /// One transaction on a document every member of the workspace reads and
    /// changes (null when nobody has yet): nobody else changes it between
    /// what `f` is given and what it leaves. `f` is called again when
    /// somebody did, so it does nothing but change what it is given.
    fn change(
        &self,
        workspace: &str,
        doc: &str,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String>;
}

/// How often a member says it is up, and for how long that is believed.
pub const BEAT_EVERY: Duration = Duration::from_secs(5);
pub const PRESENCE_TTL: Duration = Duration::from_secs(20);

// ---------------------------------------------------------------------------
// Names

fn plain(t: &str) -> String {
    t.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn subject_of(workspace: &str, signal: &str) -> String {
    format!("leash.{}.signal.{}", plain(workspace), plain(signal))
}

pub fn dead_subject_of(workspace: &str, signal: &str) -> String {
    format!("leash.{}.dead.{}", plain(workspace), plain(signal))
}

/// The subject of a signal of a tenant: the signal's own for `default`, and
/// the tenant's id after it for any other, so that a consumer of one tenant
/// (an exact filter) never meets the messages of another.
pub fn subject_for(workspace: &str, tenant: &str, signal: &str) -> String {
    match tenant {
        "" | "default" => subject_of(workspace, signal),
        t => format!("{}.{}", subject_of(workspace, signal), plain(t)),
    }
}

pub fn dead_subject_for(workspace: &str, tenant: &str, signal: &str) -> String {
    match tenant {
        "" | "default" => dead_subject_of(workspace, signal),
        t => format!("{}.{}", dead_subject_of(workspace, signal), plain(t)),
    }
}

/// The durable consumer of a member for a signal of a tenant.
pub fn durable_for(member: &str, signal: &str, tenant: &str) -> String {
    match tenant {
        "" | "default" => durable_of(member, signal),
        t => format!("{}-{}", durable_of(member, signal), plain(t)),
    }
}

/// The tenant a signal's subject is for: `leash.<ws>.signal.<signal>` is
/// `default`'s, and one more word is the tenant's.
pub fn tenant_of_subject(subject: &str) -> String {
    let words: Vec<&str> = subject.split('.').collect();
    match words.get(4) {
        Some(t) => t.to_string(),
        None => "default".to_string(),
    }
}

/// The signal a subject is for.
pub fn signal_of_subject(subject: &str) -> String {
    subject.split('.').nth(3).unwrap_or("").to_string()
}

pub fn stream_of(workspace: &str) -> String {
    format!("LEASH_{}", plain(workspace))
}

pub fn bucket_of(workspace: &str) -> String {
    format!("leash_{}_presence", plain(workspace))
}

/// The bucket of the documents members change together: the locks they share.
pub fn locks_of(workspace: &str) -> String {
    format!("leash_{}_locks", plain(workspace))
}

pub fn durable_of(member: &str, signal: &str) -> String {
    format!("{}-{}", plain(member), plain(signal))
}

// ---------------------------------------------------------------------------
// The message: a signal, with where it came from

/// What is on the wire for a signal.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    /// The message id: member, run and step.
    pub id: String,
    pub signal: String,
    pub value: Value,
    /// When it happened, by the sender's clock (milliseconds since 1970).
    pub at: u64,
    pub member: String,
    /// The emitting run, and the step (its address) that said it.
    pub run: String,
    pub step: String,
    /// What the signal says beside its value.
    pub about: crate::inbox::About,
}

/// The signal's own id, of the id of its message: without the member.
pub fn own_id(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, own)| own)
}

impl Envelope {
    pub fn own_id(&self) -> &str {
        own_id(&self.id)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = json!({
            "v": 1, "id": self.id, "signal": self.signal, "value": self.value,
            "at": self.at, "member": self.member, "run": self.run, "step": self.step,
        });
        self.about.write(&mut v);
        v.to_string().into_bytes()
    }

    pub fn from_bytes(b: &[u8]) -> Result<Envelope, String> {
        let v: Value = serde_json::from_slice(b).map_err(|e| format!("not JSON: {e}"))?;
        let text = |k: &str| {
            v[k].as_str()
                .map(String::from)
                .ok_or_else(|| format!("no `{k}` in the message"))
        };
        if v["v"] != 1 {
            return Err(format!(
                "a message of version {}, which this Leash does not read",
                v["v"]
            ));
        }
        Ok(Envelope {
            id: text("id")?,
            signal: text("signal")?,
            value: v["value"].clone(),
            at: v["at"].as_u64().ok_or("no `at` in the message")?,
            member: text("member")?,
            run: text("run")?,
            step: text("step")?,
            about: crate::inbox::About::read(&v),
        })
    }
}

// ---------------------------------------------------------------------------
// The outbox: published from the journals

/// The id a signal a step emits is given: the run and the step, the same one
/// the run keeps it in its own inbox under.
pub fn signal_id(run: &str, addr: &str) -> String {
    format!("{run}-{}", plain_addr(addr))
}

fn plain_addr(a: &str) -> String {
    a.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// The id a run is known by: the one it was given when it began, or, for a run
/// from before runs had ids, the same stand-in the engine uses.
fn run_id_of(first: &Value) -> String {
    match first["data"]["id"].as_str() {
        Some(id) => id.to_string(),
        None => format!("{}-{}", first["ts"], first["plan"].as_str().unwrap_or("")),
    }
}

/// The signals a journal says, as messages to publish.
pub fn emitted(member: &str, text: &str) -> Vec<Envelope> {
    said_in(member, text, None)
}

/// The same, with what this step says even where another run had said it.
pub fn said_in(member: &str, text: &str, by: Option<&str>) -> Vec<Envelope> {
    let mut run = None;
    let mut out = vec![];
    for line in text.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            // Half a line left by a crash is what the file ends on.
            continue;
        };
        let run = run.get_or_insert_with(|| run_id_of(&e)).clone();
        // (One that another run had said already is said once.)
        let again = e["data"]["duplicate"] == true && by != e["addr"].as_str();
        if e["kind"] != "signal.emitted" || again {
            continue;
        }
        let (Some(signal), Some(addr)) = (e["data"]["signal"].as_str(), e["addr"].as_str()) else {
            continue;
        };
        let given = e["data"]["id"].as_str().map(String::from);
        let id = given.unwrap_or_else(|| signal_id(&run, addr));
        out.push(Envelope {
            id: format!("{member}:{id}"),
            signal: signal.to_string(),
            value: e["data"]["value"].clone(),
            at: e["ts"].as_u64().unwrap_or(0),
            member: member.to_string(),
            run,
            step: addr.to_string(),
            about: crate::inbox::About::read(&e["data"]),
        });
    }
    out
}

/// Where the transport keeps its own records, beside the journals.
pub fn folder(runs: &Path) -> PathBuf {
    runs.join("transport")
}

/// An append-only file of lines, each fsynced: what survives a crash.
struct Ledger {
    path: PathBuf,
    ids: Mutex<HashSet<String>>,
}

impl Ledger {
    fn open(path: PathBuf) -> Ledger {
        let ids = std::fs::read_to_string(&path)
            .map(|t| {
                t.lines()
                    .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                    .filter_map(|v| v["id"].as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        Ledger {
            path,
            ids: Mutex::new(ids),
        }
    }

    fn has(&self, id: &str) -> bool {
        self.ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    /// Writes the line and makes sure it is on the disk. `false`: the id was
    /// there already, and nothing is added.
    fn add(&self, line: Value) -> Result<bool, String> {
        let id = line["id"].as_str().unwrap_or_default().to_string();
        let mut ids = self.ids.lock().unwrap_or_else(|e| e.into_inner());
        if ids.contains(&id) {
            return Ok(false);
        }
        if let Some(dir) = self.path.parent() {
            crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        writeln!(f, "{line}").map_err(|e| format!("{}: {e}", self.path.display()))?;
        f.sync_data()
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        ids.insert(id);
        Ok(true)
    }

    fn len(&self) -> usize {
        self.ids.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// What a member has published, and what it has refused to take.
pub struct Records {
    published: Ledger,
    dead: Ledger,
    /// For each journal, its length when it was last read whole and all of
    /// what it says was published: it is not read again until it grows.
    seen: Mutex<HashMap<PathBuf, u64>>,
    /// Whose records they are.
    tenant: String,
}

impl Records {
    pub fn open(runs: &Path) -> Records {
        Records::open_for(runs, "default")
    }

    /// The records of one tenant's folder: what it publishes goes to the
    /// subjects of its tenant, and it takes nothing from another's.
    pub fn open_for(runs: &Path, tenant: &str) -> Records {
        let dir = folder(runs);
        Records {
            published: Ledger::open(dir.join("published.jsonl")),
            dead: Ledger::open(dir.join("dead-letters.jsonl")),
            seen: Mutex::new(HashMap::new()),
            tenant: tenant.to_string(),
        }
    }

    pub fn published(&self) -> usize {
        self.published.len()
    }

    pub fn dead(&self) -> usize {
        self.dead.len()
    }

    /// Reads the journals in `runs` and publishes every signal they say that
    /// `wanted` says others may hear and that has not been published yet.
    /// Stops at the first publication that fails (the rest is for the next
    /// look). Answers how many were published.
    pub fn publish_all(
        &self,
        transport: &dyn Transport,
        workspace: &str,
        member: &str,
        runs: &Path,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Result<usize, String> {
        let Ok(dir) = std::fs::read_dir(runs) else {
            return Ok(0);
        };
        let mut paths: Vec<PathBuf> = dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        paths.sort();
        let kept = crate::inbox::FileInbox(runs.join("signals"));
        let mut n = 0;
        for path in paths {
            let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if self
                .seen
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&path)
                == Some(&len)
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            // Only whole lines: what is written while this is read is for the
            // next look.
            let whole = match text.rfind('\n') {
                Some(i) => &text[..=i],
                None => "",
            };
            for env in emitted(member, whole) {
                if !wanted(&env.signal) || self.published.has(&env.id) {
                    continue;
                }
                let mut line = json!({
                    "id": env.id, "signal": env.signal, "run": env.run,
                    "step": env.step, "at": crate::inbox::now_ms(),
                });
                // Taken back while it waited (`leash signals … drop`).
                if kept.is_back(env.own_id()) {
                    line["back"] = json!(true);
                    self.published.add(line)?;
                    continue;
                }
                transport
                    .publish(
                        &subject_for(workspace, &self.tenant, &env.signal),
                        // Two tenants may make the same run id: the log's own
                        // dedup must not take one for the other.
                        &match self.tenant.as_str() {
                            "default" | "" => env.id.clone(),
                            t => format!("{t}~{}", env.id),
                        },
                        &env.to_bytes(),
                    )
                    .map_err(|m| format!("publishing `{}`: {m}", env.signal))?;
                // The mark is written after the log has the message. A crash
                // between the two publishes it again, under the same id.
                self.published.add(line)?;
                n += 1;
            }
            if whole.len() as u64 == len {
                self.seen
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(path, len);
            }
        }
        Ok(n)
    }

    /// Records a message this member refuses, once, and tells the log.
    fn bury(
        &self,
        transport: &dyn Transport,
        workspace: &str,
        member: &str,
        m: &Message,
        signal: &str,
        why: &str,
    ) -> Result<(), String> {
        let id = if m.id.is_empty() {
            m.token.clone()
        } else {
            m.id.clone()
        };
        let fresh = self.dead.add(json!({
            "id": id, "subject": m.subject, "signal": signal, "reason": why,
            "attempts": m.attempt, "at": crate::inbox::now_ms(),
            "payload": String::from_utf8_lossy(&m.payload).chars().take(4000).collect::<String>(),
        }))?;
        if fresh {
            // For whoever watches; the record above is what counts.
            let _ = transport.publish(
                &dead_subject_for(
                    workspace,
                    &self.tenant,
                    if signal.is_empty() { "unknown" } else { signal },
                ),
                &format!("dead:{member}:{id}"),
                json!({"member": member, "id": id, "reason": why,
                       "payload": String::from_utf8_lossy(&m.payload)})
                .to_string()
                .as_bytes(),
            );
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The inbox side: what a delivery does

/// Why a message was not taken.
#[derive(Debug)]
pub enum Refusal {
    /// It is not what the signal is: never offered again.
    Dead(String),
    /// It could not be done now: offered again.
    Retry(String),
}

/// What taking a message did: one entry for each run begun or woken.
pub type Taken = Result<Vec<Value>, Refusal>;

/// One look at the consumer: the next message is taken, and acknowledged
/// when what it does is on record. Answers whether there was one.
pub fn pump(
    consumer: &mut dyn Consumer,
    wait: Duration,
    transport: &dyn Transport,
    records: &Records,
    workspace: &str,
    member: &str,
    take: &dyn Fn(&Envelope) -> Taken,
) -> Result<bool, String> {
    let Some(m) = consumer.next(wait)? else {
        return Ok(false);
    };
    let env = match Envelope::from_bytes(&m.payload) {
        Ok(e) => e,
        Err(why) => {
            let signal = signal_of_subject(&m.subject);
            records.bury(
                transport,
                workspace,
                member,
                &m,
                &signal,
                &format!("unreadable: {why}"),
            )?;
            return consumer.ack(&m).map(|_| true);
        }
    };
    // A message of another tenant's subject is not this tenant's, whatever
    // the filter was: it is refused, not taken.
    if tenant_of_subject(&m.subject) != records.tenant {
        records.bury(
            transport,
            workspace,
            member,
            &m,
            &env.signal,
            &format!(
                "a message for tenant `{}`, met by tenant `{}`",
                tenant_of_subject(&m.subject),
                records.tenant
            ),
        )?;
        return consumer.ack(&m).map(|_| true);
    }
    // What this member said itself is already in its own inbox.
    if env.member == member {
        return consumer.ack(&m).map(|_| true);
    }
    let done = match take(&env) {
        Ok(_) => Ok(()),
        Err(Refusal::Dead(why)) => Err(why),
        Err(Refusal::Retry(why)) if m.attempt >= MAX_ATTEMPTS => {
            Err(format!("given up after {} attempts: {why}", m.attempt))
        }
        Err(Refusal::Retry(why)) => {
            eprintln!(
                "leash: signal `{}` from {}: {why}; offered again",
                env.signal, env.member
            );
            let delay = Duration::from_secs((1u64 << m.attempt.min(5)).min(30));
            return consumer.nak(&m, delay).map(|_| true);
        }
    };
    if let Err(why) = done {
        eprintln!(
            "leash: signal `{}` from {} dead-lettered: {why}",
            env.signal, env.member
        );
        let mut buried = m.clone();
        buried.id = env.id.clone();
        records.bury(transport, workspace, member, &buried, &env.signal, &why)?;
    }
    // Acknowledged only now: the effect, or the record of the refusal, is on
    // disk. An acknowledgement that does not arrive is a delivery again,
    // which finds it all done.
    consumer.ack(&m).map(|_| true)
}

/// What a member says of itself when it is up.
pub fn presence_info(member: &str, plan: &str, workflows: usize) -> Value {
    json!({
        "member": member, "version": VERSION, "plan": plan, "workflows": workflows,
        "pid": std::process::id(), "host": hostname(), "at": crate::inbox::now_ms(),
    })
}

fn hostname() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|h| h.trim().to_string())
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Choosing the transport

/// What `--transport` says, opened. `nats://` is JetStream; `memory://name`
/// is the in-memory log, shared by every member of this process that names it
/// (for tests and for trying a workspace in one process with the same code
/// path as several).
pub fn open(spec: &str) -> Result<Arc<dyn Transport>, String> {
    if let Some(name) = spec.strip_prefix("memory://") {
        return Ok(MemoryTransport::named(name));
    }
    if spec.starts_with("nats://") || spec.starts_with("tls://") {
        return Ok(Arc::new(crate::nats::Nats::new(spec)?));
    }
    Err(format!(
        "--transport takes `nats://host:4222` (or `memory://name`), not `{spec}`"
    ))
}

// ---------------------------------------------------------------------------
// An in-memory log with the semantics of JetStream

/// What can go wrong on purpose, for a test.
#[derive(Default)]
struct Faults {
    /// Publications stored whose answer is then lost (the connection went).
    lose_publish_answers: u32,
    /// Acknowledgements that never arrive.
    lose_acks: u32,
    /// Nothing is answered to a change of a document.
    cut: bool,
}

struct Stored {
    subject: String,
    id: String,
    payload: Vec<u8>,
}

struct Pending {
    due: Instant,
    attempts: u32,
}

struct Cursor {
    filter: String,
    /// The index of the next message never offered.
    next: usize,
    pending: std::collections::BTreeMap<usize, Pending>,
}

#[derive(Default)]
struct Log {
    messages: Vec<Stored>,
    dedup: HashMap<String, (usize, Instant)>,
    cursors: HashMap<String, Cursor>,
    beats: HashMap<String, (Value, Instant)>,
    docs: HashMap<String, Value>,
    faults: Faults,
    deduplicated: u64,
}

/// A message log in memory: publishing with an id deduplicated within a
/// window, durable consumers that keep their place when the one using them
/// goes away, a message not acknowledged offered again after `ack_wait`.
/// Subjects match as in NATS (`*` one word, `>` the rest).
pub struct MemoryTransport(Arc<Inner>);

struct Inner {
    log: Mutex<Log>,
    wake: Condvar,
    window: Mutex<Duration>,
    ack_wait: Mutex<Duration>,
    name: String,
}

static NAMED: Mutex<Vec<(String, Arc<MemoryTransport>)>> = Mutex::new(Vec::new());

impl MemoryTransport {
    fn make(name: &str) -> Arc<MemoryTransport> {
        Arc::new(MemoryTransport(Arc::new(Inner {
            log: Mutex::new(Log::default()),
            wake: Condvar::new(),
            window: Mutex::new(Duration::from_secs(120)),
            ack_wait: Mutex::new(Duration::from_secs(30)),
            name: name.to_string(),
        })))
    }

    pub fn new() -> Arc<MemoryTransport> {
        Self::make("")
    }

    /// The log of this name in this process: every call with it is the same.
    pub fn named(name: &str) -> Arc<MemoryTransport> {
        let mut all = NAMED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, t)) = all.iter().find(|(n, _)| n == name) {
            return t.clone();
        }
        let t = Self::make(name);
        all.push((name.to_string(), t.clone()));
        t
    }

    pub fn set_dedup_window(&self, d: Duration) {
        *self.0.window.lock().unwrap() = d;
    }

    pub fn set_ack_wait(&self, d: Duration) {
        *self.0.ack_wait.lock().unwrap() = d;
    }

    /// The next `n` publications are stored, and then fail as if the
    /// connection had gone before the answer came.
    pub fn lose_publish_answers(&self, n: u32) {
        self.0.log.lock().unwrap().faults.lose_publish_answers = n;
    }

    /// The next `n` acknowledgements never reach the log.
    pub fn lose_acks(&self, n: u32) {
        self.0.log.lock().unwrap().faults.lose_acks = n;
    }

    /// While `true`, no change to a document is answered: the wire is cut.
    pub fn cut(&self, cut: bool) {
        self.0.log.lock().unwrap().faults.cut = cut;
    }

    /// The messages held under a subject filter, as (subject, id, payload).
    pub fn messages(&self, filter: &str) -> Vec<(String, String, Vec<u8>)> {
        self.0
            .log
            .lock()
            .unwrap()
            .messages
            .iter()
            .filter(|m| subject_matches(filter, &m.subject))
            .map(|m| (m.subject.clone(), m.id.clone(), m.payload.clone()))
            .collect()
    }

    /// How many publications were taken for ones already there.
    pub fn deduplicated(&self) -> u64 {
        self.0.log.lock().unwrap().deduplicated
    }

    /// How many messages the durable consumer has been offered and has not
    /// acknowledged, or has not been offered at all yet.
    pub fn unfinished(&self, durable: &str) -> usize {
        let log = self.0.log.lock().unwrap();
        match log.cursors.get(durable) {
            Some(c) => {
                c.pending.len()
                    + log.messages[c.next..]
                        .iter()
                        .filter(|m| subject_matches(&c.filter, &m.subject))
                        .count()
            }
            None => 0,
        }
    }
}

/// NATS subject matching: tokens by dots, `*` one token, `>` the rest.
pub fn subject_matches(filter: &str, subject: &str) -> bool {
    let mut f = filter.split('.');
    let mut s = subject.split('.');
    loop {
        match (f.next(), s.next()) {
            (Some(">"), Some(_)) => return true,
            (Some("*"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

impl Transport for MemoryTransport {
    fn describe(&self) -> String {
        format!("memory://{}", self.0.name)
    }

    fn prepare(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn publish(&self, subject: &str, id: &str, payload: &[u8]) -> Result<(), String> {
        let window = *self.0.window.lock().unwrap();
        let mut log = self.0.log.lock().unwrap();
        let now = Instant::now();
        log.dedup
            .retain(|_, (_, at)| now.duration_since(*at) < window);
        if !id.is_empty() && log.dedup.contains_key(id) {
            log.deduplicated += 1;
        } else {
            let at = log.messages.len();
            log.messages.push(Stored {
                subject: subject.to_string(),
                id: id.to_string(),
                payload: payload.to_vec(),
            });
            if !id.is_empty() {
                log.dedup.insert(id.to_string(), (at, now));
            }
            self.0.wake.notify_all();
        }
        if log.faults.lose_publish_answers > 0 {
            log.faults.lose_publish_answers -= 1;
            return Err("connection lost before the answer".into());
        }
        Ok(())
    }

    fn consumer(
        &self,
        _workspace: &str,
        durable: &str,
        filter: &str,
    ) -> Result<Box<dyn Consumer>, String> {
        self.0
            .log
            .lock()
            .unwrap()
            .cursors
            .entry(durable.to_string())
            .or_insert_with(|| Cursor {
                filter: filter.to_string(),
                next: 0,
                pending: Default::default(),
            });
        Ok(Box::new(MemoryConsumer {
            durable: durable.to_string(),
            t: self.0.clone(),
        }))
    }

    fn beat(&self, _: &str, member: &str, info: &Value) -> Result<(), String> {
        self.0
            .log
            .lock()
            .unwrap()
            .beats
            .insert(member.to_string(), (info.clone(), Instant::now()));
        Ok(())
    }

    fn change(
        &self,
        workspace: &str,
        doc: &str,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let mut log = self.0.log.lock().unwrap();
        if log.faults.cut {
            return Err("the wire is cut".into());
        }
        let held = log.docs.entry(format!("{workspace}/{doc}")).or_default();
        let mut now = held.clone();
        let out = f(&mut now)?;
        *held = now;
        Ok(out)
    }

    fn presence(&self, _: &str, names: &[String]) -> Result<Vec<Presence>, String> {
        let log = self.0.log.lock().unwrap();
        Ok(names
            .iter()
            .filter_map(|n| {
                let (info, at) = log.beats.get(n)?;
                (at.elapsed() < PRESENCE_TTL).then(|| Presence {
                    member: n.clone(),
                    info: info.clone(),
                })
            })
            .collect())
    }
}

/// The consumer of a `MemoryTransport`.
pub struct MemoryConsumer {
    durable: String,
    t: Arc<Inner>,
}

impl Consumer for MemoryConsumer {
    fn next(&mut self, wait: Duration) -> Result<Option<Message>, String> {
        let t = self.t.clone();
        let ack_wait = *t.ack_wait.lock().unwrap();
        let until = Instant::now() + wait;
        let mut log = t.log.lock().unwrap();
        loop {
            let now = Instant::now();
            let log_ref = &mut *log;
            let c = log_ref
                .cursors
                .get_mut(&self.durable)
                .ok_or("no such consumer")?;
            // Something offered and not acknowledged in time is offered again.
            let due = c
                .pending
                .iter()
                .find(|(_, p)| p.due <= now)
                .map(|(i, _)| *i);
            let pick = if let Some(i) = due {
                let p = c.pending.get_mut(&i).unwrap();
                p.attempts += 1;
                p.due = now + ack_wait;
                Some((i, p.attempts))
            } else {
                let mut found = None;
                while c.next < log_ref.messages.len() {
                    let i = c.next;
                    c.next += 1;
                    if subject_matches(&c.filter, &log_ref.messages[i].subject) {
                        c.pending.insert(
                            i,
                            Pending {
                                due: now + ack_wait,
                                attempts: 1,
                            },
                        );
                        found = Some((i, 1));
                        break;
                    }
                }
                found
            };
            if let Some((i, attempt)) = pick {
                let m = &log.messages[i];
                return Ok(Some(Message {
                    subject: m.subject.clone(),
                    id: m.id.clone(),
                    payload: m.payload.clone(),
                    attempt,
                    token: i.to_string(),
                }));
            }
            if now >= until {
                return Ok(None);
            }
            let soonest = log
                .cursors
                .get(&self.durable)
                .and_then(|c| c.pending.values().map(|p| p.due).min())
                .map(|d| d.min(until))
                .unwrap_or(until);
            let sleep = soonest
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            log = t.wake.wait_timeout(log, sleep).unwrap().0;
        }
    }

    fn ack(&mut self, m: &Message) -> Result<(), String> {
        let mut log = self.t.log.lock().unwrap();
        if log.faults.lose_acks > 0 {
            log.faults.lose_acks -= 1;
            return Err("connection lost before the acknowledgement".into());
        }
        let i: usize = m.token.parse().map_err(|_| "bad token")?;
        if let Some(c) = log.cursors.get_mut(&self.durable) {
            c.pending.remove(&i);
        }
        Ok(())
    }

    fn nak(&mut self, m: &Message, delay: Duration) -> Result<(), String> {
        let mut log = self.t.log.lock().unwrap();
        let i: usize = m.token.parse().map_err(|_| "bad token")?;
        if let Some(p) = log
            .cursors
            .get_mut(&self.durable)
            .and_then(|c| c.pending.get_mut(&i))
        {
            p.due = Instant::now() + delay;
        }
        self.t.wake.notify_all();
        Ok(())
    }

    fn term(&mut self, m: &Message) -> Result<(), String> {
        let i: usize = m.token.parse().map_err(|_| "bad token")?;
        if let Some(c) = self.t.log.lock().unwrap().cursors.get_mut(&self.durable) {
            c.pending.remove(&i);
        }
        Ok(())
    }
}
