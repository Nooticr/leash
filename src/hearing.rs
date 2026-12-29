//! Which runs of a folder wait for a signal.
//!
//! A run that waits says on its journal for what (`signal.waiting`, and as a
//! hint the values that its `where` compares with). Here that is kept as an
//! index, by the name of the signal and by those values: of tens of
//! thousands of runs that wait, the one an event is for is found at once.
//! What the index gives is read again on the run's own journal, so a run is
//! never played for what it no longer waits for.
//!
//! The other mistake would be a run that waits and is not in the index. A run
//! of this process says that it came to wait (`came_to_wait`). One that
//! another process plays in the same folder (`leash run`, another server) is
//! found by a look through the folder. That costs some microseconds for each
//! journal, whether the run has ended or not, so where there are many a
//! server does not do it for each signal, but a twentieth of the time at
//! most. The signals that came since its last look are kept, and held against
//! what the next one finds.

use crate::inbox::{began, key_text, Ears, Signal};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// A look that takes no longer is done for each signal.
const QUICK: Duration = Duration::from_millis(1);
/// One that takes longer is done again after so many times as long,
const SHARE: u32 = 20;
/// and after this at the latest.
const LONGEST: Duration = Duration::from_secs(2);

/// The journals in `dir` whose runs wait for this signal and have not taken
/// it: each is to be played now.
pub fn waiting_for(dir: &Path, s: &Signal) -> Vec<PathBuf> {
    let here = here(dir);
    let later = lock(&here.late).tell.is_some();
    let mut folder = lock(&here.folder);
    let asked = Instant::now();
    if later && !folder.is_due() {
        for name in std::mem::take(&mut *lock(&here.came)) {
            folder.read_on(dir, &name);
        }
        let out = folder.hearing(dir, s);
        drop(folder);
        here.looks_later(dir, asked, s, &out);
        return out;
    }
    folder.look(dir, &here.came);
    folder.hearing(dir, s)
}

/// What is known of journals of `dir` that are gone, or were written anew, is
/// let go of, where anything is known of it.
pub fn tidy(dir: &Path) {
    let known = lock(&KNOWN);
    let here = known.as_ref().and_then(|k| k.get(&plain(dir))).cloned();
    drop(known);
    if let Some(here) = here {
        let mut folder = lock(&here.folder);
        if folder.looked.is_some() {
            folder.look(dir, &here.came);
        }
    }
}

/// Whoever plays the runs of `dir` is told of those that are found to have
/// waited for a signal that came a moment ago.
pub fn tells(dir: &Path, tell: impl Fn(&Path) + Send + Sync + 'static) {
    lock(&here(dir).late).tell = Some(Arc::new(tell));
}

/// A run of this process has just written that it waits for a signal.
pub(crate) fn came_to_wait(journal: &str) {
    let path = Path::new(journal);
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let known = lock(&KNOWN);
    let here = known.as_ref().and_then(|k| k.get(&plain(dir))).cloned();
    drop(known);
    if let Some(here) = here {
        lock(&here.came).insert(name.to_owned());
    }
}

static KNOWN: Mutex<Option<HashMap<PathBuf, Arc<Here>>>> = Mutex::new(None);

fn here(dir: &Path) -> Arc<Here> {
    let mut known = lock(&KNOWN);
    let known = known.get_or_insert_with(HashMap::new);
    known.entry(plain(dir)).or_default().clone()
}

fn plain(dir: &Path) -> PathBuf {
    match dir.as_os_str().is_empty() {
        true => PathBuf::from("."),
        false => dir.to_path_buf(),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What this process knows of a folder.
#[derive(Default)]
struct Here {
    folder: Mutex<Folder>,
    /// The journals of runs of this process that came to wait since they were
    /// last read.
    came: Mutex<HashSet<OsString>>,
    late: Mutex<Late>,
}

type Tell = Arc<dyn Fn(&Path) + Send + Sync>;

/// A signal to be held against what the next look finds.
struct Came {
    signal: Signal,
    /// When it was held against what was known.
    at: Instant,
    /// Whom it was for then: they are not told again.
    told: HashSet<PathBuf>,
}

#[derive(Default)]
struct Late {
    signals: Vec<Came>,
    /// Somebody is about to look.
    looks: bool,
    tell: Option<Tell>,
}

impl Here {
    fn looks_later(self: &Arc<Here>, dir: &Path, at: Instant, s: &Signal, told: &[PathBuf]) {
        let mut late = lock(&self.late);
        late.signals.push(Came {
            signal: s.clone(),
            at,
            told: told.iter().cloned().collect(),
        });
        if late.looks {
            return;
        }
        let (here, dir) = (self.clone(), dir.to_path_buf());
        let looks = std::thread::Builder::new().spawn(move || here.looks_again(&dir));
        // Where there is no room for a thread, the next signal tries again.
        late.looks = looks.is_ok();
    }

    fn looks_again(&self, dir: &Path) {
        /// Should this thread fail, the next signal begins another.
        struct Looks<'a>(&'a Here);
        impl Drop for Looks<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    lock(&self.0.late).looks = false;
                }
            }
        }
        let _looks = Looks(self);
        loop {
            let due = lock(&self.folder).due();
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let (signals, tell) = {
                let mut late = lock(&self.late);
                let signals = std::mem::take(&mut late.signals);
                late.looks = !signals.is_empty();
                (signals, late.tell.clone())
            };
            let last = signals.iter().map(|c| c.at).max();
            let (Some(last), Some(tell)) = (last, tell) else {
                return;
            };
            let mut folder = lock(&self.folder);
            // Somebody else may have looked since.
            if folder.looked.is_none_or(|(at, _)| at <= last) {
                folder.look(dir, &self.came);
            }
            let mut found: BTreeSet<PathBuf> = BTreeSet::new();
            for c in &signals {
                let its = folder.hearing(dir, &c.signal);
                found.extend(its.into_iter().filter(|p| !c.told.contains(p)));
            }
            drop(folder);
            for path in &found {
                tell(path);
            }
        }
    }
}

