//! The team's board: the figures every workflow of a program reads and moves.
//!
//! The engine does not choose where they live. The command line and the
//! server keep them in a file beside the journals; an application gives its
//! own; a single run with nothing given keeps them in memory.

use crate::parts::{self, Part};
use crate::rows::Rows;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

pub trait Board: Send + Sync {
    /// Every figure anyone has posted, as it stands now.
    fn read(&self) -> Result<Map<String, Value>, String>;
    /// Sets a figure, or adds to it, and gives what it is afterwards. `key`
    /// names the step that asks; `from` is what the figure is when nobody has
    /// posted it yet. The same key twice moves it once: a step played again
    /// after a crash does not count double.
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String>;
    /// What workflows keep between runs (`keep::Op`): one transaction on the
    /// section of the board that holds notes and carried work. A board that
    /// keeps nothing says so, and a program that keeps something cannot be
    /// played on it.
    fn keep(
        &self,
        _f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        Err("this board keeps nothing between runs".into())
    }
    /// The same, for a transaction that reads and changes some parts of the
    /// section and nothing else: `of` names them, given the section as it
    /// stands (`None`: all of it). A board that can hands `f` those parts
    /// alone; another may hand it everything.
    fn keep_at(
        &self,
        _of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.keep(f)
    }
    /// The same, where a look at what is kept may be enough: `glance` says
    /// what the transaction answers and the change it makes, if any
    /// (`parts::carry_out`), with nothing copied; or that it cannot tell.
    fn keep_by(
        &self,
        _glance: &dyn Fn(&Value, &Rows) -> Option<Glance>,
        of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.keep_at(of, f)
    }
    /// One kept operation, as `keep_by` carries it out.
    fn keep_op(&self, key: &str, op: &crate::keep::Op, now: u64) -> Result<Value, String> {
        let of = |doc: &Value| op.parts(key, doc);
        self.keep_by(&|doc, rows| op.glance(doc, rows, now), &of, &mut |doc| {
            crate::keep::apply(doc, key, op, now)
        })
    }
    /// What was erased is to be nowhere any more: a board that keeps its
    /// changes beside what it was writes the whole of it anew.
    fn settle(&self) -> Result<(), String> {
        Ok(())
    }
    /// The folder of this machine where the vectors of what this board holds
    /// are kept (`vectors.rs`). None for a board whose erasures another
    /// machine may make: it would not hear of them.
    fn vectors(&self) -> Option<PathBuf> {
        None
    }
    /// What is known of somebody's account at the service of a set
    /// (`accounts.rs`), without its tokens. None: nobody is signed in.
    fn account(&self, _set: &str, _whose: &str) -> Option<Value> {
        None
    }
    /// The folder of files it stands in, with the runs.
    fn folder(&self) -> Option<PathBuf> {
        None
    }
    /// Whether what an operation failed with is that the board could not be
    /// had or written (a full disk, a lock that stayed busy), and says nothing
    /// of the operation: asked again later, it may well be carried out.
    fn is_out_of_reach(&self, _why: &str) -> bool {
        false
    }
}

/// What a transaction answers, and the change it makes.
pub type Glance = (Value, Option<Value>);

/// Carries a kept operation out on a board.
pub fn kept(board: &dyn Board, key: &str, op: &crate::keep::Op, now: u64) -> Result<Value, String> {
    let out = board.keep_op(key, op, now)?;
    if op.erases(&out) {
        board.settle()?;
    }
    if op.is_news() {
        crate::bell::written();
    }
    if let (Some(memory), Some(dir)) = (op.forgets(&out), board.vectors()) {
        crate::vectors::forget(&dir, memory)?;
    }
    Ok(out)
}

