//! Signals for runs that are already going.
//!
//! A signal says that something happened. It begins a run of each workflow
//! that listens (`on signal`), and it can wake a run that waits for it (`wait
//! for signal`, `follow ... wake on`). The two do not depend on each other.
//!
//! The inbox is where signals are kept until the runs they are for take them.
//! It is a record of what arrived, not a queue that is emptied: a run takes a
//! signal by writing `signal.received` on its own journal, and the signal's id
//! is then taken for that run (the same signal can still be taken by another
//! run that waits for it). The journal line is the commit: a run that dies
//! before it takes the signal when it is played again, and a run that dies
//! after it reads the signal back from its journal and never asks the inbox
//! again. So a signal reaches a run once, whenever it was played.
//!
//! Which signal is a run's own is the run's `where`: read by the run, with its
//! own values, when it is played. What the engine knows without playing the
//! run is a hint written on the journal when the wait begins (`signal.waiting`,
//! `match`): the fields the `where` says are equal to a value the run already
//! has (`reply.thread == tid`). A run is played for a signal only when the
//! signal fits the hint; whether it is the run's own is then settled by the
//! `where` itself.
//!
//! The engine does not choose where the inbox lives. The command line and
//! the server keep it in a folder beside the journals (`signals/`); a test
//! and an embedding application keep it in memory or give their own.

pub use crate::attributes::About;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// How long a signal is kept for runs that have not taken it yet: seven days.
pub const KEPT_MS: u64 = 7 * 86_400_000;
/// How long one is known by its id at least, though it is for nobody any
/// more: its sender may send it again.
const KNOWN_MS: u64 = 3_600_000;
/// How often those kept longer are looked for.
const TIDY_MS: u64 = 600_000;

/// A signal that arrived.
#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    /// What says that two deliveries are one: given by the sender (a webhook's
    /// own event id), or made when it arrived. The same id is kept once.
    pub id: String,
    pub name: String,
    pub value: Value,
    /// Milliseconds since 1970, when it arrived.
    pub at: u64,
    /// Which it was of those this process took in: two of the same
    /// millisecond are heard in the order they came.
    pub nth: u64,
    /// Who said it: a role, or the run that emitted it.
    pub by: String,
    /// How long it is kept for a run that has not taken it, in ms, where its
    /// declaration says (`kept 30d`); else `KEPT_MS`.
    pub kept: Option<u64>,
    /// What it says of itself, beside its value.
    pub about: About,
}

/// Whether a signal may have this id.
pub fn id_ok(id: &str) -> Result<(), String> {
    match id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
        true => Err("the id of a signal is 1 to 200 characters, none of them a control".into()),
        false => Ok(()),
    }
}

/// When a signal came, as signals are put in order.
pub type Moment = (u64, u64, String);

/// The moment it is, as `from now` writes it: what came before is known by
/// its time and, within one millisecond of this process, by its number.
pub fn moment_now(at: u64) -> (u64, u64) {
    (at, next())
}

/// The number of the next signal to come.
fn next() -> u64 {
    static NTH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NTH.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

impl Signal {
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "id": self.id, "signal": self.name,
            "value": self.value, "at": self.at, "n": self.nth, "by": self.by,
        });
        if let Some(ms) = self.kept {
            v["kept"] = json!(ms);
        }
        self.about.write(&mut v);
        v
    }

    /// One that somebody else has said, as it came here.
    pub fn told(name: &str, value: &Value, id: &str, at: u64, about: &About) -> Signal {
        Signal {
            id: id.to_string(),
            name: name.to_string(),
            value: value.clone(),
            at,
            nth: 0,
            by: String::new(),
            kept: None,
            about: about.clone(),
        }
    }

    /// All that is known of it but its name and its value: what a run that it
    /// begins keeps on its first line.
    pub fn brief(&self) -> Value {
        let mut v = json!({"id": self.id, "at": self.at, "by": self.by});
        self.about.write(&mut v);
        v
    }

    /// Whether it is for nobody any more at this moment: it has been kept as
    /// long as it is to be, or says itself that it ends.
    pub fn gone(&self, now: u64) -> bool {
        self.at.saturating_add(self.kept.unwrap_or(KEPT_MS)) < now
            || self.about.until.is_some_and(|t| t <= now)
    }

    /// Whether it came after this moment (`moment_now`), if there is one.
    pub fn since(&self, from: &Value) -> bool {
        let Some(at) = from[0].as_u64() else {
            return true;
        };
        self.at > at || self.at == at && self.nth >= from[1].as_u64().unwrap_or(0)
    }

    pub fn moment(&self) -> Moment {
        (self.at, self.nth, self.id.clone())
    }

    pub fn from_json(v: &Value) -> Option<Signal> {
        Some(Signal {
            id: v["id"].as_str()?.to_string(),
            name: v["signal"].as_str()?.to_string(),
            value: v["value"].clone(),
            at: v["at"].as_u64()?,
            nth: v["n"].as_u64().unwrap_or(0),
            by: v["by"].as_str().unwrap_or("").to_string(),
            kept: v["kept"].as_u64(),
            about: About::read(v),
        })
    }

    /// Whether the signal fits what a wait wrote as its hint: each field it
    /// names equals the text given.
    pub fn fits(&self, hint: &Value) -> bool {
        match hint.as_object() {
            Some(m) => m.iter().all(|(field, want)| {
                key_text(&self.value[field.as_str()]) == want.as_str().map(String::from)
            }),
            None => true,
        }
    }
}