/// The values a `where` compares with, in the order of their fields.
type Values = Vec<Option<String>>;
/// The runs that wait for a signal: by the fields that the `where` of each
/// names, and by what these are to be.
type Those = HashMap<Vec<String>, HashMap<Values, HashSet<OsString>>>;

#[derive(Default)]
struct Folder {
    runs: HashMap<OsString, Known>,
    by: HashMap<String, Those>,
    /// When the last look began, and how long it took.
    looked: Option<(Instant, Duration)>,
    looks: u64,
}

/// What is known of a run.
#[derive(Default)]
struct Known {
    /// How much of its journal was read, in whole lines, and the file's time
    /// then.
    upto: u64,
    at: Option<SystemTime>,
    /// It has ended, and hears nothing any more.
    over: bool,
    /// What it waits for, where it has not.
    asleep: Box<Asleep>,
    /// Where the index has it.
    under: Vec<(String, Vec<String>, Values)>,
    /// The look that saw it last.
    seen: u64,
}

impl Folder {
    /// When it is to be looked through again.
    fn due(&self) -> Instant {
        /// For tests: this long after each look, in milliseconds.
        static SAID: OnceLock<Option<u64>> = OnceLock::new();
        let said = SAID.get_or_init(|| std::env::var("LEASH_LOOK_AGAIN_MS").ok()?.parse().ok());
        let Some((at, took)) = self.looked else {
            return Instant::now();
        };
        match said {
            Some(ms) => at + Duration::from_millis(*ms),
            None if took < QUICK => at,
            None => at + took + (took * SHARE).min(LONGEST),
        }
    }

    fn is_due(&self) -> bool {
        self.due() <= Instant::now()
    }

    /// Reads what is new in each journal of the folder.
    fn look(&mut self, dir: &Path, came: &Mutex<HashSet<OsString>>) {
        let began = Instant::now();
        self.looks += 1;
        // Those that come from now on may be missed by this look.
        let all = match std::fs::read_dir(dir) {
            // Not looked through: what was known stays, and the next signal
            // has it tried again.
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                self.looks -= 1;
                return;
            }
            all => all,
        };
        lock(came).clear();
        for e in all.into_iter().flatten().flatten() {
            let name = e.file_name();
            if Path::new(&name).extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            // (Of the file, not of the list: Windows keeps that one for later.)
            if let Ok(m) = std::fs::metadata(e.path()) {
                self.read(dir, &name, &m);
            }
        }
        // Those that were deleted.
        let now = self.looks;
        let gone = self.runs.iter().filter(|(_, r)| r.seen != now);
        let gone: Vec<OsString> = gone.map(|(name, _)| name.clone()).collect();
        for name in gone {
            self.forget(&name);
        }
        self.looked = Some((began, began.elapsed()));
    }

    fn read_on(&mut self, dir: &Path, name: &OsStr) {
        match std::fs::metadata(dir.join(name)) {
            Ok(m) => self.read(dir, name, &m),
            Err(_) => self.forget(name),
        }
    }

    fn forget(&mut self, name: &OsStr) {
        if let Some(gone) = self.runs.remove(name) {
            leave(&mut self.by, &gone.under, name);
        }
    }

    fn read(&mut self, dir: &Path, name: &OsStr, m: &std::fs::Metadata) {
        if !self.runs.contains_key(name) {
            self.runs.insert(name.to_owned(), Known::default());
        }
        let known = self.runs.get_mut(name).expect("just put there");
        known.seen = self.looks;
        let path = || dir.join(name);
        if known.read_on(path, m) {
            leave(&mut self.by, &known.under, name);
            known.under = known.asleep.waits.values().map(under).collect();
            for (signal, fields, values) in &known.under {
                let those = self.by.entry(signal.clone()).or_default();
                let its = those.entry(fields.clone()).or_default();
                let its = its.entry(values.clone()).or_default();
                its.insert(name.to_owned());
            }
        }
    }

    /// The journals of those that wait for this signal, each read to its end.
    fn hearing(&mut self, dir: &Path, s: &Signal) -> Vec<PathBuf> {
        let mut names: BTreeSet<OsString> = BTreeSet::new();
        for (fields, its) in self.by.get(&s.name).into_iter().flatten() {
            let of = |field: &String| key_text(&s.value[field.as_str()]);
            let values: Values = fields.iter().map(of).collect();
            names.extend(its.get(&values).into_iter().flatten().cloned());
        }
        if cfg!(debug_assertions) {
            // What the index has is what a look at each run finds.
            let hears = |k: &Known| !k.over && k.asleep.hears(s);
            let each = self.runs.iter().filter(|(_, k)| hears(k));
            let each: BTreeSet<&OsString> = each.map(|(name, _)| name).collect();
            let found = names
                .iter()
                .filter(|n| self.runs.get(*n).is_some_and(hears));
            assert_eq!(each, found.collect(), "who waits for `{}`", s.name);
        }
        let mut out = vec![];
        for name in names {
            self.read_on(dir, &name);
            let known = self.runs.get(&name);
            if known.is_some_and(|k| !k.over && k.asleep.hears(s)) {
                out.push(dir.join(name));
            }
        }
        out
    }
}

