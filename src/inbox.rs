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
    let value = crate::expr::whole(value.clone(), &decl.ty, file);
    crate::expr::conform(&value, &decl.ty, file).map_err(|m| format!("signal `{name}`: {m}"))?;
    Ok(Signal {
        id: id.to_string(),
        name: name.to_string(),
        value,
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

    /// The same, one after the other, until `see` has seen enough and says
    /// `false`: a run that takes thousands one by one does not read each of
    /// them thousands of times.
    fn look(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
        see: &mut dyn FnMut(&Signal) -> bool,
    ) -> Result<(), String> {
        for s in self.list(name, since, until, taken)? {
            if !see(&s) {
                break;
            }
        }
        Ok(())
    }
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
    fn look(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
        see: &mut dyn FnMut(&Signal) -> bool,
    ) -> Result<(), String> {
        (**self).look(name, since, until, taken, see)
    }
}

fn earliest<'s>(
    all: impl Iterator<Item = &'s Signal>,
    name: &str,
    since: u64,
    until: u64,
    taken: &HashSet<String>,
) -> Vec<Signal> {
    let mut v: Vec<Signal> = all
        .filter(|s| s.name == name && s.at >= since && s.at <= until && !taken.contains(&s.id))
        .cloned()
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

    /// Another, that holds what this one holds.
    pub fn copied(&self) -> Self {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        Self(Mutex::new(all.clone()))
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
        Ok(earliest(all.iter(), name, since, until, taken))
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

    /// What `of` makes of the folder as it stands. A signal is written whole
    /// and once, so what a file says is read the first time it is met and
    /// remembered: a week of signals is not read again for each that comes.
    fn folder<T>(&self, of: impl FnOnce(&Folder) -> T) -> Option<T> {
        static KNOWN: Mutex<Option<HashMap<PathBuf, Folder>>> = Mutex::new(None);
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let known = known.get_or_insert_with(HashMap::new);
        if !known.contains_key(&self.0) {
            known.insert(self.0.clone(), Folder::default());
        }
        let here = known.get_mut(&self.0)?;
        here.read(&self.0)?;
        Some(of(here))
    }

    fn all(&self) -> Vec<Arc<Head>> {
        self.folder(|f| f.heads.values().cloned().collect())
            .unwrap_or_default()
    }

    fn whole(&self, h: &Head) -> Option<Arc<Signal>> {
        match &h.whole {
            Some(s) => Some(s.clone()),
            None => read(&self.0.join(&h.file)).map(Arc::new),
        }
    }

    /// Every signal that is kept, in no order.
    pub fn every(&self) -> Vec<Signal> {
        let all = self.all().into_iter();
        all.filter_map(|h| read(&self.0.join(&h.file))).collect()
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
            .and_then(|()| crate::durable::rename(&tmp, &target))
            // For who remembers what the file said.
            .and_then(|()| crate::private::write(target.with_extension(BACK), ""))
            .map_err(|e| format!("{}: {e}", target.display()))
    }

    /// Whether the one of this id was taken back.
    pub fn is_back(&self, id: &str) -> bool {
        self.file_of(id).with_extension(BACK).exists()
    }

    /// What has been kept as long as it is to be is let go of.
    pub fn forget_old(&self) {
        let now = now_ms();
        for h in self.all() {
            if h.until < now {
                let path = self.0.join(&h.file);
                let _ = std::fs::remove_file(&path);
                if h.back {
                    let _ = std::fs::remove_file(path.with_extension(BACK));
                }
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

/// Beside a signal that was taken back: an empty file of this kind.
const BACK: &str = "back";
/// A signal of so much text is remembered whole, as long as all of them are
/// not more than `REMEMBERED` together; a larger one is read when it is
/// asked for.
const SMALL: usize = 4096;
const REMEMBERED: usize = 64 << 20;
static REMEMBERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What is remembered of a signal.
struct Head {
    file: OsString,
    name: String,
    moment: Moment,
    /// The moment it is let go of.
    until: u64,
    /// It was taken back.
    back: bool,
    whole: Option<Arc<Signal>>,
    size: usize,
}

impl Drop for Head {
    fn drop(&mut self) {
        if self.whole.is_some() {
            REMEMBERS.fetch_sub(self.size, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl Head {
    fn of(dir: &std::path::Path, file: &OsString, back: bool) -> Option<Head> {
        use std::sync::atomic::Ordering::SeqCst;
        let text = std::fs::read_to_string(dir.join(file)).ok()?;
        let s = Signal::from_json(&serde_json::from_str(&text).ok()?)?;
        let size = text.len();
        let small = size <= SMALL && REMEMBERS.load(SeqCst) + size <= REMEMBERED;
        if small {
            REMEMBERS.fetch_add(size, SeqCst);
        }
        Some(Head {
            file: file.clone(),
            name: s.name.clone(),
            moment: s.moment(),
            until: s.at + s.kept.unwrap_or(KEPT_MS).max(KNOWN_MS),
            back,
            whole: small.then(|| Arc::new(s)),
            size,
        })
    }
}

/// A folder of signals as this process knows it.
#[derive(Default)]
struct Folder {
    heads: HashMap<OsString, Arc<Head>>,
    /// Those of a name, the earliest first.
    named: HashMap<String, std::collections::BTreeMap<Moment, Arc<Head>>>,
    /// When the folder had last changed as it was read, and when that was.
    read: Option<(std::time::SystemTime, std::time::Instant)>,
}

impl Folder {
    /// Reads what is new in it. `None`: there is no such folder.
    fn read(&mut self, dir: &std::path::Path) -> Option<()> {
        // It is as it was, if its own time is and that was long past then:
        // two changes in one tick of the disk's clock have one time. And
        // it is read now and then whatever its time says.
        const TICK: std::time::Duration = std::time::Duration::from_secs(1);
        let changed = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
        if let (Some(at), Some((had, when))) = (changed, self.read) {
            if at == had && when.elapsed() < 2 * TICK {
                return Some(());
            }
        }
        self.read = None;
        let now = std::time::SystemTime::now();
        let all = std::fs::read_dir(dir).ok()?;
        let mut names: HashSet<OsString> = HashSet::new();
        let mut backs: HashSet<OsString> = HashSet::new();
        for n in all.flatten().map(|e| e.file_name()) {
            let path = std::path::Path::new(&n);
            if path.extension() == Some("json".as_ref()) {
                names.insert(n);
            } else if path.extension() == Some(BACK.as_ref()) {
                backs.insert(path.with_extension("json").into_os_string());
            }
        }
        let stale = |h: &Head| !names.contains(&h.file) || h.back != backs.contains(&h.file);
        let gone: Vec<OsString> = self
            .heads
            .values()
            .filter(|h| stale(h))
            .map(|h| h.file.clone())
            .collect();
        for n in gone {
            if let Some(h) = self.heads.remove(&n) {
                if let Some(its) = self.named.get_mut(&h.name) {
                    its.remove(&h.moment);
                }
            }
        }
        for n in names {
            if self.heads.contains_key(&n) {
                continue;
            }
            let back = backs.contains(&n);
            let Some(h) = Head::of(dir, &n, back).map(Arc::new) else {
                continue;
            };
            let its = self.named.entry(h.name.clone()).or_default();
            its.insert(h.moment.clone(), h.clone());
            self.heads.insert(n, h);
        }
        let old = |at: std::time::SystemTime| now.duration_since(at).is_ok_and(|d| d > TICK);
        self.read = changed
            .filter(|at| old(*at))
            .map(|at| (at, std::time::Instant::now()));
        Some(())
    }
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
        let mut all = vec![];
        self.look(name, since, until, taken, &mut |s| {
            all.push(s.clone());
            true
        })?;
        Ok(all)
    }

    fn look(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &HashSet<String>,
        see: &mut dyn FnMut(&Signal) -> bool,
    ) -> Result<(), String> {
        self.tidy();
        let asked: Vec<Arc<Head>> = self
            .folder(|f| {
                let its = f.named.get(name).into_iter();
                its.flat_map(|its| its.range((since, 0, String::new())..))
                    .take_while(|((at, _, _), _)| *at <= until)
                    .filter(|((_, _, id), _)| !taken.contains(id))
                    .map(|(_, h)| h.clone())
                    .collect()
            })
            .unwrap_or_default();
        for h in asked {
            // (One larger is read only now.)
            let Some(s) = self.whole(&h) else { continue };
            if !see(&s) {
                break;
            }
        }
        Ok(())
    }
}

/// The signals a run has taken, by id: but those a way of a race heard, did
/// nothing with, and gave back as it lost (`race.settled`, `back`); and so of
/// a branch that was stopped, or that stood beside what failed.
pub fn taken(events: &[Value]) -> HashSet<String> {
    let mut taken = HashSet::new();
    for (i, e) in events.iter().enumerate() {
        take(&mut taken, e, i == 0);
    }
    taken
}

/// The lines that give signals back (`back`): whoever heard them was given
/// up, and had done nothing with them.
pub(crate) const GIVE_BACK: [&str; 5] = [
    "race.settled",
    "branch.settled",
    "item.failed",
    "way.failed",
    "workflow.failed",
];

/// What one more line of a run says of those it has taken.
fn take(taken: &mut HashSet<String>, e: &Value, first: bool) {
    if first {
        // Those the runs before it took, in whose place this one goes on
        // (`begin again`).
        let had = before(std::slice::from_ref(e)).and_then(|o| o["taken"].as_object());
        taken.extend(had.into_iter().flat_map(|t| t.keys().cloned()));
        // And those it was begun with: it has them as its input.
        let with = e["data"]["origin"]["signals"].as_array();
        let with = with.into_iter().flatten().filter_map(|s| s["id"].as_str());
        taken.extend(with.map(String::from));
    }
    if e["kind"] == "signal.received" {
        taken.extend(e["data"]["id"].as_str().map(String::from));
        // Those it took with it, of which the lines may not be there yet.
        let with = e["data"]["with"].as_array().into_iter().flatten();
        taken.extend(with.filter_map(Value::as_str).map(String::from));
    } else if GIVE_BACK.contains(&e["kind"].as_str().unwrap_or("")) {
        for id in e["data"]["back"].as_array().into_iter().flatten() {
            taken.remove(id.as_str().unwrap_or(""));
        }
    }
}

/// What a run knows of its signals by heart, line by line: those it has
/// taken, and which lines are waits that nothing has ended yet.
#[derive(Default)]
pub(crate) struct Ears {
    taken: Arc<HashSet<String>>,
    open: Vec<(usize, String, Option<u64>)>,
}

impl Ears {
    /// One more line of the run, its number `at` in it.
    pub(crate) fn hear(&mut self, e: &Value, at: usize) {
        let kind = e["kind"].as_str().unwrap_or("");
        if at == 0 || kind == "signal.received" || GIVE_BACK.contains(&kind) {
            take(Arc::make_mut(&mut self.taken), e, at == 0);
        }
        let addr = e["addr"].as_str().unwrap_or("");
        let round = e["data"]["round"].as_u64();
        match kind {
            "signal.waiting" => self.open.push((at, addr.to_string(), round)),
            "signal.received" | "signal.timeout" => {
                self.open.retain(|(_, a, r)| a != addr || *r != round)
            }
            // A `follow` that came to its end leaves the pause it was in.
            "follow.done" => self.open.retain(|(_, a, _)| a != addr),
            _ => {}
        }
    }

    pub(crate) fn taken(&self) -> Arc<HashSet<String>> {
        self.taken.clone()
    }

    pub(crate) fn open(&self) -> impl Iterator<Item = usize> + '_ {
        self.open.iter().map(|(i, _, _)| *i)
    }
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
        .map(wait_said)
        .collect()
}

/// What `open_waits` says of one, by the line that began it.
pub(crate) fn wait_said(w: &Value) -> Value {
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
fn heard_at(
    events: &[Value],
    inbox: &dyn Inbox,
    now: u64,
    of: impl Fn(&str) -> bool,
) -> Vec<(String, Moment)> {
    heard_of(
        open_waits(events),
        began(events),
        &taken(events),
        inbox,
        now,
        of,
    )
}

/// What the inbox holds for these waits (`wait_said`) of a run that began at
/// `since` and has taken `taken`.
pub(crate) fn heard_of(
    waits: Vec<Value>,
    since: u64,
    taken: &HashSet<String>,
    inbox: &dyn Inbox,
    now: u64,
    of: impl Fn(&str) -> bool,
) -> Vec<(String, Moment)> {
    let mut ids = vec![];
    for w in waits {
        let addr = w["addr"].as_str().unwrap_or("");
        if !of(addr) {
            continue;
        }
        let Some(name) = w["signal"].as_str() else {
            continue;
        };
        let until = w["until"].as_u64().unwrap_or(u64::MAX);
        let _ = inbox.look(name, since, until, taken, &mut |s| {
            if s.fits(&w["match"]) && s.since(&w["from"]) && !s.gone(now) {
                ids.push((addr.to_string(), s.moment()));
            }
            true
        });
    }
    ids
}

/// The journals in `dir` whose runs wait for this signal and have not taken
/// it: each is to be played now.
pub fn waiting_for(dir: &std::path::Path, s: &Signal) -> Vec<PathBuf> {
    /// A journal as far as it was read. What is written there later is added
    /// to that: a long run is not read from its first line again for each of
    /// the thousands of signals that come to it.
    static KNOWN: Mutex<Option<HashMap<PathBuf, Arc<Mutex<Asleep>>>>> = Mutex::new(None);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut out = vec![];
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let known = KNOWN
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .entry(path.clone())
            .or_default()
            .clone();
        let mut asleep = known.lock().unwrap_or_else(|e| e.into_inner());
        if asleep.read_on(&path).is_some() && asleep.hears(s) {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// What a run waits for, as far as its journal was read.
#[derive(Default)]
struct Asleep {
    /// The whole lines read, in bytes and in number, and the file's time then.
    upto: u64,
    lines: usize,
    at: Option<std::time::SystemTime>,
    over: bool,
    since: u64,
    ears: Ears,
    /// What it said as it began to wait, by the number of the line.
    waits: HashMap<usize, Value>,
    behind: crate::race::Behind,
}

/// What a line says that changes what a run waits for. (Most lines do not:
/// they are not worth parsing.)
const HEARD_OF: [&str; 14] = [
    "signal.waiting",
    "signal.received",
    "signal.timeout",
    "follow.done",
    "race.",
    "branch.",
    "loop.enough",
    "block.left",
    "item.failed",
    "way.failed",
    "workflow.failed",
    "run.done",
    "run.failed",
    "run.cancelled",
];

impl Asleep {
    fn read_on(&mut self, path: &std::path::Path) -> Option<()> {
        use std::io::{Read, Seek, SeekFrom};
        let m = std::fs::metadata(path).ok()?;
        let at = m.modified().ok();
        if m.len() < self.upto || m.len() == self.upto && at != self.at {
            // Another file than it was: one restored, or scrubbed.
            *self = Asleep::default();
        }
        if m.len() == self.upto || self.over && self.at == at {
            return Some(());
        }
        let mut f = std::fs::File::open(path).ok()?;
        f.seek(SeekFrom::Start(self.upto)).ok()?;
        let mut new = vec![];
        f.read_to_end(&mut new).ok()?;
        // Half a line is read when it is whole.
        let whole = new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        for line in String::from_utf8_lossy(&new[..whole]).lines() {
            self.add(line);
        }
        self.upto += whole as u64;
        self.at = at;
        if self.over {
            self.waits.clear();
            self.ears = Ears::default();
            self.behind = Default::default();
        }
        Some(())
    }

    fn add(&mut self, line: &str) {
        let i = self.lines;
        if i > 0 && !HEARD_OF.iter().any(|k| line.contains(k)) {
            return;
        }
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            return;
        };
        self.lines += 1;
        if i == 0 {
            self.since = began(std::slice::from_ref(&e));
        }
        self.ears.hear(&e, i);
        self.behind.add(&e);
        match e["kind"].as_str().unwrap_or("") {
            "signal.waiting" => {
                let open: HashSet<usize> = self.ears.open().collect();
                self.waits.retain(|i, _| open.contains(i));
                self.waits.insert(i, e);
            }
            "run.done" | "run.failed" | "run.cancelled" => self.over = true,
            _ => {}
        }
    }

    fn hears(&self, s: &Signal) -> bool {
        let mut open = self.ears.open().filter_map(|i| self.waits.get(&i));
        !self.over
            && s.at >= self.since
            && open.any(|w| {
                let d = &w["data"];
                d["signal"] == s.name.as_str()
                    && s.fits(&d["match"])
                    && s.since(&d["from"])
                    && s.at <= d["until"].as_u64().unwrap_or(u64::MAX)
                    && !self.behind.holds(w)
            })
            && !self.ears.taken().contains(&s.id)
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
