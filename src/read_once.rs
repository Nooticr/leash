//! What a list says of each run, read once from its journal.
//!
//! `GET /runs` and `GET /worklist` go through every run a server keeps. What
//! they say of one follows from its journal and from nothing else: not from
//! who asks, nor from the hour, which are looked at afterwards. So it is kept,
//! as the few hundred bytes it is, for as long as the journal is the file it
//! was; of tens of thousands of runs only those that went on since are read
//! again. (In a debug build each thing kept is held against the journal as it
//! is used.)

use crate::journal::Journal;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

/// The most that is kept of all journals together, in bytes. What is beyond
/// it is read each time.
const MOST: usize = 96 << 20;
/// What an entry takes besides its texts, about.
const BESIDES: usize = 400;
static KEPT: AtomicUsize = AtomicUsize::new(0);

/// Whose run it is: the workflow its first line names, and the version of the
/// program it is on now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Whose {
    pub workflow: Option<String>,
    pub plan: Option<String>,
}

/// What the lists say of a run.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub state: String,
    /// The fields of its line in `GET /runs`, as JSON, but for the two that
    /// do not follow from the journal: before `newest`, and after it.
    head: String,
    tail: String,
    workflow: Option<String>,
    plan: String,
    /// The questions that are open, each as JSON, and whether its time ran
    /// out.
    asks: Vec<(String, bool)>,
}

impl Page {
    /// Nothing in it: it is not the journal of a run. An error: it could not
    /// be read, and what it says is not known.
    fn of(path: &str) -> Result<Option<Page>, String> {
        match Journal::existing(path) {
            Ok(j) => Ok(Page::from(&j, path)),
            Err(m) if crate::held_up::by_the_machine(&m) => Err(m),
            Err(_) => Ok(None),
        }
    }

    fn from(j: &Journal, path: &str) -> Option<Page> {
        let s = crate::standing(j, path).ok()?;
        let fields = |v: Value| {
            let text = v.to_string();
            text[1..text.len() - 1].to_string()
        };
        let head = json!({
            "workflow": s["workflow"], "state": s["state"], "events": s["events"],
            "plan": s["plan"],
        });
        let mut tail = json!({
            "waiting_on": s["pending"].as_array().map(|p| p.len()).unwrap_or(0), "cost": s["cost"],
            "started_at": s["started_at"], "ended_at": s["ended_at"],
        });
        for k in ["of", "shown", "marks"] {
            if !s[k].is_null() {
                tail[k] = s[k].clone();
            }
        }
        let late = |q: &Value| {
            let mut all = j.of_kind("ask.timeout");
            all.any(|e| crate::people::ended(e, q))
        };
        let asks = j.pending();
        let asks = asks.iter().map(|q| (q.to_string(), late(q))).collect();
        Some(Page {
            state: s["state"].as_str().unwrap_or("").to_string(),
            head: fields(head),
            tail: fields(tail),
            workflow: j.workflow_name().map(String::from),
            plan: s["plan"].as_str().unwrap_or("").to_string(),
            asks,
        })
    }

    /// Its line in `GET /runs`. `more`: what else is said of it.
    pub fn line(&self, id: &str, newest: bool, more: Option<(&str, &Value)>) -> String {
        let (head, tail) = (&self.head, &self.tail);
        let more = more.map(|(k, v)| format!(",{}:{v}", json!(k)));
        let more = more.unwrap_or_default();
        format!(
            "{{\"id\":{},{head},\"newest\":{newest},{tail}{more}}}",
            json!(id)
        )
    }

    /// Whether the run is on this version of the program.
    pub fn is_on(&self, plan: &str) -> bool {
        self.plan == plan
    }

    pub fn workflow(&self) -> Option<&str> {
        self.workflow.as_deref()
    }

    /// What the program and the workflow said of themselves as it began.
    pub fn marks(&self) -> Value {
        let tail: Value = serde_json::from_str(&format!("{{{}}}", self.tail)).unwrap_or_default();
        tail["marks"].clone()
    }

    /// The questions that are open, each with whether its time ran out.
    pub fn asks(&self) -> impl Iterator<Item = (Value, bool)> + '_ {
        let read = |(q, late): &(String, bool)| Some((serde_json::from_str(q).ok()?, *late));
        self.asks.iter().filter_map(read)
    }

    fn size(&self) -> usize {
        let asks = self.asks.iter().map(|(q, _)| q.len() + 32);
        self.head.len() + self.tail.len() + asks.sum::<usize>()
    }
}

