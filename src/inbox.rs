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

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

/// How long a signal is kept for runs that have not taken it yet: seven days.
pub const KEPT_MS: u64 = 7 * 86_400_000;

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
    /// Who said it: a role, or the run that emitted it.
    pub by: String,
}

impl Signal {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "signal": self.name,
            "value": self.value, "at": self.at, "by": self.by,
        })
    }

    pub fn from_json(v: &Value) -> Option<Signal> {
        Some(Signal {
            id: v["id"].as_str()?.to_string(),
            name: v["signal"].as_str()?.to_string(),
            value: v["value"].clone(),
            at: v["at"].as_u64()?,
            by: v["by"].as_str().unwrap_or("").to_string(),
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
        by: by.to_string(),
    })
}

pub trait Inbox: Send + Sync {
    /// Keeps a signal. `false`: one with this id was kept already, and this
    /// one is the same delivery again (a webhook that retried).
    fn put(&self, s: &Signal) -> Result<bool, String>;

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
    v.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    v
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// An inbox that lives as long as the engine that holds it.
#[derive(Default)]
pub struct MemoryInbox(Mutex<Vec<Signal>>);

impl MemoryInbox {
    pub fn new() -> Self {
        Self::default()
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

    /// The signal kept under this id, if one is.
    pub fn kept(&self, id: &str) -> Option<Signal> {
        let text = std::fs::read_to_string(self.file_of(id)).ok()?;
        Signal::from_json(&serde_json::from_str(&text).ok()?)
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

    fn all(&self) -> Vec<(PathBuf, Signal)> {
        let Ok(dir) = std::fs::read_dir(&self.0) else {
            return vec![];
        };
        dir.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let text = std::fs::read_to_string(e.path()).ok()?;
                let v: Value = serde_json::from_str(&text).ok()?;
                Some((e.path(), Signal::from_json(&v)?))
            })
            .collect()
    }

    /// What was kept for longer than `KEPT_MS` is let go of.
    pub fn forget_old(&self) {
        let limit = now_ms().saturating_sub(KEPT_MS);
        for (path, s) in self.all() {
            if s.at < limit {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

impl Inbox for FileInbox {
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
                self.forget_old();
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
        Ok(earliest(
            self.all().into_iter().map(|(_, s)| s),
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
    let mut taken = HashSet::new();
    for e in events {
        if e["kind"] == "signal.received" {
            taken.extend(e["data"]["id"].as_str().map(String::from));
        } else if e["kind"] == "race.settled" {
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
    let behind = crate::race::Behind::of(events);
    events
        .iter()
        .filter(|e| e["kind"] == "signal.waiting" && !behind.holds(e))
        .filter(|w| {
            !events.iter().any(|e| {
                matches!(
                    e["kind"].as_str(),
                    Some("signal.received" | "signal.timeout")
                ) && e["addr"] == w["addr"]
                    && e["data"]["round"] == w["data"]["round"]
            })
        })
        .map(|w| {
            json!({
                "addr": w["addr"], "step": w["path"], "round": w["data"]["round"],
                "signal": w["data"]["signal"], "match": w["data"]["match"],
                "until": w["data"]["until"], "follow": w["data"]["follow"],
            })
        })
        .collect()
}

/// When a run began: the first line of its journal.
pub fn began(events: &[Value]) -> u64 {
    events.first().and_then(|e| e["ts"].as_u64()).unwrap_or(0)
}

/// Whether a run's journal has a wait that something in the inbox answers: it
/// should be played now, not at its time.
pub fn ready(events: &[Value], inbox: &dyn Inbox) -> bool {
    let since = began(events);
    let taken = taken(events);
    open_waits(events).iter().any(|w| {
        let (Some(name), until) = (
            w["signal"].as_str(),
            w["until"].as_u64().unwrap_or(u64::MAX),
        ) else {
            return false;
        };
        inbox
            .list(name, since, until, &taken)
            .ok()
            .is_some_and(|l| l.iter().any(|s| s.fits(&w["match"])))
    })
}

/// The journals in `dir` whose runs wait for this signal and have not taken
/// it: each is to be played now.
pub fn waiting_for(dir: &std::path::Path, s: &Signal) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut out = vec![];
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        // Most journals never waited for a signal: not worth parsing.
        if !text.contains("\"signal.waiting\"") {
            continue;
        }
        let events: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let since = began(&events);
        let hit = open_waits(&events).iter().any(|w| {
            w["signal"] == s.name.as_str()
                && s.fits(&w["match"])
                && s.at >= since
                && s.at <= w["until"].as_u64().unwrap_or(u64::MAX)
        }) && !taken(&events).contains(&s.id);
        if hit {
            out.push(path);
        }
    }
    out.sort();
    out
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
            by: "x".into(),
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