/// A value as the text it is compared in: a text is itself, a number its
/// digits, a flag its word.
pub fn key_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A signal as it arrives: held to its declared type.
pub fn signal_for(
    file: &crate::ast::File,
    name: &str,
    value: &Value,
    id: &str,
    by: &str,
    at: u64,
) -> Result<Signal, String> {
    let decl = file.signal(name).ok_or_else(|| {
        let known: Vec<&str> = file.signals.iter().map(|s| s.name.as_str()).collect();
        format!(
            "no signal `{name}` (this program has: {})",
            known.join(", ")
        )
    })?;
    crate::expr::conform(value, &decl.ty, file).map_err(|m| format!("signal `{name}`: {m}"))?;
    Ok(Signal {
        id: id.to_string(),
        name: name.to_string(),
        value: value.clone(),
        at,
        nth: next(),
        by: by.to_string(),
        kept: decl.kept.as_ref().map(|_| decl.kept_ms()),
        about: About::default(),
    })
}

pub trait Inbox: Send + Sync {
    /// Keeps a signal. `false`: one with this id was kept already, and this
    /// one is the same delivery again (a webhook that retried).
    fn put(&self, s: &Signal) -> Result<bool, String>;

    /// The signal kept under this id, if one is.
    fn kept(&self, id: &str) -> Option<Signal>;

    /// The signals of this name that arrived from `since` to `until`
    /// (milliseconds) and whose id is not in `taken`, the earliest first.
    fn list(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
    ) -> Result<Vec<Signal>, String>;
}

impl<T: Inbox + ?Sized> Inbox for std::sync::Arc<T> {
    fn put(&self, s: &Signal) -> Result<bool, String> {
        (**self).put(s)
    }
    fn kept(&self, id: &str) -> Option<Signal> {
        (**self).kept(id)
    }
    fn list(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
    ) -> Result<Vec<Signal>, String> {
        (**self).list(name, since, until, taken)
    }
}

fn earliest(
    all: impl Iterator<Item = Signal>,
    name: &str,
    since: u64,
    until: u64,
    taken: &HashSet<String>,
) -> Vec<Signal> {
    let mut v: Vec<Signal> = all
        .filter(|s| s.name == name && s.at >= since && s.at <= until && !taken.contains(&s.id))
        .collect();
    v.sort_by_cached_key(Signal::moment);
    v
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// How often this process has kept a signal or an answer: a run at work in it
/// that waits for one beside looks as soon as there is one, and need not read
/// its files again and again.
static RANG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn ring() {
    RANG.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

pub(crate) fn rang() -> u64 {
    RANG.load(std::sync::atomic::Ordering::SeqCst)
}

/// How long a run that waits beside its work rests between two looks at that.
pub(crate) const RINGS: std::time::Duration = std::time::Duration::from_millis(40);

/// An inbox that lives as long as the engine that holds it.
#[derive(Default)]
pub struct MemoryInbox(Mutex<Vec<Signal>>);

impl MemoryInbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets go, at the moment `now`, of what has been kept as long as it is
    /// to be, and says their names, each with whether it had said itself how
    /// long it is for anybody.
    pub fn let_go(&self, now: u64) -> Vec<(String, bool)> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut gone = vec![];
        all.retain(|s| {
            let old = s.gone(now);
            if old {
                let own = s.about.until.is_some_and(|t| t <= now);
                gone.push((s.name.clone(), own));
            }
            !old
        });
        gone
    }
}