fn moved(now: Option<&Value>, add: bool, value: &Value, from: &Value) -> Result<Value, String> {
    if !add {
        return Ok(value.clone());
    }
    let held = now.unwrap_or(from);
    let base = held
        .as_i64()
        .ok_or_else(|| format!("the figure holds {held}, which is not a number to add to"))?;
    let value = &Value::from(
        value
            .as_i64()
            .ok_or_else(|| format!("{value} is not a number to add"))?,
    );
    base.checked_add(value.as_i64().unwrap_or(0))
        .map(Value::from)
        .ok_or_else(|| "the figure is too large to add to".to_string())
}

/// A board that lives as long as the engine that holds it.
#[derive(Default)]
pub struct MemoryBoard(
    Mutex<(Map<String, Value>, HashSet<String>)>,
    Mutex<Value>,
    Mutex<Option<Signed>>,
);

/// In a test: who is signed in where (by set and person), and who is not.
/// Whoever it says nothing of is.
type Signed = HashMap<(String, String), bool>;

impl MemoryBoard {
    /// The board of a test: everybody is signed in wherever they are asked to,
    /// but for those it says are not.
    pub fn for_test(&self) {
        unpoisoned(&self.2).get_or_insert_with(Default::default);
    }

    /// `connect calendar for "u-7"`, `given calendar for "u-7" not connected`;
    /// `whose` is empty for `given calendar not connected`: nobody is.
    pub fn signs(&self, set: &str, whose: &str, is: bool) {
        let mut all = unpoisoned(&self.2);
        let all = all.get_or_insert_with(Default::default);
        let key = |whose: &str| (set.to_string(), whose.to_string());
        // Nobody is: not those named before either.
        if whose.is_empty() {
            all.retain(|(of, _), _| of != set);
        }
        all.insert(key(whose), is);
    }
}

impl Board for MemoryBoard {
    fn read(&self) -> Result<Map<String, Value>, String> {
        Ok(self.0.lock().unwrap().0.clone())
    }
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String> {
        let mut b = self.0.lock().unwrap();
        if !b.1.insert(key.to_string()) {
            return Ok(b.0.get(metric).cloned().unwrap_or_else(|| from.clone()));
        }
        let now = moved(b.0.get(metric), add, value, from)?;
        b.0.insert(metric.to_string(), now.clone());
        Ok(now)
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        f(&mut self.1.lock().unwrap())
    }
    fn keep_by(
        &self,
        glance: &dyn Fn(&Value, &Rows) -> Option<Glance>,
        _of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let mut kept = self.1.lock().unwrap();
        match glance(&kept, &Rows::of(&kept)) {
            Some((out, None)) => Ok(out),
            _ => f(&mut kept),
        }
    }
    fn account(&self, set: &str, whose: &str) -> Option<Value> {
        let all = unpoisoned(&self.2);
        let said = all.as_ref()?;
        let key = |whose: &str| (set.to_string(), whose.to_string());
        let said = said.get(&key(whose)).or_else(|| said.get(&key("")));
        let is = said.copied().unwrap_or(true);
        is.then(|| json!({"for": whose, "played": true}))
    }
}

/// A board in a JSON file, shared by every process that is given its path.
/// One writer at a time, by a lock file beside it.
///
/// A small board is one file, written whole at each change. One that has
/// grown (`WHOLE`) would cost more with every subject it holds, so it is
/// written another way: the file holds it as it was, `{"log": n, "board":
/// {...}}`, and `board.json.log` beside it holds each change since, one line
/// each. The log begins with the number of the file it goes with; once it is
/// as long as that file, both are written as one again, under the next
/// number. A process keeps the board it has read and reads only what was
/// added since.
pub struct FileBoard(pub PathBuf);

/// The longest a board is written whole at each change, in bytes.
const WHOLE: u64 = 256 * 1024;
/// The least a log holds before it is folded into its board.
const LOG_LEAST: u64 = 1024 * 1024;
/// How much of the boards it has read a process keeps, in bytes of files.
const HELD_MOST: u64 = 256 * 1024 * 1024;