/// Which file it was, and how far it was written: a journal grows, and one
/// that is written anew (scrubbed, restored) is another file.
#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    len: u64,
    at: Option<SystemTime>,
    file: (u64, i64, i64),
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        // (Of the file, not of the folder's list: Windows brings that one up
        // to date later.)
        let m = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        let file = {
            use std::os::unix::fs::MetadataExt;
            (m.ino(), m.ctime(), m.ctime_nsec())
        };
        #[cfg(not(unix))]
        let file = (0, 0, 0);
        m.is_file().then(|| Stamp {
            len: m.len(),
            at: m.modified().ok(),
            file,
        })
    }
}

struct Known {
    stamp: Stamp,
    whose: Option<Arc<Whose>>,
    /// Nothing in it: the file is not the journal of a run.
    page: Option<Option<Arc<Page>>>,
    size: usize,
}

impl Drop for Known {
    fn drop(&mut self) {
        KEPT.fetch_sub(self.size, Ordering::SeqCst);
    }
}

/// By the folder, and in it by the name of the file.
type Folders = HashMap<String, HashMap<String, Known>>;
static KNOWN: Mutex<Option<Folders>> = Mutex::new(None);

fn known() -> MutexGuard<'static, Option<Folders>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

fn parted(path: &str) -> (&str, &str) {
    let at = path.rfind(std::path::is_separator).map_or(0, |i| i + 1);
    path.split_at(at)
}

/// What is kept of this journal, where it is as it was then.
fn kept<T>(path: &str, stamp: &Stamp, of: impl Fn(&Known) -> Option<T>) -> Option<T> {
    let (dir, name) = parted(path);
    let known = known();
    let k = known.as_ref()?.get(dir)?.get(name)?;
    (k.stamp == *stamp).then(|| of(k)).flatten()
}

fn keep(path: &str, stamp: Stamp, size: usize, put: impl FnOnce(&mut Known)) {
    let (dir, name) = parted(path);
    let mut known = known();
    let all = known.get_or_insert_with(HashMap::new);
    let all = all.entry(dir.to_string()).or_default();
    if all.get(name).is_none_or(|k| k.stamp != stamp) {
        all.remove(name);
        if KEPT.load(Ordering::SeqCst) > MOST {
            return;
        }
        KEPT.fetch_add(BESIDES, Ordering::SeqCst);
        let new = Known {
            stamp,
            whose: None,
            page: None,
            size: BESIDES,
        };
        all.insert(name.to_string(), new);
    }
    let k = all.get_mut(name).expect("just looked at");
    KEPT.fetch_add(size, Ordering::SeqCst);
    k.size += size;
    put(k);
}

/// Whose run the journal is of. Nothing where there is no such file; an
/// error where it is there and could not be read.
pub fn whose(path: &str) -> std::io::Result<Option<Arc<Whose>>> {
    let Some(stamp) = Stamp::of(Path::new(path)) else {
        return Ok(None);
    };
    let read = || -> std::io::Result<Whose> {
        let bytes = std::fs::read(path)?;
        let text = String::from_utf8_lossy(&bytes);
        let first = text.lines().find(|l| !l.trim().is_empty());
        let first = first.and_then(|l| serde_json::from_str::<Value>(l).ok());
        let first = first.filter(|e| e["kind"] == "run.started");
        Ok(Whose {
            workflow: first.and_then(|e| e["data"]["workflow"].as_str().map(String::from)),
            plan: crate::versions::plan_of(&text),
        })
    };
    if let Some(had) = kept(path, &stamp, |k| k.whose.clone()) {
        held(path, &stamp, &*had, || read().ok());
        return Ok(Some(had));
    }
    let new = Arc::new(read()?);
    keep(path, stamp, 80, |k| k.whose = Some(new.clone()));
    Ok(Some(new))
}

/// What the lists say of the run of this journal. Nothing where the file is
/// not the journal of a run.
pub fn page(path: &str) -> Option<Arc<Page>> {
    let stamp = Stamp::of(Path::new(path))?;
    if let Some(had) = kept(path, &stamp, |k| k.page.clone()) {
        held(path, &stamp, &had, || {
            Some(Page::of(path).ok()?.map(Arc::new))
        });
        return had;
    }
    let new = Page::of(path).ok()?.map(Arc::new);
    let size = new.as_ref().map_or(0, |p| p.size());
    keep(path, stamp, size, |k| k.page = Some(new.clone()));
    new
}