/// Where a wait, as its journal says it, stands in the index.
fn under(wait: &Value) -> (String, Vec<String>, Values) {
    let d = &wait["data"];
    let hint = d["match"].as_object().into_iter().flatten();
    let hint = hint.map(|(field, want)| (field.clone(), want.as_str().map(String::from)));
    let (fields, values) = hint.unzip();
    (
        d["signal"].as_str().unwrap_or("").to_string(),
        fields,
        values,
    )
}

fn leave(by: &mut HashMap<String, Those>, under: &[(String, Vec<String>, Values)], name: &OsStr) {
    for (signal, fields, values) in under {
        let Some(those) = by.get_mut(signal) else {
            continue;
        };
        let Some(its) = those.get_mut(fields) else {
            continue;
        };
        if let Some(runs) = its.get_mut(values) {
            runs.remove(name);
            if runs.is_empty() {
                its.remove(values);
            }
        }
        if its.is_empty() {
            those.remove(fields);
        }
        if those.is_empty() {
            by.remove(signal);
        }
    }
}

impl Known {
    /// Reads what was written since: whether it waits for something else now.
    fn read_on(&mut self, path: impl Fn() -> PathBuf, m: &std::fs::Metadata) -> bool {
        use std::io::{Read, Seek, SeekFrom};
        let at = m.modified().ok();
        let mut anew = false;
        if m.len() < self.upto || m.len() == self.upto && at != self.at {
            // Another file than it was: one restored, or scrubbed.
            anew = !self.under.is_empty();
            *self = Known {
                under: std::mem::take(&mut self.under),
                seen: self.seen,
                ..Known::default()
            };
        }
        if m.len() == self.upto || self.over && self.at == at {
            return anew;
        }
        let mut new = vec![];
        let read = std::fs::File::open(path()).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.upto))?;
            f.read_to_end(&mut new)
        });
        if read.is_err() {
            return anew;
        }
        // Half a line is read when it is whole.
        let whole = new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        for line in String::from_utf8_lossy(&new[..whole]).lines() {
            self.over |= self.asleep.add(line);
        }
        self.upto += whole as u64;
        self.at = at;
        if self.over {
            *self.asleep = Asleep::default();
        }
        true
    }
}

/// What a run waits for, as far as its journal was read: a long run is not
/// read from its first line again for each of the thousands of signals that
/// come to it.
#[derive(Default)]
struct Asleep {
    lines: usize,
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
    /// One more line: whether the run is over with it.
    fn add(&mut self, line: &str) -> bool {
        let i = self.lines;
        if i > 0 && !HEARD_OF.iter().any(|k| line.contains(k)) {
            return false;
        }
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        self.lines += 1;
        if i == 0 {
            self.since = began(std::slice::from_ref(&e));
        }
        self.ears.hear(&e, i);
        self.behind.add(&e);
        let kind = e["kind"].as_str().unwrap_or("").to_string();
        if kind == "signal.waiting" {
            self.waits.insert(i, e);
        }
        if kind.starts_with("signal.") || kind == "follow.done" {
            let open: HashSet<usize> = self.ears.open().collect();
            self.waits.retain(|i, _| open.contains(i));
        }
        matches!(kind.as_str(), "run.done" | "run.failed" | "run.cancelled")
    }

    fn hears(&self, s: &Signal) -> bool {
        s.at >= self.since
            && self.waits.values().any(|w| {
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