/// `WHOLE`, or what LEASH_BOARD_WHOLE says: this project's own tests play
/// small boards the way large ones are with it.
fn whole_most() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("LEASH_BOARD_WHOLE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(WHOLE)
    })
}

/// What tells one file from the one that takes its place.
pub type Stamp = (u64, u64, Option<SystemTime>);

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let m = std::fs::metadata(path)?;
    #[cfg(unix)]
    let which = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let which = 0;
    Ok((which, m.len(), m.modified().ok()))
}

/// The file a large board's changes are in.
fn log_of(board: &Path) -> PathBuf {
    let mut p = board.as_os_str().to_owned();
    p.push(".log");
    p.into()
}

/// Something that differs once a board has changed, for one who looks at it
/// now and then.
pub type Moved = (Stamp, Option<Stamp>);

/// It, of the board in this file.
pub fn moved_at(board: &Path) -> Option<Moved> {
    Some((stamp(board).ok()?, stamp(&log_of(board)).ok()))
}

/// A board as a process holds it while it has the lock.
struct Held {
    doc: Value,
    /// Who waits for a lock and who holds one, of `doc`.
    rows: Rows,
    /// The number its log goes by; 0 for a board written whole.
    log: u64,
    file: Stamp,
    /// How much of the log is in `doc`.
    read: u64,
    /// When it was last asked for.
    used: Instant,
    /// The changes made to `doc` that the disk does not hold yet.
    made: Vec<Value>,
    /// Whether the log is to be folded into its board with them.
    fold: bool,
}

/// A board as this process last held it.
#[derive(Default)]
struct Place {
    /// The threads that wait for `state`: each of them is sure to have it.
    waiting: AtomicUsize,
    state: Mutex<State>,
    asked: Mutex<Asked>,
}

/// The kept operations that threads of this process ask for while one of them
/// has the board: that one carries them all out, in the order they came, and
/// each of the others is woken once, with its answer. (Were each to wait for
/// the board itself, it would be woken for what takes some microseconds, one
/// after the other: on a machine that has work to do, a wait of milliseconds
/// for each of thousands.)
#[derive(Default)]
struct Asked {
    jobs: VecDeque<Arc<Job>>,
    /// Whether one of them leads: it has the board, or is about to.
    led: bool,
}

struct Job {
    key: String,
    op: crate::keep::Op,
    now: u64,
    came: Instant,
    stands: Mutex<Stands>,
    bell: Condvar,
}

/// What became of a job: its answer, or the panic it ended with.
type Ending = std::thread::Result<Result<Value, String>>;

/// How a job stands.
enum Stands {
    Waits,
    /// It is the turn of the thread that asked for it to lead.
    Leads,
    Ended(Ending),
}

impl Job {
    fn end(&self, how: Ending) {
        *unpoisoned(&self.stands) = Stands::Ended(how);
        self.bell.notify_one();
    }
}

/// The lead: handed to the first of those that wait when it is let go of.
struct Lead<'p>(&'p Place);

impl Drop for Lead<'_> {
    fn drop(&mut self) {
        let mut asked = unpoisoned(&self.0.asked);
        match asked.jobs.front() {
            Some(next) => {
                *unpoisoned(&next.stands) = Stands::Leads;
                next.bell.notify_one();
            }
            None => asked.led = false,
        }
    }
}

#[derive(Default)]
struct State {
    held: Option<Held>,
    group: Option<Group>,
}

/// The transactions of threads that came while another had the board: each
/// is carried out on the board as it is held, in turn, and the last writes
/// what they changed, once for all of them. None of them returns before that
/// is done, and none does if it fails.
struct Group {
    /// The system's lock on the board, for all of them.
    lock: std::fs::File,
    began: Instant,
    done: Arc<Done>,
}

/// How a group ended: `None` while it goes on.
#[derive(Default)]
struct Done(Mutex<Option<Result<(), String>>>, Condvar);