impl Inbox for MemoryInbox {
    fn put(&self, s: &Signal) -> Result<bool, String> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|x| x.id == s.id) {
            return Ok(false);
        }
        all.push(s.clone());
        Ok(true)
    }

    fn kept(&self, id: &str) -> Option<Signal> {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().find(|s| s.id == id).cloned()
    }

    fn list(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
    ) -> Result<Vec<Signal>, String> {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        Ok(earliest(all.iter().cloned(), name, since, until, taken))
    }
}

/// An inbox in a folder, shared by every process that is given its path: one
/// small file for each signal, named by its id's hash, so that the same id
/// twice is the same file.
pub struct FileInbox(pub PathBuf);

impl FileInbox {
    /// The inbox beside a run's journal: the folder `signals`, next to it.
    pub fn beside(journal: &str) -> FileInbox {
        let dir = std::path::Path::new(journal)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        FileInbox(dir.join("signals"))
    }

    fn file_of(&self, id: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let hash: String = Sha256::digest(id.as_bytes())
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect();
        self.0.join(format!("{hash}.json"))
    }

    /// The signals kept, each by its file. One is written whole and once,
    /// so what a file says is read the first time it is met and remembered:
    /// a week of signals is not read again for each that comes.
    fn all(&self) -> Vec<(PathBuf, Arc<Head>)> {
        type Heads = HashMap<OsString, Arc<Head>>;
        static KNOWN: Mutex<Option<HashMap<PathBuf, Heads>>> = Mutex::new(None);
        let Ok(dir) = std::fs::read_dir(&self.0) else {
            return vec![];
        };
        let names: Vec<OsString> = dir
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| std::path::Path::new(n).extension() == Some("json".as_ref()))
            .collect();
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let here = known
            .get_or_insert_with(HashMap::new)
            .entry(self.0.clone())
            .or_default();
        if here.len() > names.len() {
            let there: HashSet<&OsString> = names.iter().collect();
            here.retain(|n, _| there.contains(n));
        }
        let mut out = Vec::with_capacity(names.len());
        for n in names {
            let path = self.0.join(&n);
            let head = match here.get(&n) {
                Some(h) => h.clone(),
                None => {
                    let Some(s) = read(&path) else { continue };
                    let h = Arc::new(Head {
                        name: s.name,
                        id: s.id,
                        at: s.at,
                        until: s.at + s.kept.unwrap_or(KEPT_MS).max(KNOWN_MS),
                    });
                    here.insert(n, h.clone());
                    h
                }
            };
            out.push((path, head));
        }
        out
    }

    /// Every signal that is kept, in no order.
    pub fn every(&self) -> Vec<Signal> {
        let all = self.all().into_iter();
        all.filter_map(|(path, _)| read(&path)).collect()
    }

    /// Takes one back: from now on it is for nobody. Its id is known still,
    /// so that the same delivery again is the same event.
    pub fn take_back(&self, s: &Signal) -> Result<(), String> {
        let mut gone = s.clone();
        gone.value = Value::Null;
        gone.about.until = Some(now_ms());
        let target = self.file_of(&s.id);
        let tmp = target.with_extension(format!("{}.tmp", std::process::id()));
        crate::private::write(&tmp, gone.to_json().to_string())
            .and_then(|()| std::fs::rename(&tmp, &target))
            .map_err(|e| format!("{}: {e}", target.display()))
    }

    /// What has been kept as long as it is to be is let go of.
    pub fn forget_old(&self) {
        let now = now_ms();
        for (path, s) in self.all() {
            if s.until < now {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// The same, now and then: not for each of a thousand signals.
    fn tidy(&self) {
        static LAST: Mutex<Option<HashMap<PathBuf, u64>>> = Mutex::new(None);
        let now = now_ms();
        {
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            let at = last
                .get_or_insert_with(HashMap::new)
                .entry(self.0.clone())
                .or_insert(0);
            if now.saturating_sub(*at) < TIDY_MS {
                return;
            }
            *at = now;
        }
        self.forget_old();
    }
}

/// What is remembered of a signal: enough to know whether it is asked for.
struct Head {
    name: String,
    id: String,
    at: u64,
    /// The moment it is let go of.
    until: u64,
}

fn read(path: &std::path::Path) -> Option<Signal> {
    let text = std::fs::read_to_string(path).ok()?;
    Signal::from_json(&serde_json::from_str(&text).ok()?)
}

impl Inbox for FileInbox {
    fn kept(&self, id: &str) -> Option<Signal> {
        read(&self.file_of(id))
    }

    fn put(&self, s: &Signal) -> Result<bool, String> {
        crate::private::create_dir_all(&self.0)
            .map_err(|e| format!("{}: {e}", self.0.display()))?;
        let target = self.file_of(&s.id);
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = self.0.join(format!(
            ".{}.{}.{}.tmp",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
            s.at
        ));
        crate::private::write(&tmp, s.to_json().to_string())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        // Whole or not there at all, and only the first of two with the same
        // id: a link cannot replace what exists.
        let linked = std::fs::hard_link(&tmp, &target);
        let _ = std::fs::remove_file(&tmp);
        match linked {
            Ok(()) => {
                ring();
                self.tidy();
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(format!("{}: {e}", target.display())),
        }
    }

    fn list(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
    ) -> Result<Vec<Signal>, String> {
        self.tidy();
        // Only those asked for are read.
        let asked = self.all().into_iter().filter(|(_, s)| {
            s.name == name && s.at >= since && s.at <= until && !taken.contains(&s.id)
        });
        Ok(earliest(
            asked.filter_map(|(path, _)| read(&path)),
            name,
            since,
            until,
            taken,
        ))
    }
}

/// The signals a run has taken, by id: but those a way of a race heard, did
/// nothing with, and gave back as it lost (`race.settled`, `back`).
pub fn taken(events: &[Value]) -> HashSet<String> {
    // Those the runs before it took, in whose place this one goes on
    // (`begin again`).
    let mut taken: HashSet<String> = before(events)
        .and_then(|o| o["taken"].as_object())
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default();
    // And those it was begun with: it has them as its input.
    if let Some(first) = events.first() {
        let with = first["data"]["origin"]["signals"].as_array();
        let with = with.into_iter().flatten().filter_map(|s| s["id"].as_str());
        taken.extend(with.map(String::from));
    }
    for e in events {
        if e["kind"] == "signal.received" {
            taken.extend(e["data"]["id"].as_str().map(String::from));
        } else if e["kind"] == "race.settled" || e["kind"] == "branch.settled" {
            for id in e["data"]["back"].as_array().into_iter().flatten() {
                taken.remove(id.as_str().unwrap_or(""));
            }
        }
    }
    taken
}

/// The waits a run has not yet ended, each as `{addr, step, round, signal,
/// match, until, follow}`: what `status` shows, and what a signal is matched
/// to. `signal` is null for the pause of a `follow` that wakes on time alone.
/// A run that has ended waits for nothing.
pub fn open_waits(events: &[Value]) -> Vec<Value> {
    if events.iter().any(|e| {
        matches!(
            e["kind"].as_str(),
            Some("run.done" | "run.failed" | "run.cancelled")
        )
    }) {
        return vec![];
    }
    let place = |e: &Value| {
        let addr = e["addr"].as_str().unwrap_or("").to_string();
        (addr, e["data"]["round"].as_u64())
    };
    let over: HashSet<(String, Option<u64>)> = events
        .iter()
        .filter(|e| {
            matches!(
                e["kind"].as_str(),
                Some("signal.received" | "signal.timeout")
            )
        })
        .map(place)
        .collect();
    // A `follow` that came to its end leaves the pause it was in.
    let followed: HashSet<&str> = events
        .iter()
        .filter(|e| e["kind"] == "follow.done")
        .filter_map(|e| e["addr"].as_str())
        .collect();
    let behind = crate::race::Behind::of(events);
    events
        .iter()
        .filter(|e| e["kind"] == "signal.waiting" && !over.contains(&place(e)))
        .filter(|e| !followed.contains(e["addr"].as_str().unwrap_or("")))
        .filter(|e| !behind.holds(e))
        .map(|w| {
            let mut said = json!({
                "addr": w["addr"], "step": w["path"], "round": w["data"]["round"],
                "signal": w["data"]["signal"], "match": w["data"]["match"],
                "until": w["data"]["until"], "follow": w["data"]["follow"],
            });
            if w["data"]["from"].is_array() {
                said["from"] = w["data"]["from"].clone();
            }
            // A way of a race with no `timeout` of its own: its time is a
            // bound of the engine's, and nobody's deadline.
            if w["data"]["for"] == NO_END {
                said["open"] = true.into();
            }
            said
        })
        .collect()
}

/// How long a way of a race waits that says no `timeout`: until another way
/// comes.
pub const NO_END: &str = "3650d";

/// When a run is next looked at if the signal `w` it waits for does not come:
/// none for a wait with no end, where nothing else of the run has one either.
pub fn looked_at(status: &Value, w: &Value) -> Option<i64> {
    let at = w["until"].as_i64()?;
    if w["open"] != true {
        return Some(at);
    }
    status["wakes_at"].as_i64().filter(|t| *t < at)
}

/// What began a run that goes on in the place of another (`begin again`), or
/// comes after it for the same (`one per`).
fn before(events: &[Value]) -> Option<&Value> {
    let origin = &events.first()?["data"]["origin"];
    (origin["again"].is_u64() || origin["after"].is_string()).then_some(origin)
}

/// The moment from which signals are a run's own: when it was asked for,
/// which is a little before the first line of its journal. One that goes on
/// in the place of another has those that one had not taken.
pub fn began(events: &[Value]) -> u64 {
    let Some(first) = events.first() else {
        return 0;
    };
    let line = first["ts"].as_u64().unwrap_or(0);
    before(events)
        .and_then(|o| o["since"].as_u64())
        .or_else(|| first["data"]["asked"].as_u64().filter(|at| *at <= line))
        .unwrap_or(line)
}

/// The signals a run has heard, those it was begun by and those the runs
/// before it had, each with the moment it arrived.
pub fn taken_at(events: &[Value]) -> Vec<(String, u64)> {
    let begun = events
        .first()
        .and_then(|e| e["data"]["origin"]["signals"].as_array());
    let begun = begun.into_iter().flatten().filter_map(|s| {
        let id = s["id"].as_str()?.to_string();
        Some((id, s["at"].as_u64().unwrap_or(u64::MAX)))
    });
    let earlier = before(events).and_then(|o| o["taken"].as_object());
    let earlier = earlier
        .into_iter()
        .flatten()
        .map(|(id, at)| (id.clone(), at.as_u64().unwrap_or(u64::MAX)));
    let own = events
        .iter()
        .filter(|e| e["kind"] == "signal.received")
        .filter_map(|e| {
            let id = e["data"]["id"].as_str()?.to_string();
            Some((id, e["data"]["at"].as_u64().unwrap_or(u64::MAX)))
        });
    begun.chain(earlier).chain(own).collect()
}

/// Whether a run's journal has a wait that something in the inbox answers: it
/// should be played now, not at its time.
pub fn ready(events: &[Value], inbox: &dyn Inbox, now: u64) -> bool {
    !to_hear(events, inbox, now).is_empty()
}

/// The signals in the inbox that a wait of the run may take. A `where` that
/// is more than an equality is asked only when the run is played, and may
/// refuse one: whoever plays the run for these does so once.
pub fn to_hear(events: &[Value], inbox: &dyn Inbox, now: u64) -> Vec<String> {
    let all = heard_by(events, inbox, now, |_| true);
    all.into_iter().map(|(_, _, id)| id).collect()
}

/// The same for the waits at some addresses, each with when it came.
pub fn heard_by(
    events: &[Value],
    inbox: &dyn Inbox,
    now: u64,
    of: impl Fn(&str) -> bool,
) -> Vec<Moment> {
    let all = heard_at(events, inbox, now, of).into_iter();
    let mut ids: Vec<Moment> = all.map(|(_, m)| m).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The same, each with the address of the wait it is for.
pub fn heard_at(
    events: &[Value],
    inbox: &dyn Inbox,
    now: u64,
    of: impl Fn(&str) -> bool,
) -> Vec<(String, Moment)> {
    let since = began(events);
    let taken = taken(events);
    let mut ids = vec![];
    for w in open_waits(events) {
        let addr = w["addr"].as_str().unwrap_or("");
        if !of(addr) {
            continue;
        }
        let Some(name) = w["signal"].as_str() else {
            continue;
        };
        let until = w["until"].as_u64().unwrap_or(u64::MAX);
        let came = inbox.list(name, since, until, &taken).unwrap_or_default();
        ids.extend(
            came.into_iter()
                .filter(|s| s.fits(&w["match"]) && s.since(&w["from"]) && !s.gone(now))
                .map(|s| (addr.to_string(), s.moment())),
        );
    }
    ids
}

/// The journals in `dir` whose runs wait for this signal and have not taken
/// it: each is to be played now.
pub fn waiting_for(dir: &std::path::Path, s: &Signal) -> Vec<PathBuf> {
    /// A journal as it was last read: its length and moment then, and what
    /// its run waits for, if anything. A run that has ended says nothing
    /// more, and is not read again for each signal that comes.
    type Read = (u64, Option<std::time::SystemTime>, Option<Arc<Asleep>>);
    static KNOWN: Mutex<Option<HashMap<PathBuf, Read>>> = Mutex::new(None);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut out = vec![];
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(m) = std::fs::metadata(&path) else {
            continue;
        };
        let (len, at) = (m.len(), m.modified().ok());
        let known = KNOWN
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .get(&path)
            .filter(|(l, a, _)| *l == len && *a == at)
            .map(|(_, _, w)| w.clone());
        let asleep = match known {
            Some(w) => w,
            None => {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let w = Asleep::read(&text).map(Arc::new);
                // Read longer than it was measured, it is measured again
                // the next time.
                KNOWN
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_or_insert_with(HashMap::new)
                    .insert(path.clone(), (len, at, w.clone()));
                w
            }
        };
        if asleep.is_some_and(|w| w.hears(s)) {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// What a run that is not over waits for.
struct Asleep {
    waits: Vec<Value>,
    since: u64,
    taken: HashSet<String>,
}

impl Asleep {
    fn read(journal: &str) -> Option<Asleep> {
        // Most journals never waited for a signal: not worth parsing.
        if !journal.contains("\"signal.waiting\"") {
            return None;
        }
        let events: Vec<Value> = journal
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let waits = open_waits(&events);
        (!waits.is_empty()).then(|| Asleep {
            waits,
            since: began(&events),
            taken: taken(&events),
        })
    }

    fn hears(&self, s: &Signal) -> bool {
        s.at >= self.since
            && !self.taken.contains(&s.id)
            && self.waits.iter().any(|w| {
                w["signal"] == s.name.as_str()
                    && s.fits(&w["match"])
                    && s.since(&w["from"])
                    && s.at <= w["until"].as_u64().unwrap_or(u64::MAX)
            })
    }
}

/// A fresh id for a signal that came with none: unique in this process and
/// across processes, so two signals in one instant are two signals.
pub fn fresh_id(name: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{name}-{:x}-p{:x}n{:x}",
        now_ms(),
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(id: &str, thread: &str, at: u64) -> Signal {
        Signal {
            id: id.into(),
            name: "s".into(),
            value: json!({"thread": thread}),
            at,
            nth: 0,
            by: "x".into(),
            kept: None,
            about: About::default(),
        }
    }

    #[test]
    fn the_same_id_is_kept_once_and_the_earliest_comes_first() {
        let dir = std::env::temp_dir().join(format!("leash-inbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inboxes: Vec<Box<dyn Inbox>> = vec![
            Box::new(MemoryInbox::new()),
            Box::new(FileInbox(dir.clone())),
        ];
        for i in inboxes {
            assert!(i.put(&sig("b", "t1", now_ms())).unwrap());
            assert!(!i.put(&sig("b", "t1", now_ms())).unwrap());
            assert!(i.put(&sig("a", "t1", now_ms() + 5)).unwrap());
            assert!(i.put(&sig("c", "t2", now_ms())).unwrap());
            let none = HashSet::new();
            let all = i.list("s", 0, u64::MAX, &none).unwrap();
            assert_eq!(all.len(), 3);
            assert_eq!(all.last().unwrap().id, "a");
            let t1: Vec<_> = all
                .iter()
                .filter(|s| s.fits(&json!({"thread": "t1"})))
                .collect();
            assert_eq!(t1.len(), 2);
            let taken: HashSet<String> = ["b".to_string()].into();
            assert_eq!(i.list("s", 0, u64::MAX, &taken).unwrap().len(), 2);
            assert!(i.list("s", 0, 1, &none).unwrap().is_empty());
            assert!(i.list("other", 0, u64::MAX, &none).unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