/// Reads those of these journals, of one folder, that nothing is kept of,
/// several side by side: after a start that is all of them.
pub fn ahead(paths: &[String]) {
    const FEW: usize = 64;
    let Some(first) = paths.first() else { return };
    let has: HashSet<String> = {
        let known = known();
        let its = known.as_ref().and_then(|k| k.get(parted(first).0));
        // (Counted before they are looked for one by one.)
        if its.map_or(0, HashMap::len) + FEW > paths.len() {
            return;
        }
        let read = its.into_iter().flatten().filter(|(_, k)| k.page.is_some());
        read.map(|(name, _)| name.clone()).collect()
    };
    if KEPT.load(Ordering::SeqCst) > MOST {
        return;
    }
    let new = paths.iter().filter(|p| !has.contains(parted(p).1));
    let new: Vec<&String> = new.collect();
    let at = AtomicUsize::new(0);
    let several = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    std::thread::scope(|s| {
        for _ in 0..several {
            s.spawn(|| {
                while let Some(path) = new.get(at.fetch_add(1, Ordering::SeqCst)) {
                    page(path);
                }
            });
        }
    });
}

/// In a debug build: what is kept is what the journal says, unless that has
/// just been written to.
fn held<T: PartialEq + std::fmt::Debug>(
    path: &str,
    stamp: &Stamp,
    had: &T,
    read: impl FnOnce() -> Option<T>,
) {
    if cfg!(debug_assertions) {
        let Some(now) = read() else { return };
        if Stamp::of(Path::new(path)).as_ref() == Some(stamp) {
            assert_eq!(had, &now, "{path}: what was kept of it is not what it says");
        }
    }
}

/// Nothing is kept any more of the journals of this folder that are gone or
/// were written anew: what was taken out of one (`leash prune`, `redact`) is
/// not to stay here until somebody asks for a list.
pub fn tidy(dir: &str) {
    let trim = |d: &str| d.trim_end_matches(std::path::is_separator).to_string();
    let its: Vec<(String, String, Stamp)> = {
        let known = known();
        let folders = known.iter().flatten().filter(|(f, _)| trim(f) == trim(dir));
        folders
            .flat_map(|(f, its)| its.iter().map(|(n, k)| (f.clone(), n.clone(), k.stamp)))
            .collect()
    };
    for (folder, name, was) in its {
        if Stamp::of(Path::new(&format!("{folder}{name}"))) != Some(was) {
            let mut known = known();
            let its = known.as_mut().and_then(|k| k.get_mut(&folder));
            its.map(|its| its.remove(&name));
        }
    }
}

/// Nothing is kept of journals of this folder but of these, by the names of
/// their files: the others are gone.
pub fn only(dir: &str, names: &HashSet<&str>) {
    let mut known = known();
    for (folder, its) in known.iter_mut().flatten() {
        if folder.trim_end_matches(std::path::is_separator)
            == dir.trim_end_matches(std::path::is_separator)
        {
            its.retain(|name, _| names.contains(name.as_str()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_kept_of_a_journal_that_is_gone_or_was_written_anew() {
        let dir = std::env::temp_dir().join(format!("leash-read-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let folder = format!("{}/", dir.display());
        let write = |name: &str, n: usize| {
            let line = json!({"ts": 1, "plan": "p", "addr": "", "path": "", "kind": "run.started",
                "k": "a", "data": {"workflow": "w", "inputs": {"n": "x".repeat(n)}}});
            std::fs::write(dir.join(name), format!("{line}\n")).unwrap();
        };
        let kept = || -> Vec<String> {
            let known = known();
            let its = known.as_ref().and_then(|k| k.get(&folder));
            let mut names: Vec<String> =
                its.into_iter().flatten().map(|(n, _)| n.clone()).collect();
            names.sort();
            names
        };
        for (i, name) in ["a.jsonl", "b.jsonl", "c.jsonl"].into_iter().enumerate() {
            write(name, i);
            let of = page(&format!("{folder}{name}")).unwrap();
            assert_eq!((of.state.as_str(), of.workflow()), ("running", Some("w")));
        }
        assert_eq!(kept(), ["a.jsonl", "b.jsonl", "c.jsonl"]);
        tidy(&folder);
        assert_eq!(kept().len(), 3, "what is as it was stays");
        std::fs::remove_file(dir.join("a.jsonl")).unwrap();
        write("b.jsonl", 0);
        tidy(dir.to_str().unwrap());
        assert_eq!(kept(), ["c.jsonl"]);
        only(&folder, &HashSet::new());
        assert!(kept().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