impl Done {
    fn wait(&self) -> Result<(), String> {
        let going = |d: &mut Option<Result<(), String>>| d.is_none();
        let ended = self.1.wait_while(unpoisoned(&self.0), going);
        let ended = ended.unwrap_or_else(|e| e.into_inner());
        ended.clone().expect("it ended")
    }
}

/// How long a group goes on taking in others before it writes: other
/// processes wait for the board meanwhile.
const TOGETHER: Duration = Duration::from_millis(40);

/// The boards this process has read, by path. The lock of a place is also
/// what the threads of a process wait on, one behind the other, before the
/// one of them that has it asks for the file's.
static PLACES: Mutex<Option<HashMap<PathBuf, Arc<Place>>>> = Mutex::new(None);

fn unpoisoned<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Board for FileBoard {
    fn account(&self, set: &str, whose: &str) -> Option<Value> {
        crate::accounts::read(&self.folder()?, set, whose)
    }
    fn folder(&self) -> Option<PathBuf> {
        let beside = self.0.parent()?;
        Some(match beside.as_os_str().is_empty() {
            true => PathBuf::from("."),
            false => beside.to_path_buf(),
        })
    }
    fn read(&self) -> Result<Map<String, Value>, String> {
        // A board written whole is read as it stands, without a lock.
        if stamp(&self.0).map_or(0, |s| s.1) <= whole_most() {
            let held = self.load()?;
            if held.log == 0 {
                return Ok(held.doc["values"].as_object().cloned().unwrap_or_default());
            }
        }
        self.with(Instant::now(), |h| {
            Ok(h.doc["values"].as_object().cloned().unwrap_or_default())
        })
    }
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String> {
        self.with(Instant::now(), |h| {
            let was = h.doc["values"].get(metric);
            let applied = h.doc["applied"].as_array();
            if applied.into_iter().flatten().any(|k| k == key) {
                return Ok(was.cloned().unwrap_or_else(|| from.clone()));
            }
            let now = moved(was, add, value, from)?;
            h.change(json!({"values": {metric: now}, "applied": key}));
            Ok(now)
        })
        .inspect(|_| crate::bell::written())
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.keep_at(&|_| None, f)
    }
    fn keep_at(
        &self,
        of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.keep_by(&|_, _| None, of, f)
    }
    fn keep_by(
        &self,
        glance: &dyn Fn(&Value, &Rows) -> Option<Glance>,
        of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.with(Instant::now(), |h| h.keeps(glance, of, f))
    }
    fn keep_op(&self, key: &str, op: &crate::keep::Op, now: u64) -> Result<Value, String> {
        self.keep_with_others(key, op, now)
    }
    fn settle(&self) -> Result<(), String> {
        self.with(Instant::now(), |h| {
            h.fold |= h.log > 0 && (h.read > 0 || !h.made.is_empty());
            Ok(())
        })
    }
    fn vectors(&self) -> Option<PathBuf> {
        let mut p = self.0.as_os_str().to_owned();
        p.push(".vectors");
        Some(p.into())
    }
    fn is_out_of_reach(&self, why: &str) -> bool {
        // Said of its files (the board, its log, its lock) by their path; what
        // an operation is refused for begins with what it is about.
        why.starts_with(&*self.0.to_string_lossy())
    }
}

impl FileBoard {
    /// Carries out one transaction on the board as it stands now: one at a
    /// time in this process, then one at a time among all of them. Those
    /// that this process makes while the board is busy are written together
    /// (`Group`).
    ///
    /// `began` is when it was asked for: it is given up when the board could
    /// not be had for too long since.
    fn with<T>(
        &self,
        began: Instant,
        f: impl FnOnce(&mut Held) -> Result<T, String>,
    ) -> Result<T, String> {
        let (path, place) = self.place();
        place.waiting.fetch_add(1, Ordering::SeqCst);
        let mut state = unpoisoned(&place.state);
        place.waiting.fetch_sub(1, Ordering::SeqCst);
        let mut held = match state.group.is_some() {
            true => state.held.take().expect("a group holds its board"),
            false => {
                let last = state.held.take();
                let lock = self.lock(LOCK_WAIT.saturating_sub(began.elapsed()))?;
                state.group = Some(Group {
                    lock,
                    began: Instant::now(),
                    done: Arc::default(),
                });
                match self.current(last) {
                    Ok(held) => held,
                    Err(m) => {
                        state.group = None;
                        return Err(m);
                    }
                }
            }
        };
        // Others wait for what it leaves behind, even if it panics.
        let out = catch_unwind(AssertUnwindSafe(|| f(&mut held)));
        let group = state.group.as_ref().expect("begun above");
        let done = group.done.clone();
        let more = place.waiting.load(Ordering::SeqCst) > 0;
        if more && group.began.elapsed() < TOGETHER && out.is_ok() {
            // One of those that wait goes on from here. What this one was
            // told holds once the changes it stands on are on the disk.
            let sure = held.made.is_empty() && !held.fold;
            state.held = Some(held);
            drop(state);
            if !sure {
                done.wait()?;
            }
        } else {
            let written = self.write(&mut held);
            let group = state.group.take().expect("begun above");
            let _ = group.lock.unlock();
            *unpoisoned(&done.0) = Some(written.clone());
            done.1.notify_all();
            // A small board costs nothing to read again, and may be edited.
            // One whose change failed half way is read again from the disk.
            let keep = written.is_ok() && out.is_ok();
            let keep = keep && (held.log > 0 || held.file.1 > whole_most());
            let size = held.file.1 + held.read;
            state.held = keep.then_some(held);
            drop(state);
            if keep {
                make_room(&path, size);
            }
            if out.is_ok() {
                written?;
            }
        }
        out.unwrap_or_else(|panic| resume_unwind(panic))
    }

    /// What this process has of the board, and by which path.
    fn place(&self) -> (PathBuf, Arc<Place>) {
        let path = std::path::absolute(&self.0).unwrap_or_else(|_| self.0.clone());
        let mut places = unpoisoned(&PLACES);
        let places = places.get_or_insert_with(HashMap::new);
        let place = places.entry(path.clone()).or_default().clone();
        (path, place)
    }

    /// Carries out a kept operation: with those that others of this process
    /// ask for meanwhile, or by one of them (`Asked`).
    fn keep_with_others(&self, key: &str, op: &crate::keep::Op, now: u64) -> Result<Value, String> {
        let (_, place) = self.place();
        let job = Arc::new(Job {
            key: key.to_string(),
            op: op.clone(),
            now,
            came: Instant::now(),
            stands: Mutex::new(Stands::Waits),
            bell: Condvar::new(),
        });
        {
            let mut asked = unpoisoned(&place.asked);
            asked.jobs.push_back(job.clone());
            if !std::mem::replace(&mut asked.led, true) {
                *unpoisoned(&job.stands) = Stands::Leads;
            }
        }
        loop {
            let waits = |s: &mut Stands| matches!(s, Stands::Waits);
            let stands = job.bell.wait_while(unpoisoned(&job.stands), waits);
            let mut stands = stands.unwrap_or_else(|e| e.into_inner());
            match std::mem::replace(&mut *stands, Stands::Waits) {
                Stands::Ended(Ok(out)) => return out,
                Stands::Ended(Err(panic)) => resume_unwind(panic),
                Stands::Waits | Stands::Leads => drop(stands),
            }
            self.lead(&place, &job);
        }
    }

    /// Carries out what is asked for, the leader's own among it, and tells
    /// each how it ended once it is on the disk.
    fn lead(&self, place: &Arc<Place>, own: &Arc<Job>) {
        let _lead = Lead(place);
        let mut ended: Vec<(Arc<Job>, Ending)> = vec![];
        let mut had = false;
        let all = AssertUnwindSafe(|| {
            self.with(own.came, |h| {
                let began = Instant::now();
                // One round at least, however long this thread was kept from
                // going on: its own is in the first.
                loop {
                    let next = std::mem::take(&mut unpoisoned(&place.asked).jobs);
                    if next.is_empty() {
                        break;
                    }
                    for job in next {
                        let out = catch_unwind(AssertUnwindSafe(|| h.carries_out(&job)));
                        had = true;
                        // What stands on nothing that is still to be written
                        // is told at once.
                        match h.made.is_empty() && !h.fold {
                            true => job.end(out),
                            false => ended.push((job, out)),
                        }
                    }
                    if began.elapsed() >= TOGETHER {
                        break;
                    }
                }
                Ok(())
            })
        });
        let written = catch_unwind(all).unwrap_or_else(|panic| {
            // Whoever began it hears of it; the others that it is not known.
            let at = ended.iter().position(|(job, _)| Arc::ptr_eq(job, own));
            match at {
                Some(at) => ended.swap_remove(at).0.end(Err(panic)),
                None => drop(panic),
            }
            Err(format!("{}: the write of it broke off", self.0.display()))
        });
        if !had {
            // The board was not to be had: the others go on trying.
            unpoisoned(&place.asked)
                .jobs
                .retain(|job| !Arc::ptr_eq(job, own));
            let why = || format!("{}: the change was not carried out", self.0.display());
            own.end(Ok(Err(written.err().unwrap_or_else(why))));
            return;
        }
        for (job, out) in ended {
            job.end(match &written {
                Err(m) if matches!(out, Ok(Ok(_))) => Ok(Err(m.clone())),
                _ => out,
            });
        }
    }

    /// The board as it stands: what this process holds of it with what was
    /// added since, or read anew.
    fn current(&self, last: Option<Held>) -> Result<Held, String> {
        let mut held = match last {
            Some(h) if stamp(&self.0).is_ok_and(|s| s == h.file) => h,
            _ => self.load()?,
        };
        held.used = Instant::now();
        if held.log > 0 && !self.catch_up(&mut held)? {
            // The log is shorter than what was read of it: another's.
            held = self.load()?;
            self.catch_up(&mut held)?;
        }
        Ok(held)
    }

    /// The board's file, without its log.
    fn load(&self) -> Result<Held, String> {
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", self.0.display());
        // Before it is read: a file put in its place since is seen as another.
        let file = stamp(&self.0).unwrap_or_default();
        let empty = || json!({"values": {}, "applied": []});
        let mut doc: Value = match std::fs::read_to_string(&self.0) {
            Ok(t) if !t.trim().is_empty() => serde_json::from_str(&t).map_err(|e| said(&e))?,
            Ok(_) => empty(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => empty(),
            Err(e) => return Err(said(&e)),
        };
        let log = doc["log"].as_u64().unwrap_or(0);
        if log > 0 {
            doc = doc["board"].take();
        }
        // Anyone can put a file there: one that is not a board is refused,
        // not walked into.
        if !doc["values"].is_object() || !doc["applied"].is_array() {
            return Err(said(&"not a board (it should hold `values` and `applied`)"));
        }
        Ok(Held {
            rows: Rows::of(&doc["kept"]),
            doc,
            log,
            file,
            read: 0,
            used: Instant::now(),
            made: vec![],
            fold: false,
        })
    }

    /// Reads what was added to the log since. A last line that is not whole
    /// is a change that never returned, of a writer that died: it is not
    /// there. False for a log that has less than was read of it.
    fn catch_up(&self, held: &mut Held) -> Result<bool, String> {
        let path = log_of(&self.0);
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let mut file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(held.read == 0),
            Err(e) => return Err(said(&e)),
        };
        let long = file.metadata().map_err(|e| said(&e))?.len();
        if long <= held.read {
            return Ok(long == held.read);
        }
        file.seek(SeekFrom::Start(held.read))
            .map_err(|e| said(&e))?;
        let mut added = vec![];
        file.read_to_end(&mut added).map_err(|e| said(&e))?;
        let mut from = 0;
        while let Some(n) = added[from..].iter().position(|b| *b == b'\n') {
            let line = &added[from..from + n];
            let first = held.read == 0;
            match serde_json::from_slice::<Value>(line) {
                // The first says which file it goes with. One left by a
                // writer that died as it folded it is of the file before.
                Ok(v) if first && v["log"].as_u64() != Some(held.log) => return Ok(true),
                Ok(_) if first => {}
                Ok(v) => parts::carry_out(&mut held.doc, &mut held.rows, &v),
                Err(_) if from + n + 1 == added.len() => break,
                Err(e) => {
                    return Err(said(&format!(
                        "damaged after {} bytes ({e}): what follows cannot be read",
                        held.read
                    )))
                }
            }
            from += n + 1;
            held.read += n as u64 + 1;
        }
        Ok(true)
    }

    /// Puts the changes made to the board as it is held on the disk.
    fn write(&self, held: &mut Held) -> Result<(), String> {
        let made = std::mem::take(&mut held.made);
        let fold = std::mem::take(&mut held.fold);
        if made.is_empty() && !fold {
            return Ok(());
        }
        if held.log == 0 || fold {
            return self.store(held, held.log);
        }
        let path = log_of(&self.0);
        let mut lines = String::new();
        if held.read == 0 {
            lines = format!("{}\n", json!({"log": held.log}));
        }
        for change in &made {
            lines += &format!("{change}\n");
        }
        let written = (|| {
            let mut file = crate::private::options()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)?;
            // Whatever is past what was read is a change that never was.
            file.set_len(held.read)?;
            file.seek(SeekFrom::Start(held.read))?;
            let done = file
                .write_all(lines.as_bytes())
                .and_then(|()| file.sync_all());
            if done.is_err() {
                let _ = file.set_len(held.read);
            }
            done?;
            match held.read {
                // A new file, whose name is to stay too.
                0 => crate::durable::sync_dir(path.parent().unwrap_or(Path::new("."))),
                _ => Ok(()),
            }
        })();
        written.map_err(|e| format!("{}: {e}", path.display()))?;
        held.read += lines.len() as u64;
        if held.read > held.file.1.max(LOG_LEAST.min(whole_most().max(1) * 4)) {
            // The change is made: a log that could not be folded is tried
            // again at the next one, and said.
            if let Err(m) = self.store(held, held.log) {
                eprintln!("leash: {m} (the change is kept in {})", path.display());
            }
        }
        Ok(())
    }

    /// Written whole to a file of its own, flushed, then moved into place and
    /// the folder flushed (`durable::replace`): a reader never sees half, and
    /// a post that returned is on the disk, through a crash or a power cut.
    fn store(&self, held: &mut Held, log: u64) -> Result<(), String> {
        let mut text = held.doc.to_string();
        // Back to one file only once it is well below: not to and fro.
        let most = if log > 0 {
            whole_most() / 2
        } else {
            whole_most()
        };
        // A number no other file of this board has had, before a crash too.
        let log = match text.len() as u64 > most {
            true => (log + 1).max(crate::inbox::now_ms()),
            false => 0,
        };
        if log > 0 {
            text = format!("{{\"log\":{log},\"board\":{text}}}");
        }
        crate::durable::replace(&self.0, text.as_bytes())
            .map_err(|e| format!("{}: {e}", self.0.display()))?;
        // What was there of the file before goes with no board now. One that
        // cannot be removed is seen to be of another by its number.
        let _ = std::fs::remove_file(log_of(&self.0));
        held.log = log;
        held.read = 0;
        held.file = stamp(&self.0).map_err(|e| format!("{}: {e}", self.0.display()))?;
        Ok(())
    }

    /// One writer at a time, by the system's own lock on `board.json.lock`
    /// beside the board (`durable::hold`). (It used to be `board.lock`, a
    /// file made and removed, taken from its holder after 20 seconds, which
    /// let a slow writer and the one that took it write at once. The new
    /// lock has another name so that an older process, which still removes
    /// `board.lock`, cannot take the lock from under two newer ones; it does
    /// not wait for them either, which is why they are upgraded together.)
    fn lock(&self, wait: Duration) -> Result<std::fs::File, String> {
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        crate::durable::hold(Path::new(&lock), wait, &format!("{}", self.0.display()))
    }
}

impl Held {
    /// One transaction on what is kept, as `Board::keep_by` says it.
    fn keeps(
        &mut self,
        glance: &dyn Fn(&Value, &Rows) -> Option<Glance>,
        of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let kept = &self.doc["kept"];
        let (out, change) = match glance(kept, &self.rows) {
            Some(said) => said,
            None => {
                let before = match of(kept) {
                    Some(parts) => parts::taken(kept, &parts),
                    None => kept.clone(),
                };
                let mut after = before.clone();
                let out = f(&mut after)?;
                // What only asks writes nothing.
                (out, parts::change(&before, &after))
            }
        };
        #[cfg(debug_assertions)]
        let should = {
            let mut all = kept.clone();
            let said = f(&mut all);
            assert_eq!(
                said.as_ref(),
                Ok(&out),
                "a change of the board read more than the parts it named"
            );
            all
        };
        if let Some(change) = change {
            self.change(change);
        }
        #[cfg(debug_assertions)]
        if !should.is_null() {
            assert!(
                parts::same(&should, &self.doc["kept"]),
                "a change of the board wrote more than the parts it named:\n{should}\n{}",
                self.doc["kept"]
            );
        }
        Ok(out)
    }

    /// One kept operation.
    fn carries_out(&mut self, job: &Job) -> Result<Value, String> {
        let (key, op, now) = (&job.key, &job.op, job.now);
        let of = |doc: &Value| op.parts(key, doc);
        self.keeps(&|doc, rows| op.glance(doc, rows, now), &of, &mut |doc| {
            crate::keep::apply(doc, key, op, now)
        })
    }

    /// Makes one change in the board as it is held.
    fn change(&mut self, change: Value) {
        parts::carry_out(&mut self.doc, &mut self.rows, &change);
        #[cfg(debug_assertions)]
        assert!(self.rows.right(&self.doc["kept"]), "of {change}");
        self.made.push(change);
    }
}

/// Lets go of the boards used longest ago, once they come to more than
/// `HELD_MOST` together with this one: they are read again when asked for.
fn make_room(path: &Path, size: u64) {
    let mut places = unpoisoned(&PLACES);
    let Some(all) = places.as_mut() else { return };
    let mut others: Vec<(Instant, u64, PathBuf)> = all
        .iter()
        .filter(|(p, _)| p.as_path() != path)
        // One that is being used now is left alone.
        .filter_map(|(p, place)| {
            let state = place.state.try_lock().ok()?;
            let h = state.held.as_ref().filter(|_| state.group.is_none())?;
            Some((h.used, h.file.1 + h.read, p.clone()))
        })
        .collect();
    let mut sum = size + others.iter().map(|o| o.1).sum::<u64>();
    others.sort();
    for (_, size, p) in others {
        if sum <= HELD_MOST {
            break;
        }
        all.remove(&p);
        sum -= size;
    }
}

/// How long a writer waits for the board before it says so: it never takes
/// the lock from its holder.
const LOCK_WAIT: Duration = Duration::from_secs(30);

/// The name under which a day's spending in a currency is kept on the board.
/// Not a metric: no program can declare or post a name that starts with `$`.
pub fn spent_key(currency: &str) -> String {
    format!(
        "$spent:{currency}:{}",
        chrono::Utc::now().format("%Y-%m-%d")
    )
}
