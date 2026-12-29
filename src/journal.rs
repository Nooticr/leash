//! The journal is the run. Every state change is one appended line; the live
//! view, the history, the audit and the resume after a crash or a human pause
//! all read these same lines, so they cannot disagree with each other.

use crate::expr::short;
use crate::people::{Person, Told};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A tool call a person was asked about, under the policy.
#[derive(Debug, Clone)]
pub struct Approval {
    pub id: String,
    pub tool: String,
    pub args: Value,
    pub answer: Option<String>,
    /// Why, in the words of whoever said no.
    pub why: Option<String>,
    /// The policy says `refused skip`: a no is told to the agent, whose task
    /// goes on.
    pub goes_on: bool,
    pub timed_out: bool,
    /// When the question was put, in milliseconds since 1970.
    pub at: u64,
    /// How long the question may wait, as the line that asked it said:
    /// `Some(None)` is no limit. `None`: asked before the journal held it.
    pub limit: Option<Option<u64>>,
    /// Which of the run's events asked for it.
    pub nth: usize,
}

/// Why a person said no, when they said: the words given with a `reject`
/// (beside the setting it made, where it was a no for good).
pub fn why_not(answer: &Value) -> Option<&str> {
    let given = &answer["value"];
    (answer["answer"] == "reject")
        .then(|| given.as_str().or(given["reason"].as_str()).map(str::trim))
        .flatten()
        .filter(|w| !w.is_empty())
}

/// Whether a value given to a question can be its answer, as far as the
/// question itself says what it takes: one of its texts, or a plain type.
/// The person hears it at once, and not from a question that is asked again.
pub(crate) fn fits_question(context: &Value, given: &Value) -> Result<(), String> {
    let wants = context["wants"].as_str().unwrap_or("");
    let (plain, optional) = match wants.strip_suffix('?') {
        Some(t) => (t, true),
        None => (wants, false),
    };
    if given.is_null() && optional {
        return Ok(());
    }
    if given.is_null() && !wants.is_empty() {
        return Err(format!(
            "the question wants {wants}, and was given nothing: one that may be answered with nothing asks for `{wants}?`"
        ));
    }
    let said = crate::expr::short(given, 60);
    if let Some(options) = context["options"].as_array() {
        if options.contains(given) {
            return Ok(());
        }
        return Err(format!(
            "{said} is not one of the answers to choose from: {}",
            list(&context["options"])
        ));
    }
    let fits = match plain {
        "Text" => given.is_string(),
        "Bool" => given.is_boolean(),
        "Int" => given.as_i64().is_some() || given.as_f64().is_some_and(|n| n.fract() == 0.0),
        "Number" => given.is_number(),
        _ => true,
    };
    match fits {
        true => Ok(()),
        // A text is shown as one: "3" is not the number 3.
        false if given.is_string() => Err(format!(
            "the question wants {wants}, and was given the text \"{said}\""
        )),
        false => Err(format!("the question wants {wants}, and was given {said}")),
    }
}

/// An answer to a question that came with a `draft`: with nothing said it is
/// the draft, and of a record, what is left out stays as it is there. What
/// somebody wrote of the answer so far (`ask.drafted`) stands over the draft.
/// None where the answer is what was given, or the question had no draft.
/// `was`: the question with its keys in their places (`as_it_was`), where
/// what is shown has their names. A name that is no field of the record is
/// refused: its value would be left out, and nobody told.
pub(crate) fn on_the_draft(
    asked: &Value,
    was: &Value,
    given: Option<&Value>,
) -> Result<Option<Value>, String> {
    let context = &asked["context"];
    let (shown, draft) = (&context["draft"], &was["context"]["draft"]);
    if draft.is_null() {
        return Ok(None);
    }
    let names = context["in_parts"].as_array();
    let names: Option<Vec<&str>> = names.map(|n| n.iter().filter_map(Value::as_str).collect());
    let over = |all: &Value, v: &Value| -> Result<Value, String> {
        // A record may be written as the text of one.
        let read = (v.as_str().filter(|_| names.is_some()))
            .and_then(|t| serde_json::from_str::<Value>(t).ok());
        let v = read.as_ref().unwrap_or(v);
        laid_over(all, v, (shown, draft), names.as_deref(), "")
    };
    let so_far = &was["draft"]["value"];
    let stands = match so_far.is_null() {
        true => draft.clone(),
        // (Half an answer is of any shape: what is no part of one is left.)
        false => (over(draft, so_far).ok())
            .filter(|v| names.is_none() || v.is_object())
            .unwrap_or_else(|| draft.clone()),
    };
    // (`null` is an answer where there may be none.)
    match given.filter(|v| !v.is_null() || context["optional"] == true) {
        Some(v) => over(&stands, v).map(Some),
        None => Ok(Some(stands)),
    }
}

/// What was given, laid over what stands there: a record field by field, and
/// one that is a field of it too. `names`: those of the fields, one of a
/// record inside as `address.zip`; `at`: the record this is (`address.`), all
/// of it where it is empty. Sent back as it was shown, it is what it was.
fn laid_over(
    all: &Value,
    v: &Value,
    (shown, draft): (&Value, &Value),
    names: Option<&[&str]>,
    at: &str,
) -> Result<Value, String> {
    if v == shown {
        return Ok(draft.clone());
    }
    let (Some(all), Some(of), Some(names)) = (all.as_object(), v.as_object(), names) else {
        return Ok(v.clone());
    };
    let its = || names.iter().filter_map(|n| n.strip_prefix(at));
    if its().next().is_none() {
        return Ok(v.clone());
    }
    if let Some(k) = of.keys().find(|k| !its().any(|n| n == **k)) {
        let whose = match at.strip_suffix('.') {
            Some(record) => format!("`{record}`"),
            None => "the answer".into(),
        };
        let has: Vec<&str> = its().filter(|n| !n.contains('.')).collect();
        return Err(format!(
            "`{k}` is no field of {whose}, which has {}",
            has.join(", ")
        ));
    }
    let mut all = all.clone();
    for (k, one) in of {
        let was = all.get(k).unwrap_or(&Value::Null);
        let of = (&shown[k], &draft[k]);
        let one = laid_over(was, one, of, Some(names), &format!("{at}{k}."))?;
        all.insert(k.clone(), one);
    }
    Ok(Value::Object(all))
}

/// Of an answer that was laid over a draft and read as its type, what was
/// given: `of`, as it was written.
pub(crate) fn only_given(all: &mut Value, of: &Value, draft: &Value, names: &Value, at: &str) {
    let inside = |at: &str| {
        let mut names = names.as_array().into_iter().flatten();
        names.any(|n| n.as_str().is_some_and(|n| n.starts_with(at)))
    };
    if let (Value::Object(all), Some(of), true, true) =
        (all, of.as_object(), draft.is_object(), inside(at))
    {
        all.retain(|k, _| of.contains_key(k));
        for (k, one) in all.iter_mut() {
            only_given(one, &of[k], &draft[k], names, &format!("{at}{k}."));
        }
    }
}

/// What a journal holds, or another file the engine keeps line by line. A
/// crash that cut a line short may have cut a letter in two: such a file is
/// read all the same, and only that line of it is no event.
pub fn text(path: impl AsRef<std::path::Path>) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

/// The same, where there may be no such file. One that is there and cannot be
/// read is an error, never a file with nothing in it.
pub(crate) fn text_if_any(path: impl AsRef<std::path::Path>) -> Result<Option<String>, String> {
    let path = path.as_ref();
    match text(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// How much of a file is whole lines: half a one is what a crash left, or
/// what somebody is writing at this moment. In bytes, which are not always
/// as many once it is read as text.
fn whole_lines(bytes: &[u8]) -> usize {
    bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}

/// Whether the run kept here has begun: its first line is written, whole. A
/// journal is made empty for a run that is about to, and where the power went
/// it may hold half of that line, or nothing but zeros where it was to be.
/// (One that cannot be read is not known to be new.)
pub fn begun(path: impl AsRef<std::path::Path>) -> bool {
    use std::io::Read;
    let path = path.as_ref();
    if !std::fs::metadata(path).is_ok_and(|m| m.len() > 0) {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return true;
    };
    let (mut some, mut first) = ([0u8; 4096], true);
    loop {
        match file.read(&mut some) {
            Ok(0) => return false,
            Ok(n) if first && some[0] != b'{' && !some[..n].contains(&b'{') => return false,
            Ok(n) if some[..n].contains(&b'\n') => return true,
            Ok(_) => first = false,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return true,
        }
    }
}

/// Whether a line's value is an event, and not something else that happens to
/// be JSON.
pub(crate) fn is_event(v: &Value) -> bool {
    v.is_object() && v["kind"].is_string()
}

/// The kinds that say a run is over.
const ENDS: [&str; 3] = ["run.done", "run.failed", "run.cancelled"];

/// How a run stands, as far as whether it goes on is concerned.
pub struct Ending {
    /// The last event that says the run is over, if one does.
    pub over: Option<Value>,
    /// The moment of its last event.
    pub last_at: u64,
}

/// What `Journal::over` and `Journal::last_at` say of the run at `path`, from
/// its last lines: whether a run lives is asked at each signal sent to it,
/// and one told of thousands of things has a long journal.
pub fn ending(path: &std::path::Path) -> std::io::Result<Ending> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let complete = text.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let event = |line: &str| serde_json::from_str::<Value>(line).ok().filter(is_event);
    // Only a line that has one of the words is read as JSON.
    let may_end = |line: &str| {
        line.match_indices("\"run.").any(|(i, _)| {
            ENDS.iter()
                .any(|k| line[i + 1..].starts_with(k) && line[i + 1 + k.len()..].starts_with('"'))
        })
    };
    let lines = || text[..complete].lines().rev();
    Ok(Ending {
        over: lines()
            .filter(|l| may_end(l))
            .filter_map(event)
            .find(|e| ENDS.iter().any(|k| e["kind"] == *k)),
        last_at: lines()
            .find_map(event)
            .and_then(|e| e["ts"].as_u64())
            .unwrap_or(0),
    })
}

/// Where the chain of a journal stands: the file read up to `pos`, the hash
/// of the last line that has one, and the lines before the first that has.
#[derive(Default)]
struct Tail {
    pos: u64,
    prev: Option<String>,
    legacy: crate::chain::Legacy,
    /// The events other processes wrote since this one opened the file, not
    /// looked at yet (`Journal::catch_up`).
    others: Vec<Value>,
}

impl Tail {
    /// Takes in the complete lines of `text`: each event's hash is what the
    /// next line follows.
    fn read(&mut self, text: &str) {
        for line in text.lines() {
            if serde_json::from_str::<Value>(line).is_ok_and(|e| is_event(&e)) {
                self.follow(line);
            }
        }
    }

    /// One more line, known to be an event.
    fn follow(&mut self, line: &str) {
        match crate::chain::hash_of(line) {
            Some(h) => self.prev = Some(h),
            None if self.prev.is_none() => self.legacy.add(line),
            None => {}
        }
    }

    /// Reads what the file holds past where this process left off. Returns
    /// whether it ends on half a line, which a crash left.
    fn catch_up(&mut self, f: &std::fs::File) -> Result<bool, String> {
        use std::io::{Read, Seek};
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        if len <= self.pos {
            return Ok(false);
        }
        let mut chunk = vec![];
        let mut r = f;
        r.seek(std::io::SeekFrom::Start(self.pos))
            .map_err(|e| e.to_string())?;
        r.read_to_end(&mut chunk).map_err(|e| e.to_string())?;
        let complete = whole_lines(&chunk);
        let text = String::from_utf8_lossy(&chunk[..complete]);
        self.read(&text);
        self.others.extend(
            text.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter(|e| e["kind"].is_string()),
        );
        self.pos += complete as u64;
        Ok(complete < chunk.len())
    }
}

/// The mark that one process is playing a run: a file beside the journal,
/// holding that process's number, its machine's name and when it began, taken
/// away when it stops. Its date is renewed each time the run writes.
struct Held(std::path::PathBuf);

impl Held {
    fn beat(&self) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&self.0) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // The file first: one of ours that is not listed is anybody's to
        // clear, and what comes after it has a mark of its own.
        let _ = std::fs::remove_file(&self.0);
        let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = ours.iter().position(|p| *p == self.0) {
            ours.swap_remove(i);
        }
    }
}

/// How long a mark that says nobody's name may be just made: it is written a
/// moment after it is there.
const YOUNG: Duration = Duration::from_secs(2);

/// The file at `path` made as this process's mark, where there is none.
fn mark(path: &Path) -> std::io::Result<Option<Held>> {
    let new = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path);
    match new {
        Ok(mut f) => {
            let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
            ours.push(path.to_path_buf());
            drop(ours);
            let held = Held(path.to_path_buf());
            let (pid, host, began) = here();
            // One that does not say whose it is would be cleared by another
            // while this process still plays: rather none.
            f.write_all(format!("{pid}\n{host}\n{began}\n").as_bytes())?;
            Ok(Some(held))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        // (What is being removed there is neither there nor gone.)
        Err(e) if cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied => Ok(None),
        Err(e) => Err(e),
    }
}

/// Clears the mark at `path` where whoever made it is gone, killed before it
/// could: at once where it says who, and after `most` where it does not. Of
/// those who see that, one clears it, under the system's lock on that very
/// file; the next finds another there, or none.
fn clear_left(path: &Path, most: Duration) {
    let left = || {
        let text = std::fs::read_to_string(path).ok()?;
        let named = text
            .lines()
            .next()
            .is_some_and(|l| l.parse::<u32>().is_ok());
        let gone = match named {
            true => held_by_another(path).is_none(),
            false => (std::fs::metadata(path).and_then(|m| m.modified()).ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > most),
        };
        gone.then_some(text)
    };
    let Some(before) = left() else { return };
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    if file.lock().is_ok() && left().is_some_and(|now| now == before) {
        let _ = std::fs::remove_file(path);
    }
}

/// The turn to add a line to a run from outside its player: an answer, or
/// the cut `play` makes of a half-written last line. One at a time, so an
/// answer is never written into what is being cut off.
pub struct Turn(#[allow(dead_code)] Held);

pub fn take_turn(journal: &str) -> Result<Turn, String> {
    let turn = PathBuf::from(format!("{journal}.answering"));
    let began = Instant::now();
    loop {
        match mark(&turn) {
            Ok(Some(held)) => return Ok(Turn(held)),
            // Held for a few milliseconds at most.
            Ok(None) if began.elapsed() > Duration::from_secs(15) => {
                return Err(format!("{journal}: someone else is answering; try again"));
            }
            Ok(None) => {
                clear_left(&turn, Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(10));
            }
            // The folder is not there: neither is the run.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !Path::new(journal).exists() => {
                return Err(format!("{journal}: no such run"))
            }
            Err(e) => return Err(format!("{}: {e}", turn.display())),
        }
    }
}

use crate::alive::machine;

/// The marks this very process holds: its own number in a mark it does not
/// hold is someone else's (another machine sharing the directory, where
/// process numbers repeat), or what an earlier process left.
static OURS: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Renews the date of every mark this process holds. A run that waits a long
/// time on one call (a model, a tool) writes nothing meanwhile, and a mark
/// that old would look abandoned to a process of another machine sharing the
/// folder: a server calls this every minute.
pub fn beat_marks() {
    let held: Vec<std::path::PathBuf> = OURS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for mark in held {
        let h = Held(mark);
        h.beat();
        // `Held` takes its mark away when dropped: this one is not ours to drop.
        std::mem::forget(h);
    }
}

/// How long what a process of another machine has in hand is left to it: its
/// marks are renewed every minute while it lives.
pub(crate) const ABANDONED: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Whether the mark at `path` is held by a process still playing.
fn held_by_another(path: &std::path::Path) -> Option<String> {
    let text = match text_if_any(path) {
        Ok(text) => text?,
        // It is there, and whose it is cannot be read: somebody's.
        Err(m) => return Some(format!("a process that cannot be told ({m})")),
    };
    let mut lines = text.lines();
    let pid = lines.next()?.trim().parse::<u32>().ok()?;
    let host = lines.next().unwrap_or("").trim();
    // (One of an earlier version does not say when it began.)
    there(pid, host, lines.next().unwrap_or("").trim(), path)
}

/// Who took what a file of the folder is about in hand: this process, by its
/// number, its machine, and when it began (`alive`).
pub(crate) fn here() -> (u32, String, String) {
    static BEGAN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let pid = std::process::id();
    let began = BEGAN.get_or_init(|| crate::alive::since(pid).unwrap_or_default());
    (pid, machine(), began.clone())
}

/// The process `pid` of `host` that began then, where it is still there and
/// has in hand what the file at `path` is about. Of its own files a process
/// knows better.
pub(crate) fn there(pid: u32, host: &str, began: &str, path: &std::path::Path) -> Option<String> {
    let who = format!(
        "process {pid}{}",
        if host.is_empty() {
            String::new()
        } else {
            format!(" on {host}")
        }
    );
    if host != machine() {
        // Another machine: its processes cannot be seen from here. The mark
        // counts while it is fresh; a run writes at least every few minutes.
        let fresh = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < ABANDONED);
        return fresh.then_some(who);
    }
    if pid == std::process::id() {
        return OURS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p == path)
            .then_some(who);
    }
    crate::alive::is(pid, began).then_some(who)
}

/// Whether whoever played this run last was cut off: its mark is still there,
/// and it is gone. One that parks a run takes its mark away.
pub(crate) fn cut_off(journal: &str) -> bool {
    let mark = std::path::PathBuf::from(format!("{journal}.playing"));
    mark.exists() && held_by_another(&mark).is_none()
}

/// Who is playing the run in this journal right now, if anyone.
pub fn playing(journal: &str) -> Option<String> {
    held_by_another(std::path::Path::new(&format!("{journal}.playing")))
}

/// Whether `held` says a run is still being played, once whoever plays one
/// that has ended, or waits, has had the moment it takes to let it go: its
/// journal says how it stands before the mark is taken away, and a caller who
/// reads "done" is not told that it is being played.
pub(crate) fn still<T>(journal: &str, held: impl Fn() -> Option<T>) -> Option<T> {
    let began = std::time::Instant::now();
    loop {
        let who = held()?;
        let state = crate::status(journal).map(|s| s["state"].clone());
        let goes_on = state.map_or(true, |s| {
            s == "running" || s == "retrying" || s == "starting"
        });
        if goes_on || began.elapsed() > std::time::Duration::from_secs(2) {
            return Some(who);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A journal let go keeps its head beside it: the last line this process
/// wrote, which a journal cut back later no longer has. One that cannot be
/// kept is said, and the run is not failed for it.
impl Drop for Journal {
    fn drop(&mut self) {
        if self.wrote.is_none() {
            return;
        }
        // Whoever is told how it went may go by it.
        if let Err(e) = self.settle() {
            eprintln!("leash: {e}");
        }
        if let (Some(h), Some(path)) = (self.wrote.take(), self.path.as_deref()) {
            if let Err(e) = crate::chain::keep_head(path, &h, self.signer.as_ref()) {
                eprintln!("leash: the head of {path} was not kept: {e}");
            }
        }
    }
}

/// A tool that said it is not connected.
#[derive(Default)]
struct Broken {
    said: String,
    /// Until when it is left alone (none: for the run, as earlier engines
    /// had it), and how many times in a row it was found so.
    until: Option<u64>,
    times: u32,
}

pub struct Journal {
    /// The process that plays it ends at one of its lines: see `crash.rs`.
    pub(crate) crash: Option<std::sync::Arc<crate::crash::Crash>>,
    /// The moment it is, on the clock of a test; that of the machine without.
    pub moment: Option<u64>,
    /// The hash of the last line this process wrote: kept beside the file
    /// (`chain::keep_head`) when it lets the journal go.
    wrote: Option<String>,
    /// Held while this process plays the run; see `play`.
    held: Option<Held>,
    /// Lines that are not events: what a crash cut. More than a crash or
    /// two would explain means the file was damaged some other way.
    pub unread: usize,
    /// The file ends on half a line, left by a crash: the next line written
    /// starts on a line of its own.
    ragged: bool,
    out: Option<std::sync::Arc<std::fs::File>>,
    /// How much of it is sure to be on the disk.
    firm: std::sync::Arc<crate::on_disk::Firm>,
    pub(crate) path: Option<String>,
    /// How far the file has been read, and the hash the next line follows
    /// (see `chain.rs`).
    tail: Tail,
    /// The key that signs each line, and how the journal says it is signed.
    signer: Option<crate::chain::Signer>,
    declared: Option<(String, String)>,
    pub plan: String,
    seq: u64,
    /// Where each event sits, by its key. A resumed run walks the same plan
    /// from the top, and this is what stops it writing a step twice.
    by_key: HashMap<String, usize>,
    ord: HashMap<String, u32>,
    done: HashMap<String, Value>,
    failed: HashMap<String, u32>,
    /// Attempts begun, and attempts a dead process left unfinished.
    started: HashMap<String, u32>,
    interrupted: HashMap<String, u32>,
    /// Attempts that waited on a person and went on, the same attempt,
    /// once the answer was in.
    resumed: HashMap<String, u32>,
    handed: HashMap<String, u32>,
    /// Set when a line could not be written, or a file the run shares with
    /// others: a run must not go on unrecorded. Nothing more is written from
    /// then on, so what is on record is what had been done, with no gap.
    pub broken: Option<String>,
    /// It is played by threads that end where this happens (`lane`).
    pub(crate) leaves: bool,
    cost: HashMap<String, i64>,
    /// Time spent in model turns and tool calls, per task.
    ms: HashMap<String, i64>,
    /// As they are written: the keys are put back as one is read, once it is
    /// known whose run this is.
    answers: HashMap<String, Vec<Value>>,
    /// Which times each question was put, by its id.
    asked_for: HashMap<String, Vec<u32>>,
    last_err: HashMap<String, String>,
    /// Every reason an attempt at a step was refused, oldest first.
    errs: HashMap<String, Vec<String>>,
    /// The kind of each refused attempt at a step, oldest first, and what
    /// the last one said of itself (tool, source, status).
    kinds: HashMap<String, Vec<String>>,
    last_failure: HashMap<String, Value>,
    /// Where the events of each step, and those of each kind, sit: a run of
    /// thousands of agents asks for one step's at every turn, and must not
    /// read all the others' to find them.
    /// In the order of the addresses: what is under one stands beside it.
    by_addr: std::collections::BTreeMap<String, Vec<usize>>,
    /// What the races of the run left behind.
    behind: crate::race::Behind,
    /// The signals it has taken, and those it waits for.
    ears: crate::inbox::Ears,
    by_kind: HashMap<String, Vec<usize>>,
    /// The model turns so far, the tokens they read and wrote, and what they
    /// cost in each currency (in millionths).
    turns: i64,
    tokens: (i64, i64),
    micros: HashMap<String, i64>,
    /// Tools that answered "not connected" or "unavailable": not called
    /// again in this run. By full name, with what they said.
    broken_tools: HashMap<String, Broken>,
    /// Workflows an agent started as a tool: the place each is played at,
    /// and what every line written there carries (`call`: the workflow's
    /// path and the call's key), so that grep or jq finds them all.
    offered_calls: Vec<(String, Value)>,
    pub events: Vec<Value>,
    /// That of a test: in memory, and read by nobody else.
    of_a_test: bool,
    /// Held by the process that plays the run: see `in_memory`.
    to_play: bool,
    pub loaded: usize,
    pub print: bool,
    /// When the run was asked for, if its journal was made then and is still
    /// empty: whoever asked has its id from that moment, and may have said
    /// something to it since.
    pub asked: Option<u64>,
}

impl Journal {
    pub fn open(path: Option<&str>, plan: &str, print: bool) -> Result<Journal, String> {
        Journal::opened(path, plan, print, false)
    }

    /// `to_play`: by the process that goes on with the run, not by a reader
    /// of the file.
    fn opened(
        path: Option<&str>,
        plan: &str,
        print: bool,
        to_play: bool,
    ) -> Result<Journal, String> {
        let mut j = Journal {
            to_play,
            crash: None,
            moment: None,
            of_a_test: false,
            wrote: None,
            held: None,
            unread: 0,
            ragged: false,
            out: None,
            firm: Default::default(),
            path: path.map(String::from),
            tail: Tail::default(),
            signer: None,
            declared: None,
            plan: plan.to_string(),
            seq: 0,
            by_key: HashMap::new(),
            ord: HashMap::new(),
            done: HashMap::new(),
            failed: HashMap::new(),
            started: HashMap::new(),
            interrupted: HashMap::new(),
            resumed: HashMap::new(),
            handed: HashMap::new(),
            offered_calls: vec![],
            broken: None,
            leaves: false,
            cost: HashMap::new(),
            ms: HashMap::new(),
            answers: HashMap::new(),
            asked_for: HashMap::new(),
            last_err: HashMap::new(),
            kinds: HashMap::new(),
            last_failure: HashMap::new(),
            by_addr: Default::default(),
            behind: Default::default(),
            ears: Default::default(),
            by_kind: HashMap::new(),
            turns: 0,
            tokens: (0, 0),
            micros: HashMap::new(),
            broken_tools: HashMap::new(),
            errs: HashMap::new(),
            events: vec![],
            loaded: 0,
            print,
            asked: None,
        };
        if let Some(p) = path {
            let empty_since = std::fs::metadata(p)
                .ok()
                .filter(|m| m.len() == 0)
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            // One that cannot be read is no new run: it would be begun again.
            let bytes = match std::fs::read(p) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                read => Some(read.map_err(|e| format!("{p}: {e}"))?),
            };
            if bytes.as_ref().is_none_or(|b| whole_lines(b) == 0) {
                // When it was accepted is in the note it is begun from: its
                // journal may be a newer one (made again after a power cut,
                // or emptied of half a line), and what came for the run in
                // between is its own.
                let note = std::fs::read_to_string(format!("{p}.launch")).unwrap_or_default();
                let note: Value = serde_json::from_str(&note).unwrap_or_default();
                j.asked = empty_since.into_iter().chain(note["since"].as_u64()).min();
            }
            if let Some(bytes) = bytes {
                // A process killed mid-write leaves half a last line. It was
                // never a recorded event, and it is not read as one. It is
                // not cut off here either: whoever only reads a run changes
                // nothing in it, and the half line may be one a living
                // process is still writing. `play` cuts it, under its mark.
                let complete = whole_lines(&bytes);
                j.ragged = complete < bytes.len();
                j.tail.pos = complete as u64;
                for line in String::from_utf8_lossy(&bytes[..complete]).lines() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    // An event is written whole, in one write. A line that
                    // is not one is what a crash cut, with a newline added
                    // after it by a later writer: never a recorded event.
                    let Ok(ev) = serde_json::from_str::<Value>(line) else {
                        j.unread += 1;
                        continue;
                    };
                    if !is_event(&ev) {
                        j.unread += 1;
                        continue;
                    }
                    j.tail.follow(line);
                    j.read_in(ev);
                }
            }
            j.loaded = j.events.len();
            // A file the engine makes is the owner's alone: a journal holds
            // what customers wrote and what tools answered.
            // Read as well as appended to: what another process added is read
            // through the very handle that holds the file's lock.
            let f = crate::private::options()
                .read(true)
                .create(true)
                .append(true)
                .open(p)
                .map_err(|e| format!("{p}: {e}"))?;
            j.out = Some(std::sync::Arc::new(f));
        }
        Ok(j)
    }

    /// The journal of a run whose events are at hand, kept in memory: played,
    /// it goes on from the last of them.
    pub fn of_a_test(plan: &str, events: Vec<Value>) -> Journal {
        let mut j = Journal::opened(None, plan, false, true).expect("a journal in memory");
        j.of_a_test = true;
        for ev in events {
            j.read_in(ev);
        }
        j.loaded = j.events.len();
        j
    }

    /// One more event of the run, as it was recorded.
    fn read_in(&mut self, mut ev: Value) {
        // The order of the lines is the order of the run: an event's number
        // is its place in the file.
        self.seq += 1;
        ev["seq"] = json!(self.seq);
        if self.seq == 1 {
            if let Some(s) = ev["data"]["signing"].as_object() {
                let said = |k: &str| s.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                self.declared = Some((said("key_env"), said("public")));
            }
        }
        if let Some(k) = ev["k"].as_str() {
            self.by_key.insert(k.to_string(), self.events.len());
        }
        self.apply(&ev);
        let kept = self.in_memory(ev);
        self.events.push(kept);
    }

    /// Opens a run to play it: one process at a time. Two walking the same
    /// plan on the same file would each write the steps the other is on, and
    /// a tool that writes would be called by both. A process that died
    /// leaves its mark behind; a mark whose process is gone is taken over.
    /// Reading a run, or answering one of its questions, takes no mark: an
    /// answer is one line, added while the run walks or waits.
    pub fn play(path: Option<&str>, plan: &str, print: bool) -> Result<Journal, String> {
        Journal::play_signed(path, plan, print, None)
    }

    /// As `play`, for a program whose policy says `sign journals with VAR`:
    /// every line is signed with the key in that variable, and the run is
    /// refused if there is no such key. A run begun earlier is signed as it
    /// was begun, whatever is said here.
    pub fn play_signed(
        path: Option<&str>,
        plan: &str,
        print: bool,
        sign: Option<&str>,
    ) -> Result<Journal, String> {
        crate::redact::begin();
        let Some(p) = path else {
            return Journal::opened(None, plan, print, true);
        };
        let at = PathBuf::from(format!("{p}.playing"));
        let began = Instant::now();
        let held = loop {
            if let Some(held) = mark(&at).map_err(|e| format!("{}: {e}", at.display()))? {
                break held;
            }
            if let Some(who) = held_by_another(&at) {
                return Err(format!(
                    "{p}: this run is being played by another process ({who}). \
                     One process plays a run at a time; `leash status` shows where it is."
                ));
            }
            if began.elapsed() > Duration::from_secs(15) {
                return Err(format!(
                    "{p}: could not take this run: its mark keeps changing hands"
                ));
            }
            // Left by a process that is gone, or just made and still empty.
            clear_left(&at, YOUNG);
            std::thread::sleep(Duration::from_millis(5));
        };
        // Under the mark, and only there: what a crash left half written is
        // cut off, so the next line is not glued to it. In the turn that
        // answers take too: an answer landing now is not cut off with it.
        let _turn = take_turn(p)?;
        if let Ok(bytes) = std::fs::read(p) {
            let complete = whole_lines(&bytes);
            if complete < bytes.len() {
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .open(p)
                    .map_err(|e| format!("{p}: {e}"))?;
                file.set_len(complete as u64)
                    .map_err(|e| format!("{p}: {e}"))?;
            }
        }
        let mut j = Journal::opened(Some(p), plan, print, true)?;
        match (j.declared.is_some(), sign) {
            (true, _) => {
                j.signer_now()?;
            }
            (false, Some(var)) if j.events.is_empty() => {
                crate::redact::register([var.to_string()]);
                j.signer = Some(crate::chain::Signer::from_env(var)?);
            }
            _ => {}
        }
        j.held = Some(held);
        Ok(j)
    }

    /// The key this journal is signed with, read from its variable: none
    /// for a journal that is not signed, an error where it should be and
    /// is not there.
    fn signer_now(&mut self) -> Result<Option<&crate::chain::Signer>, String> {
        if self.signer.is_none() {
            if let Some((var, public)) = &self.declared {
                crate::redact::register([var.clone()]);
                let s = crate::chain::Signer::from_env(var)
                    .map_err(|e| format!("this run's journal is signed: {e}"))?;
                if &s.public != public {
                    return Err(format!(
                        "this run's journal is signed with another key than the one in {var} (it says {public}, the variable holds {})",
                        s.public
                    ));
                }
                self.signer = Some(s);
            }
        }
        Ok(self.signer.as_ref())
    }

    /// A run that exists, to add a line to it: refused if the journal is
    /// signed and this machine does not hold its key, where the line could
    /// not be signed.
    pub fn existing_for_writing(path: &str) -> Result<Journal, String> {
        let mut j = Journal::existing(path)?;
        j.signer_now()?;
        Ok(j)
    }

    /// Opens a run that must already exist: reading or answering a run never
    /// creates one.
    pub fn existing(path: &str) -> Result<Journal, String> {
        if !std::path::Path::new(path).is_file() {
            return Err(format!("{path}: no such run"));
        }
        let mut j = Journal::open(Some(path), "", false)?;
        j.plan = j.first_plan().unwrap_or_default();
        Ok(j)
    }

    /// The events of one step, and only that one, oldest first.
    pub fn at(&self, addr: &str) -> impl DoubleEndedIterator<Item = &Value> {
        self.placed(addr).map(|(_, e)| e)
    }

    /// As `at`, each with its place among the run's events.
    pub fn placed(&self, addr: &str) -> impl DoubleEndedIterator<Item = (usize, &Value)> {
        let sits = self.by_addr.get(addr).map_or(&[][..], Vec::as_slice);
        sits.iter().map(|i| (*i, &self.events[*i]))
    }

    /// The events whose address begins with one of these, and where each
    /// stands, oldest first: found without reading the others.
    pub fn beginning<'p>(&self, with: impl Iterator<Item = &'p str>) -> Vec<(usize, &Value)> {
        let mut sits: Vec<usize> = vec![];
        for p in with {
            let from = (std::ops::Bound::Included(p), std::ops::Bound::Unbounded);
            let from = self.by_addr.range::<str, _>(from);
            let its = from.take_while(|(addr, _)| addr.starts_with(p));
            sits.extend(its.flat_map(|(_, sits)| sits));
        }
        sits.sort_unstable();
        sits.dedup();
        sits.into_iter().map(|i| (i, &self.events[i])).collect()
    }

    /// The events of one kind, oldest first.
    pub fn of_kind(&self, kind: &str) -> impl DoubleEndedIterator<Item = &Value> {
        let sits = self.by_kind.get(kind).map_or(&[][..], Vec::as_slice);
        sits.iter().map(|i| &self.events[*i])
    }

    /// Those of one kind that stand before this place, oldest first.
    pub fn of_kind_before(
        &self,
        kind: &str,
        place: usize,
    ) -> impl DoubleEndedIterator<Item = &Value> {
        let sits = self.by_kind.get(kind).map_or(&[][..], Vec::as_slice);
        let sits = &sits[..sits.partition_point(|i| *i < place)];
        sits.iter().map(|i| &self.events[*i])
    }

    /// The signals this run has taken (`inbox::taken`).
    pub(crate) fn taken(&self) -> std::sync::Arc<HashSet<String>> {
        self.ears.taken()
    }

    /// The signals the inbox holds for the waits at some addresses
    /// (`inbox::heard_by`), each with the address of its wait.
    pub(crate) fn heard_at(
        &self,
        inbox: &dyn crate::inbox::Inbox,
        now: u64,
        of: impl Fn(&str) -> bool,
    ) -> Vec<(String, crate::inbox::Moment)> {
        if self.over().is_some() {
            return vec![];
        }
        let open = self.ears.open().map(|i| &self.events[i]);
        let open = open.filter(|e| !self.behind.holds(e));
        let open: Vec<Value> = open.map(crate::inbox::wait_said).collect();
        if open.is_empty() {
            return vec![];
        }
        let since = crate::inbox::began(&self.events);
        crate::inbox::heard_of(open, since, &self.taken(), inbox, now, of)
    }

    /// The last event that says the run is over, if one does.
    pub(crate) fn over(&self) -> Option<&Value> {
        let last = |kind: &str| self.by_kind.get(kind).and_then(|sits| sits.last());
        let at = ENDS.into_iter().filter_map(last).max()?;
        Some(&self.events[*at])
    }

    /// The plan this run is on: the one it started with, unless it has been
    /// carried over to a later version of the program since.
    pub fn plan_now(&self) -> String {
        self.of_kind("run.migrated")
            .next_back()
            .and_then(|e| e["data"]["to"].as_str().map(String::from))
            .or_else(|| self.first_plan())
            .unwrap_or_default()
    }

    pub fn first_plan(&self) -> Option<String> {
        self.events
            .first()
            .and_then(|e| e["plan"].as_str())
            .map(String::from)
    }

    /// What a line carries of the workflow started as a tool it is part of:
    /// the innermost one whose place holds it, or the one it is about.
    fn call_of(&self, addr: &str, kind: &str, data: &Value) -> Option<Value> {
        if matches!(
            kind,
            "workflow.called" | "workflow.returned" | "workflow.waiting"
        ) {
            return Some(
                json!({"workflow": data["workflow"], "key": data["key"], "at": data["child"]}),
            );
        }
        self.offered_calls
            .iter()
            .filter(|(child, _)| crate::offered::under(addr, child))
            .max_by_key(|(child, _)| child.len())
            .map(|(_, tag)| tag.clone())
    }

    /// What the journal knows by heart of an event about to be the next of
    /// `events`.
    fn apply(&mut self, ev: &Value) {
        let addr = ev["addr"].as_str().unwrap_or("").to_string();
        let d = &ev["data"];
        let kind = ev["kind"].as_str().unwrap_or("");
        self.behind.add(ev);
        self.ears.hear(ev, self.events.len());
        if let ("ask.waiting", Some(id)) = (kind, d["id"].as_str()) {
            let n = d["n"].as_u64().unwrap_or(0) as u32;
            self.asked_for.entry(id.to_string()).or_default().push(n);
        }
        let here = self.events.len();
        match self.by_addr.get_mut(&addr) {
            Some(sits) => sits.push(here),
            None => {
                self.by_addr.insert(addr.clone(), vec![here]);
            }
        }
        match self.by_kind.get_mut(kind) {
            Some(sits) => sits.push(here),
            None => {
                self.by_kind.insert(kind.to_string(), vec![here]);
            }
        }
        if kind == "agent.turn" {
            // One read back from this journal was counted when it was had.
            self.turns += i64::from(d["replayed"] != true);
            for k in ["input_tokens", "cache_read", "cache_write"] {
                self.tokens.0 += d[k].as_i64().unwrap_or(0);
            }
            self.tokens.1 += d["output_tokens"].as_i64().unwrap_or(0);
            if let Some(currency) = d["money"]["currency"].as_str() {
                let micros = d["money"]["micros"].as_i64().unwrap_or(0);
                *self.micros.entry(currency.to_string()).or_default() += micros;
            }
        }
        if ev["kind"] == "workflow.called" {
            if let Some(child) = d["child"].as_str() {
                if !self.offered_calls.iter().any(|(c, _)| c == child) {
                    self.offered_calls.push((
                        child.to_string(),
                        json!({"workflow": d["workflow"], "key": d["key"], "at": child}),
                    ));
                }
            }
        }
        match ev["kind"].as_str().unwrap_or("") {
            "task.done" => {
                *self.cost.entry(addr.clone()).or_default() += d["cost"].as_i64().unwrap_or(0);
                self.done.insert(addr, d["output"].clone());
            }
            "task.started" => *self.started.entry(addr).or_default() += 1,
            "task.handed" if d["person"] == true => {}
            "task.handed" => {
                *self.handed.entry(addr.clone()).or_default() += 1;
                *self.cost.entry(addr).or_default() += d["cost"].as_i64().unwrap_or(0);
            }
            "agent.turn" | "tool.returned" => {
                *self.ms.entry(addr).or_default() += d["ms"].as_i64().unwrap_or(0);
                // It answered after all: it is there for the calls to come.
                if let (true, Some(t)) = (d["ok"] == true, d["tool"].as_str()) {
                    self.broken_tools.remove(t);
                }
            }
            "task.attempt_interrupted" => {
                *self.interrupted.entry(addr.clone()).or_default() += 1;
                // Refused in the run this one goes on from: what it cost was
                // spent, and the agent is told why.
                if d["failed"] == true {
                    *self.cost.entry(addr.clone()).or_default() += d["cost"].as_i64().unwrap_or(0);
                    let why = d["reason"].as_str().unwrap_or("").to_string();
                    self.errs.entry(addr).or_default().push(why);
                }
            }
            "task.attempt_resumed" => *self.resumed.entry(addr).or_default() += 1,
            "task.attempt_failed" => {
                *self.failed.entry(addr.clone()).or_default() += 1;
                *self.cost.entry(addr.clone()).or_default() += d["cost"].as_i64().unwrap_or(0);
                let reason = d["reason"].as_str().unwrap_or("").to_string();
                // What its service did is no refusal of what it wrote: the
                // model is not told of an address, nor of a request it did
                // not make.
                let of_model = d["tool"].is_null() && d["source"].is_string();
                let theirs = d["status"].is_u64()
                    || matches!(
                        d["kind"].as_str(),
                        Some("transient" | "quota" | "auth" | "unavailable")
                    );
                let refused = d["goes_on"].is_null() || d["handed"].is_string();
                if refused && !(of_model && theirs) {
                    self.errs
                        .entry(addr.clone())
                        .or_default()
                        .push(reason.clone());
                }
                self.last_err.insert(addr.clone(), reason);
                self.kinds
                    .entry(addr.clone())
                    .or_default()
                    .push(d["kind"].as_str().unwrap_or("other").to_string());
                self.last_failure.insert(addr, d.clone());
            }
            "tool.broken" => {
                if let Some(t) = d["tool"].as_str() {
                    let b = self.broken_tools.entry(t.to_string()).or_default();
                    b.said = d["reason"].as_str().unwrap_or("").to_string();
                    b.until = d["until"].as_u64();
                    b.times += 1;
                }
            }
            "ask.answered" => {
                let id = d["id"].as_str().unwrap_or("").to_string();
                let said = json!({"data": d, "keys": ev["keys"]});
                self.answers.entry(id).or_default().push(said);
            }
            _ => {}
        }
    }

    /// Appends an event unless this run already holds it. Returns whether it
    /// was new. `n` tells apart the attempts of a task or the asks of a step.
    pub fn emit(&mut self, addr: &str, path: &str, kind: &str, n: u32, data: Value) -> bool {
        self.emit_event(addr, path, kind, n, data).is_some()
    }

    /// As `emit`, handing back the event when it is new: with several writers,
    /// "the last event" is not necessarily one's own.
    pub fn emit_event(
        &mut self,
        addr: &str,
        path: &str,
        kind: &str,
        n: u32,
        data: Value,
    ) -> Option<Value> {
        let base = format!("{addr}|{kind}|{n}");
        let ord = self.ord.entry(base.clone()).or_default();
        let key = format!("{base}|{ord}");
        *ord += 1;
        if self.by_key.contains_key(&key) {
            return None;
        }
        if self.broken.is_some() {
            return None;
        }
        if let Some(c) = &self.crash {
            if !c.before(&self.events, kind, path, &data) {
                return None;
            }
        }
        self.seq += 1;
        let ts = self.moment.unwrap_or_else(crate::inbox::now_ms);
        // A key is never written down, whoever said it: not the service that
        // echoed it in an error, not a model that was shown it.
        let mut data = data;
        // (A test writes nothing down and is given no key: a word of its own
        // is that word, whatever this machine holds under a key's name.)
        let keys = match self.of_a_test {
            true => vec![],
            false => crate::redact::take_out(&mut data),
        };
        // How a journal is signed is said on its first line.
        if self.seq == 1 {
            if let Some(s) = &self.signer {
                data["signing"] = s.declared();
                self.declared = Some((s.var.clone(), s.public.clone()));
            }
        }
        let call = self.call_of(addr, kind, &data);
        let mut ev = json!({
            "ts": ts, "plan": self.plan,
            "addr": addr, "path": path, "kind": kind, "k": key, "data": data,
        });
        if let Some(c) = call {
            ev["call"] = c;
        }
        if !keys.is_empty() {
            ev["keys"] = Value::Array(keys);
        }
        if self.out.is_some() {
            if let Err(e) = self.write_line(&mut ev) {
                self.broken = Some(e);
                self.seq -= 1;
                return None;
            }
            if let (Some(path), "signal.waiting") = (&self.path, kind) {
                crate::hearing::came_to_wait(path);
            }
            if let Some(h) = &self.held {
                h.beat();
            }
        }
        ev["seq"] = json!(self.seq);
        if self.print {
            if crate::host::LINE_OPEN.swap(false, std::sync::atomic::Ordering::SeqCst) {
                eprintln!();
            }
            println!("{}", fmt_event(&ev));
        }
        self.by_key.insert(key, self.events.len());
        self.apply(&ev);
        let kept = self.in_memory(ev.clone());
        self.events.push(kept);
        if let Some(c) = &self.crash {
            c.after(&self.events);
        }
        Some(ev)
    }

    /// What a process that plays a run keeps of a line. The plan and the chain
    /// are for whoever reads the file: no step asks for them, and with them a
    /// long run would take half as much memory again. The first line says the
    /// plan for all.
    fn in_memory(&self, ev: Value) -> Value {
        let all = match ev {
            Value::Object(all) if self.to_play && !self.events.is_empty() => all,
            whole => return whole,
        };
        let of_the_file = |k: &str| matches!(k, "plan" | "prev" | "h" | "sig");
        let left = all.keys().filter(|k| !of_the_file(k)).count();
        let mut kept = serde_json::Map::with_capacity(left);
        kept.extend(all.into_iter().filter(|(k, _)| !of_the_file(k)));
        Value::Object(kept)
    }

    /// Whether the next line of this kind there would be one that is on
    /// record already.
    pub fn is_met(&self, addr: &str, kind: &str, n: u32) -> bool {
        let base = format!("{addr}|{kind}|{n}");
        let ord = self.ord.get(&base).copied().unwrap_or_default();
        self.by_key.contains_key(&format!("{base}|{ord}"))
    }

    /// Appends one event, chained to the line before it. The line before it
    /// is whatever the file ends on: another process (an answer, a stop)
    /// may have added lines since this one last wrote, so the file is held
    /// for the length of this write and read from where this process left
    /// off.
    fn write_line(&mut self, ev: &mut Value) -> Result<(), String> {
        use std::io::Write;
        if self.path.is_none() {
            return Ok(());
        }
        if self.signer.is_none() && self.declared.is_some() {
            self.signer_now()?;
        }
        let Some(f) = self.out.as_ref() else {
            return Ok(());
        };
        // Where a file cannot be locked (some network drives), the write goes
        // on: the chain then holds as long as writers do not meet.
        let locked = f.lock().is_ok();
        let result = (|| -> Result<(), String> {
            let half = self.tail.catch_up(f)?;
            let len = f.metadata().map_err(|e| e.to_string())?.len();
            let lead = if half { "\n" } else { "" };
            // Half a line left by a crash is what the file ends on beyond
            // `tail.pos`: it is read above, and this line starts on its own.
            self.ragged = false;
            let prev = match &self.tail.prev {
                Some(p) => p.clone(),
                None => self.tail.legacy.seed(&self.plan),
            };
            let (line, h) = crate::chain::seal(ev, &prev, self.signer.as_ref());
            // One line, one write: a reader never sees half an event, and a
            // line added by another process cannot land inside it.
            let text = format!("{lead}{line}\n");
            let mut to = &**f;
            if let Err(e) = to.write_all(text.as_bytes()) {
                // Half of it may be there, where the disk was full.
                if locked {
                    let _ = f.set_len(len);
                }
                return Err(e.to_string());
            }
            self.tail.pos = len + text.len() as u64;
            self.tail.prev = Some(h.clone());
            self.wrote = Some(h);
            Ok(())
        })();
        if locked {
            let _ = self.out.as_ref().map(|f| f.unlock());
        }
        result.map_err(|e| format!("the journal cannot be written: {e}"))
    }

    pub fn done(&self, addr: &str) -> Option<Value> {
        let kept = self.done.get(addr)?;
        // As it was handed in, if a key was taken out of it.
        let whole = self.done_event(addr);
        let whole = whole.filter(|e| e["keys"].is_array());
        Some(whole.map_or_else(|| kept.clone(), |mut e| e["data"]["output"].take()))
    }
    /// Whether what was said is on file, and on the disk: whoever writes a
    /// line from outside the run (an answer, a cancel) says so only then.
    pub fn written(&self) -> Result<(), String> {
        self.broken.clone().map_or(Ok(()), Err)?;
        self.settle()
    }
    /// What is to be flushed before anything leaves the run (`on_disk.rs`).
    fn loose(&self) -> Option<crate::on_disk::Loose> {
        Some(crate::on_disk::Loose {
            file: self.out.clone()?,
            firm: self.firm.clone(),
            path: self.path.clone()?,
            upto: self.tail.pos,
        })
    }
    fn settle(&self) -> Result<(), String> {
        self.loose().map_or(Ok(()), |l| l.settle())
    }
    /// Why nothing more can be played: a line that could not be written, or
    /// a value that held a key this machine does not have.
    pub fn stuck(&self) -> Option<String> {
        self.broken.clone().or_else(|| {
            crate::redact::lacking().map(|name| {
                format!("a value of this run holds what `{name}` held, and nothing is set there now: set it, and run it again")
            })
        })
    }
    pub fn failed(&self, addr: &str) -> u32 {
        self.failed.get(addr).copied().unwrap_or(0)
    }
    /// What has been spent at this address and below it: model turns paid
    /// for, time in model turns and tool calls, and money in a currency (in
    /// millionths). Everything a budget
    /// counts is on the event that incurred it, so a resumed run starts from
    /// the true total and not from zero.
    pub fn spent_under(&self, prefix: &str, currency: &str) -> (i64, i64, i64) {
        let (mut credits, mut ms, mut micros) = (0, 0, 0);
        for e in &self.events {
            let addr = e["addr"].as_str().unwrap_or("");
            let below = addr == prefix
                || addr
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['));
            if !below {
                continue;
            }
            let d = &e["data"];
            match e["kind"].as_str() {
                Some("agent.turn") => {
                    credits += i64::from(d["replayed"] != true);
                    ms += d["ms"].as_i64().unwrap_or(0);
                    if d["money"]["currency"] == currency {
                        micros += d["money"]["micros"].as_i64().unwrap_or(0);
                    }
                }
                Some("tool.returned") => ms += d["ms"].as_i64().unwrap_or(0),
                // In a test, how long an answer took (`takes 2s`).
                Some("wait.done") if d["why"] == "answer" => ms += d["ms"].as_i64().unwrap_or(0),
                _ => {}
            }
            credits += d["credits"].as_i64().unwrap_or(0);
        }
        (credits, ms, micros)
    }

    /// How the run ended, if it has: `Ok(output)` or `Err(reason)`.
    pub fn ended(&self) -> Option<Result<Value, String>> {
        let e = self.over()?;
        Some(match e["kind"].as_str() {
            Some("run.done") => Ok(e["data"]["output"].clone()),
            Some("run.cancelled") => Err(stopped(e).told()),
            _ => Err(e["data"]["reason"].as_str().unwrap_or("").to_string()),
        })
    }

    /// The folder the journal is in, if it is a file.
    pub fn folder(&self) -> Option<std::path::PathBuf> {
        let dir = std::path::Path::new(self.path.as_deref()?).parent()?;
        Some(match dir.as_os_str().is_empty() {
            true => std::path::PathBuf::from("."),
            false => dir.to_path_buf(),
        })
    }

    /// The name of the journal's file without its ending: the id others know
    /// the run by.
    pub fn named(&self) -> Option<String> {
        let stem = std::path::Path::new(self.path.as_deref()?).file_stem()?;
        stem.to_str().map(String::from)
    }

    /// When the last line was written, in ms since the epoch.
    pub fn last_at(&self) -> u64 {
        let last = self.events.last();
        last.and_then(|e| e["ts"].as_u64()).unwrap_or(0)
    }

    /// The run that goes on in the place of this one (`begin again`).
    pub fn goes_on(&self) -> Option<&str> {
        self.over()?["data"]["goes_on"].as_str()
    }

    /// Who told the run to stop and why, if that is how it ended.
    pub fn cancelled(&self) -> Option<crate::host::Stopped> {
        self.over()
            .filter(|e| e["kind"] == "run.cancelled")
            .map(stopped)
    }

    /// The first event written under this address, kind and number, if any.
    pub fn recorded(&self, addr: &str, kind: &str, n: u32) -> Option<Value> {
        self.by_key
            .get(&format!("{addr}|{kind}|{n}|0"))
            .map(|i| as_it_was(&self.events[*i]).into_owned())
    }
    /// The event that ended the task at this address, as written.
    pub fn done_event(&self, addr: &str) -> Option<Value> {
        self.at(addr)
            .rev()
            .find(|e| e["kind"] == "task.done")
            .map(|e| as_it_was(e).into_owned())
    }
    pub fn started(&self, addr: &str) -> u32 {
        self.started.get(addr).copied().unwrap_or(0)
    }
    pub fn interrupted(&self, addr: &str) -> u32 {
        self.interrupted.get(addr).copied().unwrap_or(0)
    }
    pub fn resumed(&self, addr: &str) -> u32 {
        self.resumed.get(addr).copied().unwrap_or(0)
    }
    /// How many times the task here went from one agent to another.
    pub fn handed(&self, addr: &str) -> u32 {
        self.handed.get(addr).copied().unwrap_or(0)
    }
    /// Whether the last attempt begun at this step stopped to wait on a
    /// person (an approval of one of its calls, a rule that asks) and did
    /// nothing after: nothing but the question and what was said of it
    /// follows the question. A process that died in the middle of an
    /// attempt leaves something else last.
    pub fn paused(&self, addr: &str) -> bool {
        let mine = || self.placed(addr);
        let Some(began) = mine()
            .filter(|(_, e)| e["kind"] == "task.started")
            .map(|(i, _)| i)
            .next_back()
        else {
            return false;
        };
        // Picked up to see whether what it waits for is there, and it was
        // not: it waits as it did.
        let looked = mine()
            .rfind(|(i, _)| *i < began)
            .is_some_and(|(_, e)| e["kind"] == "task.attempt_resumed");
        // In a test, an answer that `takes` its time (`answer_takes`).
        let later = format!("{addr}#answer");
        let comes = |i: &usize| {
            let e = &self.events[*i];
            let its = e["data"]["why"] == "answer";
            (its && e["addr"].as_str().is_some_and(|a| a.starts_with(&later))).then_some(*i)
        };
        let waits = self.by_kind.get("wait.started").into_iter().flatten();
        let comes: Vec<usize> = waits.filter_map(comes).collect();
        // Still on its way: what was played again up to there is no work,
        // however often it was looked for.
        let still = |i: &usize| {
            let at = self.events[*i]["addr"].as_str().unwrap_or("");
            self.recorded(at, "wait.done", 0).is_none()
        };
        if comes.last().is_some_and(still) {
            return true;
        }
        // A workflow it started as a tool that waits on a person waits for
        // it: what that workflow writes is under its own place.
        let asked = mine()
            .filter(|(i, e)| {
                *i > began
                    && matches!(
                        e["kind"].as_str(),
                        // Paused between two turns: it goes on too.
                        Some("ask.waiting" | "workflow.waiting" | "task.paused")
                    )
            })
            .map(|(i, _)| i)
            .next_back()
            .max(comes.into_iter().filter(|i| *i > began).max());
        let worked = mine()
            .filter(|(i, e)| {
                *i > began
                    && e["kind"] != "workflow.waiting"
                    && e["kind"] != "task.paused"
                    && !e["kind"].as_str().unwrap_or("").starts_with("ask.")
            })
            .map(|(i, _)| i)
            .next_back();
        match (asked, worked) {
            (Some(q), Some(w)) => q > w,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => looked,
        }
    }
    /// Where the events of this step's attempt `n` are written from now
    /// on: after those it already holds. An attempt that goes on after a
    /// person's answer is played again from its start; what it writes then
    /// is new, and must not be taken for what it wrote before it waited.
    /// As `emit`, once more than it stands there already: something that is
    /// done any number of times, by whoever has the journal open.
    pub fn emit_next(&mut self, addr: &str, path: &str, kind: &str, n: u32, data: Value) {
        let base = format!("{addr}|{kind}|{n}");
        let had = (0..).take_while(|i| self.by_key.contains_key(&format!("{base}|{i}")));
        let had = had.count() as u32;
        self.ord.insert(base, had);
        self.emit(addr, path, kind, n, data);
    }
    pub fn write_past(&mut self, addr: &str, n: u32) {
        let head = format!("{addr}|");
        let tail = format!("|{n}");
        let sits = self.by_addr.get(addr).into_iter().flatten();
        for e in sits.map(|i| &self.events[*i]) {
            let Some(k) = e["k"].as_str().filter(|k| k.starts_with(&head)) else {
                continue;
            };
            let Some((base, ord)) = k.rsplit_once('|') else {
                continue;
            };
            let Ok(ord) = ord.parse::<u32>() else {
                continue;
            };
            if !base.ends_with(&tail) || base[head.len()..].matches('|').count() != 1 {
                continue;
            }
            let next = self.ord.entry(base.to_string()).or_default();
            *next = (*next).max(ord + 1);
        }
    }
    pub fn ms(&self, addr: &str) -> i64 {
        self.ms.get(addr).copied().unwrap_or(0)
    }
    /// When the open question was put, in milliseconds since 1970.
    pub fn waiting_since(&self, id: &str) -> Option<u64> {
        // The question now open: an earlier one, answered wrongly and put
        // again, has had its time.
        self.of_kind("ask.waiting")
            .rev()
            .find(|e| e["data"]["id"] == id)
            .and_then(|e| e["data"]["at"].as_u64().or(e["ts"].as_u64()))
    }
    pub fn cost(&self, addr: &str) -> i64 {
        self.cost.get(addr).copied().unwrap_or(0)
    }
    pub fn answer(&self, id: &str, idx: u32) -> Option<Value> {
        self.answers
            .get(id)
            .and_then(|a| a.get(idx as usize))
            .map(|e| as_it_was(e).into_owned()["data"].take())
    }
    /// Whether this question was put, for the `n`-th time, at whichever
    /// address.
    pub fn was_put(&self, id: &str, n: u32) -> bool {
        self.asked_for.get(id).is_some_and(|all| all.contains(&n))
    }

    pub fn answer_count(&self, id: &str) -> usize {
        self.answers.get(id).map(|a| a.len()).unwrap_or(0)
    }
    pub fn last_error(&self, addr: &str) -> String {
        self.last_err.get(addr).cloned().unwrap_or_default()
    }
    /// The kind of each refused attempt at this step, oldest first.
    pub fn fail_kinds(&self, addr: &str) -> Vec<String> {
        self.kinds.get(addr).cloned().unwrap_or_default()
    }
    /// What each refused attempt at this step said of its failure.
    pub fn failures(&self, addr: &str) -> Vec<Value> {
        self.at(addr)
            .filter(|e| e["kind"] == "task.attempt_failed")
            .map(|e| e["data"].clone())
            .collect()
    }
    /// What the last refused attempt at this step said of its failure.
    pub fn last_failure(&self, addr: &str) -> Value {
        self.last_failure.get(addr).cloned().unwrap_or(Value::Null)
    }
    /// What a tool said when it was given up on, if it is not to be called at
    /// this moment.
    pub fn tool_broken(&self, full: &str, now: u64) -> Option<String> {
        let b = self.broken_tools.get(full)?;
        b.until.is_none_or(|t| now < t).then(|| b.said.clone())
    }

    /// How long a tool that says it is not connected is left alone, from now:
    /// each time in a row twice as long. `answered`: by a service that is
    /// there, and says that it is not connected to what it needs.
    pub fn broken_for(&self, full: &str, answered: bool) -> u64 {
        let times = self.broken_tools.get(full).map_or(0, |b| b.times);
        let first: u64 = if answered { 60_000 } else { 5_000 };
        first.saturating_mul(1 << times.min(10)).min(600_000)
    }

    pub fn errors(&self, addr: &str) -> Vec<String> {
        self.errs.get(addr).cloned().unwrap_or_default()
    }

    /// What the run has spent so far: model turns, and money in a currency
    /// (in millionths). Read from the events, so it holds across resumes.
    pub fn spent(&self, currency: &str) -> (i64, i64) {
        let micros = self.micros.get(currency).copied().unwrap_or(0);
        (self.turns, micros)
    }

    /// The tokens the models of this run have read and written, from the
    /// events of their turns: what they were sent (fresh, read back from the
    /// provider's cache, written to it) and what they wrote.
    pub fn tokens(&self) -> (i64, i64) {
        self.tokens
    }

    /// How many calls agents have made to the tools a pattern speaks of.
    /// A call is named by its key: made again after a refused attempt or a
    /// crash, it is the same call and counts once. `but` is the call being
    /// weighed now, which is not counted against itself.
    pub fn calls_to(&self, pattern: &str, but: &str) -> i64 {
        let keys: HashSet<&str> = self
            .of_kind("tool.called")
            .filter(|e| e["data"]["by"].is_null())
            .filter(|e| crate::ast::tool_matches(pattern, e["data"]["tool"].as_str().unwrap_or("")))
            .filter_map(|e| e["data"]["key"].as_str())
            .filter(|k| *k != but)
            .collect();
        keys.len() as i64
    }

    /// What the whole numbers given as `input` to a tool add up to, over
    /// the calls of this run (a call is counted once, by its key); `but`
    /// is the call being weighed now.
    pub fn total_of(&self, tool: &str, input: &str, but: &str, money: &Option<String>) -> i64 {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut sum = 0i64;
        for e in self.of_kind("tool.called") {
            if !e["data"]["by"].is_null() {
                continue;
            }
            if e["data"]["tool"].as_str() != Some(tool) {
                continue;
            }
            let Some(key) = e["data"]["key"].as_str().filter(|k| *k != but) else {
                continue;
            };
            if seen.insert(key) {
                sum = sum.saturating_add(crate::policy_scope::adds_up(
                    &e["data"]["args"][input],
                    money,
                ));
            }
        }
        sum
    }

    /// The tool calls of a step that a person was asked about, with the
    /// answer when there is one: (tool, arguments, answer).
    pub fn approvals(&self, addr: &str) -> Vec<Approval> {
        let prefix = format!("{addr}!");
        let mut out = vec![];
        for nth in self.by_kind.get("ask.waiting").into_iter().flatten() {
            let ev = &self.events[*nth];
            let id = ev["data"]["id"].as_str();
            let Some(id) = id.filter(|i| i.starts_with(&prefix)) else {
                continue;
            };
            let d = &as_it_was(ev)["data"];
            let answered = self.answer(id, 0);
            out.push(Approval {
                id: id.to_string(),
                tool: d["context"]["tool"].as_str().unwrap_or("").to_string(),
                args: d["context"]["args"].clone(),
                answer: answered
                    .as_ref()
                    .and_then(|a| a["answer"].as_str().map(String::from)),
                why: answered.as_ref().and_then(why_not).map(String::from),
                goes_on: d["context"]["refused"].is_object(),
                // Nobody answered in time: the engine said no in their place.
                timed_out: answered.is_some_and(|a| a["by"] == "timeout"),
                at: d["at"].as_u64().unwrap_or(0),
                limit: d["context"].get("timeout_ms").map(|t| t.as_u64()),
                nth: *nth,
            });
        }
        out
    }

    /// Whether a question about a call of this step was answered since the
    /// step began to be played the time before.
    pub fn newly_answered(&self, addr: &str) -> bool {
        // (That it is played again now is the last thing on record.)
        let its = self.placed(addr).rev();
        let its = its.map(|(_, e)| e["kind"].as_str().unwrap_or(""));
        its.skip_while(|k| *k == "task.attempt_resumed")
            .take_while(|k| !k.starts_with("task.attempt_") && *k != "task.started")
            .any(|k| k == "ask.answered")
    }

    /// Where, among the events, the attempt under way at this step begins:
    /// after the last one that failed, in this run or the one it goes on from. One that waited, or that a process died
    /// in, goes on: it is the same attempt, and its turns are read back.
    ///
    /// `agent`: who makes the attempt. One that goes on where the attempts
    /// before it stood begins where the first of them did; another agent
    /// begins its own.
    pub fn attempt_from(&self, addr: &str, agent: &str) -> usize {
        self.placed(addr)
            .rev()
            .find(|(_, e)| ended(e, agent))
            .map_or(0, |(i, _)| i + 1)
    }

    /// How many of this agent's results were refused in the conversation it
    /// stands in: it has read why, each at its place.
    pub fn refused_in_place(&self, addr: &str, agent: &str) -> usize {
        self.at(addr)
            .rev()
            .take_while(|e| !ended(e, agent))
            .filter(|e| e["kind"] == "task.attempt_failed" && e["data"]["handed"].is_string())
            .count()
    }

    /// Why the result handed in on this turn was refused, where the agent
    /// goes on from it.
    pub fn refused_at(&self, addr: &str, turn: &str) -> Option<String> {
        self.at(addr)
            .find(|e| e["kind"] == "task.attempt_failed" && e["data"]["handed"] == turn)
            .and_then(|e| e["data"]["reason"].as_str().map(String::from))
    }

    /// How many of the last attempts at this step, one after the other, ended
    /// because the model of this agent could not be had: the next of its
    /// attempts takes up the conversation where the first of them began.
    pub fn unanswered(&self, addr: &str, agent: &str) -> u32 {
        self.at(addr)
            .rev()
            .filter(|e| {
                e["kind"] == "task.attempt_failed"
                    || e["kind"] == "task.handed"
                    || e["kind"] == "task.attempt_interrupted" && fell(e)
            })
            .take_while(|e| e["data"]["goes_on"] == agent)
            .count() as u32
    }

    /// Says no to a question nobody answered in time, in the engine's name.
    pub fn time_out(&mut self, id: &str) {
        let Some(ask) = self.pending().into_iter().find(|e| e["data"]["id"] == id) else {
            return;
        };
        let n = key_of(&[id]).wrapping_add(ask["data"]["n"].as_u64().unwrap_or(0) as u32);
        let (addr, path) = (
            ask["addr"].as_str().unwrap_or("").to_string(),
            ask["path"].as_str().unwrap_or("").to_string(),
        );
        self.ord.remove(&format!("{addr}|ask.answered|{n}"));
        self.emit(
            &addr,
            &path,
            "ask.answered",
            n,
            json!({"id": id, "answer": "reject", "value": Value::Null, "by": "timeout"}),
        );
    }

    /// Forget how far this process has walked: the next walk of the plan
    /// starts from the top and must meet the same events again.
    pub fn rewind(&mut self) {
        self.ord.clear();
    }

    /// The same for some addresses only: what is played there is walked again
    /// from its beginning, while the rest of the run goes on from where it is.
    pub fn rewind_where(&mut self, at: impl Fn(&str) -> bool) {
        self.ord
            .retain(|k, _| !at(k.split_once('|').map_or(k.as_str(), |(a, _)| a)));
    }

    /// The data of this line, if it was written when the run was played
    /// before; as `emit` counts them, so that of two alike each has its own.
    /// It counts as said.
    pub fn said_then(&mut self, addr: &str, kind: &str, n: u32) -> Option<Value> {
        let base = format!("{addr}|{kind}|{n}");
        let ord = self.ord.get(&base).copied().unwrap_or(0);
        let key = format!("{base}|{ord}");
        if !self.by_key.contains_key(&key) {
            return None;
        }
        let its = self.by_addr.get(addr).into_iter().flatten();
        let ev = its.map(|i| &self.events[*i]).find(|e| e["k"] == key)?;
        let data = as_it_was(ev)["data"].clone();
        self.ord.insert(base, ord + 1);
        Some(data)
    }

    /// The number of the last event.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// What people answered since this process opened the journal: an answer
    /// is written to the file by whoever takes it, and a run that is being
    /// played reads it here instead of when it is next picked up.
    pub fn catch_up(&mut self) {
        let Some(f) = self.out.as_ref() else {
            return;
        };
        let locked = f.lock().is_ok();
        let _ = self.tail.catch_up(f);
        if locked {
            let _ = f.unlock();
        }
        for mut ev in std::mem::take(&mut self.tail.others) {
            let key = ev["k"].as_str().unwrap_or("").to_string();
            let kind = ev["kind"].as_str().unwrap_or("");
            let theirs = kind == "ask.answered" || crate::people::KINDS.contains(&kind);
            if !theirs || self.by_key.contains_key(&key) {
                continue;
            }
            self.seq += 1;
            ev["seq"] = json!(self.seq);
            self.by_key.insert(key, self.events.len());
            self.apply(&ev);
            self.events.push(ev);
        }
    }

    /// Records a human's answer to a pending question.
    pub fn record_answer(
        &mut self,
        id: &str,
        answer: &str,
        value: Option<Value>,
        role: &str,
    ) -> Result<(), String> {
        self.record_answer_as(id, answer, value, role, None)
    }

    /// Who began the run: the person it names, else the role. Two answers
    /// are by one person when this is the same word.
    pub fn starter(&self) -> String {
        self.events
            .first()
            .filter(|e| e["kind"] == "run.started")
            .map(|e| {
                e["data"]["who"]
                    .as_str()
                    .or(e["data"]["by"].as_str())
                    .unwrap_or("")
                    .to_string()
            })
            .unwrap_or_default()
    }

    /// The same, as a role and a name: `{"by": role, "who": name}`, and
    /// whether a person began it (`"own"`): not one that a schedule, a signal
    /// or another run began, whose role is what the program says it is.
    pub fn began(&self) -> Value {
        let first = self.events.first().filter(|e| e["kind"] == "run.started");
        let Some(d) = first.map(|e| &e["data"]) else {
            return json!({"by": "", "own": false});
        };
        json!({"by": d["by"], "who": d["who"], "own": d["origin"].is_null()})
    }

    /// Whether this person is known to be another than the one who began
    /// the run, and why not.
    pub fn not_the_starter(&self, me: &Person) -> Result<(), String> {
        let began = self.began();
        let first = Person::of(&began);
        match me.beside(&first) {
            Told::Another => Ok(()),
            Told::Unknown if began["own"] == false => Ok(()),
            Told::Same => Err(format!(
                "`{}` began this run and may not approve its call (the policy says `not starter`): someone else must say yes",
                me.name()
            )),
            Told::Unknown if me.who.is_empty() => Err(format!(
                "`{}` began this run, and the policy says `not starter`: say who you are (`who`), or nobody can tell that you are somebody else",
                first.name()
            )),
            Told::Unknown => Err(format!(
                "this run was begun as `{}` by someone who gave no name, who may be `{}`, and the policy says `not starter`: a run is begun with a name (`who`) for another of its role to approve its calls",
                first.role, me.who
            )),
        }
    }

    /// The people who said yes to the questions of one call (the seats of
    /// one `quorum`, or the questions two lines of the policy put of it),
    /// each as `{"by": role, "who": name}`.
    pub fn approvers(&self, group: &str) -> Vec<Value> {
        let ids: Vec<&str> = self
            .of_kind("ask.waiting")
            .filter(|e| e["data"]["context"]["duty"]["group"] == group)
            .filter_map(|e| e["data"]["id"].as_str())
            .collect();
        self.of_kind("ask.answered")
            .filter(|e| e["data"]["answer"] == "approve")
            .filter(|e| e["data"]["id"].as_str().is_some_and(|i| ids.contains(&i)))
            .map(|e| json!({"by": e["data"]["by"], "who": e["data"]["who"]}))
            .collect()
    }

    /// As `record_answer`, by a person with a name of their own: `who`.
    /// Without one the person is the role. A question that separates duties
    /// (`not starter`, a `quorum`) refuses a yes from someone who may not
    /// give it, and says why.
    pub fn record_answer_as(
        &mut self,
        id: &str,
        answer: &str,
        value: Option<Value>,
        role: &str,
        who: Option<&str>,
    ) -> Result<(), String> {
        self.record_answer_edited(id, answer, value, None, role, who)
    }

    /// As `record_answer_as`; `edits`: the inputs of a queued call its
    /// approver changed (`runtime::queued`). Taken with a yes to a question
    /// that says it takes them (`context.edits`), and never let go in
    /// silence: a yes given with edits the question does not take is refused,
    /// or the call would go out as the person did not want it.
    pub fn record_answer_edited(
        &mut self,
        id: &str,
        answer: &str,
        value: Option<Value>,
        edits: Option<&Value>,
        role: &str,
        who: Option<&str>,
    ) -> Result<(), String> {
        let me = Person::new(role, who);
        let pending = self.pending();
        let Some(ask) = pending.iter().find(|e| e["data"]["id"] == id) else {
            if let Some(who) = self.cancelled() {
                return Err(format!(
                    "nothing is waiting under `{id}`: the run was {}",
                    who.told()
                ));
            }
            let behind = &self.behind;
            if self
                .events
                .iter()
                .any(|e| e["kind"] == "ask.waiting" && e["data"]["id"] == id && behind.holds(e))
            {
                return Err(format!(
                    "nothing is waiting under `{id}`: the run went on without it, and the question was withdrawn: another way of its `race` came in first, the block it is in ended (`first`, `while`, `once`, `stop`), or a step beside it failed"
                ));
            }
            let open: Vec<&str> = pending
                .iter()
                .filter_map(|e| e["data"]["id"].as_str())
                .collect();
            let hint = match open[..] {
                [] => "nothing waits now".to_string(),
                _ => format!("Waiting now: {}", open.join(", ")),
            };
            return Err(format!(
                "nothing is waiting under `{id}`: a question is answered by its `id`, the address of the step that asks. {hint}"
            ));
        };
        let d = &ask["data"];
        crate::people::may_decide(d, &me)?;
        crate::people::may_answer(d, &me)?;
        if d["suspended"].is_u64() && d["at_will"] == true {
            return Err(format!(
                "this question was laid aside by {}, and waits: it is answered once they, or another who may, let it go on (`resume`)",
                d["stopped_by"].as_str().unwrap_or("another")
            ));
        }
        // A question answered in words (`provide`) also takes a person's `reject`: they
        // decline to answer it, and the step ends as a refused approval does. Not offered in
        // its `choices`, so a host that reads them as the words to pick is unchanged; the
        // question says it takes one (`context.declines`).
        let may_decline = d["choices"] == json!(["provide"]) && d["context"]["declines"] == true;
        let declined = may_decline && answer == "reject";
        if !declined
            && !d["choices"]
                .as_array()
                .is_some_and(|c| c.iter().any(|x| x == answer))
        {
            return Err(format!(
                "`{answer}` is not offered here: choose {}{}",
                list(&d["choices"]),
                if may_decline {
                    ", or `reject` to decline to answer"
                } else {
                    ""
                }
            ));
        }
        let mut value = value;
        let mut given = None;
        if answer == "provide" {
            let was = as_it_was(ask);
            let whole = on_the_draft(d, &was["data"], value.as_ref())?;
            if let Some(whole) = whole.filter(|w| Some(w) != value.as_ref()) {
                given = Some(value.replace(whole));
            }
            let all = value.as_ref().ok_or("`provide` needs a value")?;
            fits_question(&d["context"], all)?;
        }
        if edits.is_some() {
            if answer != "approve" {
                return Err(format!(
                    "`edits` goes with `approve`, not `{answer}`: they change the call that is made"
                ));
            }
            if d["context"]["edits"] != true {
                return Err(
                    "this question takes no edits: only a queued call that waits for one person's yes may be changed by them, where the policy does not say `queued as asked`. Approve it as it was asked, or reject it"
                        .into(),
                );
            }
        }
        // Separation of duties: a yes from the person who began the run, or
        // from one who already said yes to this call, is not taken.
        let duty = &d["context"]["duty"];
        if answer == "approve" && duty.is_object() {
            if duty["not_starter"] == true {
                self.not_the_starter(&me)?;
            }
            let group = duty["group"].as_str().unwrap_or("");
            for before in self.approvers(group) {
                let first = Person::of(&before);
                match me.beside(&first) {
                    Told::Another => {}
                    Told::Same => {
                        return Err(format!(
                            "`{}` already said yes to this call: the policy asks for different people (`quorum {} of ...`)",
                            me.name(),
                            duty["of"]
                        ))
                    }
                    Told::Unknown => {
                        return Err(format!(
                            "`{}` already said yes to this call, and the policy asks for different people (`quorum {} of ...`): {}",
                            first.name(),
                            duty["of"],
                            match me.who.is_empty() {
                                true => "say who you are (`who`)".to_string(),
                                false => format!("they gave no name, and may be `{}`", me.who),
                            }
                        ))
                    }
                }
            }
        }
        // An approval and a failure question can share a step and an index.
        let n = key_of(&[id]).wrapping_add(d["n"].as_u64().unwrap_or(0) as u32);
        let (addr, path) = (
            ask["addr"].as_str().unwrap_or("").to_string(),
            ask["path"].as_str().unwrap_or("").to_string(),
        );
        // Keyed by the question, not by this process's walk of the plan.
        self.ord.remove(&format!("{addr}|ask.answered|{n}"));
        self.emit(&addr, &path, "ask.answered", n, {
            let mut data = json!({"id": id, "answer": answer, "value": value, "by": role});
            if !me.who.is_empty() {
                data["who"] = json!(me.who);
            }
            if let Some(e) = edits {
                data["edits"] = e.clone();
            }
            // What they said of it, where the rest is the draft's.
            if let Some(said) = given {
                data["given"] = json!(said);
            }
            data
        });
        self.written()?;
        // A run at work that waits for it beside is told.
        crate::inbox::ring();
        Ok(())
    }

    /// The workflow this is a run of.
    pub fn workflow_name(&self) -> Option<&str> {
        self.events.first()?["data"]["workflow"].as_str()
    }

    /// The asks nobody has answered yet.
    pub fn pending(&self) -> Vec<Value> {
        self.pending_of(|_| true)
    }

    /// A question put before its turn (`early: yes`), whose workflow ended
    /// without coming to it.
    fn never_came_to(&self, ask: &Value) -> bool {
        let of = ask["addr"].as_str().and_then(|a| a.rsplit_once('.'));
        let over = |at: &str| {
            let ends = ["workflow.done", "workflow.failed"];
            ends.iter().any(|k| self.recorded(at, k, 0).is_some())
        };
        ask["data"]["context"]["early"] == true && of.is_some_and(|(at, _)| over(at))
    }

    /// Whether the run came to a question that was put before its turn.
    fn reached(&self, addr: &str) -> bool {
        self.recorded(addr, "ask.reached", 0).is_some()
    }

    /// Whose time ran out, `timeout 1m then abort`: the run may go on past
    /// the workflow, or the item, that failed of it.
    fn ran_out(&self, ask: &Value) -> bool {
        let at = ask["addr"].as_str().unwrap_or("");
        let id = ask["data"]["id"].as_str().unwrap_or(at);
        let out = self.recorded(at, "ask.timeout", key_of(&[id]));
        out.is_some_and(|e| e["data"]["over"] == true)
    }

    /// Those of them that were put at one of these places.
    pub fn pending_of(&self, of: impl Fn(&str) -> bool) -> Vec<Value> {
        self.open_among(self.of_kind("ask.waiting").collect(), of)
    }

    /// The same, of those whose address begins so: the others are not read.
    pub fn pending_at<'p>(
        &self,
        with: impl Iterator<Item = &'p str>,
        of: impl Fn(&str) -> bool,
    ) -> Vec<Value> {
        let all = self.beginning(with).into_iter().map(|(_, e)| e);
        self.open_among(all.filter(|e| e["kind"] == "ask.waiting").collect(), of)
    }

    fn open_among(&self, asked: Vec<&Value>, of: impl Fn(&str) -> bool) -> Vec<Value> {
        // A run that has ended asks nothing more, whatever was open when it did.
        if self.over().is_some() {
            return vec![];
        }
        let open = |e: &&Value| {
            let d = &e["data"];
            of(e["addr"].as_str().unwrap_or(""))
                && d["n"].as_u64().unwrap_or(0) as usize
                    >= self.answer_count(d["id"].as_str().unwrap_or(""))
        };
        if !asked.iter().any(open) {
            return vec![];
        }
        // What was done with each since it was put, gone through once however
        // many are open.
        let hands = crate::people::hands(self);
        // What the losers of a race asked is asked no more.
        let behind = &self.behind;
        asked
            .into_iter()
            .filter(open)
            .filter(|e| !behind.holds(e) && !self.never_came_to(e) && !self.ran_out(e))
            .cloned()
            .map(|mut e| {
                // Asked again, because what was answered was not a value of
                // the type it asks for: it says why.
                let why = self
                    .recorded(
                        e["addr"].as_str().unwrap_or(""),
                        "output.rejected",
                        e["data"]["n"].as_u64().unwrap_or(0) as u32,
                    )
                    .filter(|_| e["data"]["n"].as_u64().unwrap_or(0) > 0)
                    .map(|r| r["data"]["reason"].clone());
                if let Some(why) = why {
                    e["data"]["not_taken"] = why;
                }
                // The run has come to it since: it is its turn.
                if self.reached(e["addr"].as_str().unwrap_or("")) {
                    e["data"]["context"]["early"] = json!(false);
                }
                crate::people::in_hand(&hands, &mut e);
                e
            })
            .collect()
    }
}

/// What a `run.cancelled` line says.
fn stopped(e: &Value) -> crate::host::Stopped {
    crate::host::Stopped::read(&e["data"])
}

/// Which attempt of its step an event is of, counted from 0: its key says.
pub fn try_of(ev: &Value) -> u32 {
    let of = ev["k"].as_str().and_then(|k| k.rsplit('|').nth(1));
    of.and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// An event with the keys that were taken out of it as it was written, where
/// they were (`redact::take_out`): what the run had, for the run to go on
/// from. What is shown to anybody is the event itself.
pub fn as_it_was(ev: &Value) -> std::borrow::Cow<'_, Value> {
    let Some(places) = ev["keys"].as_array() else {
        return std::borrow::Cow::Borrowed(ev);
    };
    let mut whole = ev.clone();
    crate::redact::put_back(&mut whole["data"], places);
    std::borrow::Cow::Owned(whole)
}

/// One journal, held by every part of a run that works at the same time.
/// Each call takes the journal for itself for its own length: lines are
/// written whole and in one order, whoever writes them.
#[derive(Clone)]
pub struct Shared(
    std::sync::Arc<std::sync::Mutex<Journal>>,
    crate::redact::Theirs,
    /// The parts of the run this one stands in, that may be walked again.
    Vec<Walk>,
);

/// What one part of a run said since it was begun, place by place, and how
/// often: walked again, it says the same at the same places, which are then
/// known for what they are, while the rest of the run goes on from where it
/// is.
#[derive(Clone, Default)]
pub struct Walk(std::sync::Arc<std::sync::Mutex<HashMap<String, u32>>>);

impl Walk {
    fn said(&self) -> std::sync::MutexGuard<'_, HashMap<String, u32>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a thread of a run unwinds with once nothing more can be written.
struct CutOff;

/// Plays a part of a run in this thread, up to where nothing more of it can be
/// written, if that comes: the run is then as if its process had ended there.
/// None: it came.
pub(crate) fn lane<T>(f: impl FnOnce() -> T) -> Option<T> {
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(out) => Some(out),
        Err(e) if e.is::<CutOff>() => None,
        Err(e) => resume_unwind(e),
    }
}

impl Shared {
    /// Nothing is done past what could not be written: this thread ends here,
    /// as its run does, for a reason that is the machine's and not the
    /// program's. Played again, the run goes on from what is on record.
    pub(crate) fn or_leave(&self) {
        let cut = self.with(|j| j.leaves && j.broken.is_some());
        if cut && !std::thread::panicking() {
            std::panic::resume_unwind(Box::new(CutOff));
        }
    }
    /// The same, where it is a file beside the journal that failed it.
    pub(crate) fn cut_off(&self, why: &str) {
        self.with(|j| {
            j.broken.get_or_insert_with(|| why.to_string());
        });
        self.or_leave();
    }
    /// Something is about to leave the run: what it did is on the disk first,
    /// or the run is held there.
    pub(crate) fn settle(&self) {
        // Flushed with the journal let go of: the others write on meanwhile.
        if let Some(Err(why)) = self.with(|j| j.loose()).map(|l| l.settle()) {
            self.cut_off(&why);
        }
    }
    pub fn folder(&self) -> Option<std::path::PathBuf> {
        self.with(|j| j.folder())
    }

    pub fn new(j: Journal) -> Shared {
        let theirs = crate::redact::Theirs::now();
        Shared(
            std::sync::Arc::new(std::sync::Mutex::new(j)),
            theirs,
            vec![],
        )
    }
    /// The same journal, for a part of the run that may be walked again.
    pub fn walking(&self, walk: &Walk) -> Shared {
        let mut own = self.clone();
        own.2.push(walk.clone());
        own
    }
    /// That part is walked again, from its beginning.
    pub fn walk_again(&self, walk: &Walk) {
        let said = std::mem::take(&mut *walk.said());
        let less = |all: &mut HashMap<String, u32>| {
            for (base, times) in &said {
                if let Some(n) = all.get_mut(base) {
                    *n = n.saturating_sub(*times);
                }
            }
        };
        self.with(|j| {
            less(&mut j.ord);
            self.2.iter().for_each(|w| less(&mut w.said()));
        });
    }
    /// An event is said in the parts this one stands in.
    pub fn counted(&self, addr: &str, kind: &str, n: u32) {
        for w in &self.2 {
            *w.said().entry(format!("{addr}|{kind}|{n}")).or_default() += 1;
        }
    }
    pub fn with<T>(&self, f: impl FnOnce(&mut Journal) -> T) -> T {
        self.1.here();
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
    /// The journal back, once nothing else holds it.
    pub fn into_inner(self) -> Journal {
        match std::sync::Arc::try_unwrap(self.0) {
            Ok(m) => m.into_inner().unwrap_or_else(|e| e.into_inner()),
            Err(_) => panic!("the journal is still shared"),
        }
    }
    pub fn emit(&self, addr: &str, path: &str, kind: &str, n: u32, data: Value) -> bool {
        self.with(|j| {
            self.counted(addr, kind, n);
            j.emit(addr, path, kind, n, data)
        })
    }
    pub fn done(&self, addr: &str) -> Option<Value> {
        self.with(|j| j.done(addr))
    }
    pub fn failed(&self, addr: &str) -> u32 {
        self.with(|j| j.failed(addr))
    }
    pub fn unanswered(&self, addr: &str, agent: &str) -> u32 {
        self.with(|j| j.unanswered(addr, agent))
    }
    pub fn recorded(&self, addr: &str, kind: &str, n: u32) -> Option<Value> {
        self.with(|j| j.recorded(addr, kind, n))
    }
    pub fn done_event(&self, addr: &str) -> Option<Value> {
        self.with(|j| j.done_event(addr))
    }
    pub fn started(&self, addr: &str) -> u32 {
        self.with(|j| j.started(addr))
    }
    pub fn interrupted(&self, addr: &str) -> u32 {
        self.with(|j| j.interrupted(addr))
    }
    pub fn resumed(&self, addr: &str) -> u32 {
        self.with(|j| j.resumed(addr))
    }
    pub fn handed(&self, addr: &str) -> u32 {
        self.with(|j| j.handed(addr))
    }
    pub fn paused(&self, addr: &str) -> bool {
        self.with(|j| j.paused(addr))
    }
    pub fn write_past(&self, addr: &str, n: u32) {
        self.with(|j| j.write_past(addr, n))
    }
    pub fn cost(&self, addr: &str) -> i64 {
        self.with(|j| j.cost(addr))
    }
    pub fn ms(&self, addr: &str) -> i64 {
        self.with(|j| j.ms(addr))
    }
    pub fn answer(&self, id: &str, idx: u32) -> Option<Value> {
        self.with(|j| j.answer(id, idx))
    }
    pub fn last_error(&self, addr: &str) -> String {
        self.with(|j| j.last_error(addr))
    }
    pub fn fail_kinds(&self, addr: &str) -> Vec<String> {
        self.with(|j| j.fail_kinds(addr))
    }
    pub fn last_failure(&self, addr: &str) -> Value {
        self.with(|j| j.last_failure(addr))
    }
    pub fn tool_broken(&self, full: &str, now: u64) -> Option<String> {
        self.with(|j| j.tool_broken(full, now))
    }
    pub fn errors(&self, addr: &str) -> Vec<String> {
        self.with(|j| j.errors(addr))
    }
    pub fn spent(&self, currency: &str) -> (i64, i64) {
        self.with(|j| j.spent(currency))
    }
    pub fn tokens(&self) -> (i64, i64) {
        self.with(|j| j.tokens())
    }
    pub fn calls_to(&self, pattern: &str, but: &str) -> i64 {
        self.with(|j| j.calls_to(pattern, but))
    }
    pub fn total_of(&self, tool: &str, input: &str, but: &str, money: &Option<String>) -> i64 {
        self.with(|j| j.total_of(tool, input, but, money))
    }
    pub fn approvals(&self, addr: &str) -> Vec<Approval> {
        self.with(|j| j.approvals(addr))
    }
    pub fn newly_answered(&self, addr: &str) -> bool {
        self.with(|j| j.newly_answered(addr))
    }
    /// Says the run is still being played, when nothing is being written:
    /// a long wait must not look like a player that went away.
    pub fn beat(&self) {
        self.with(|j| {
            if let Some(h) = &j.held {
                h.beat();
            }
        })
    }
    pub fn time_out(&self, id: &str) {
        self.with(|j| j.time_out(id))
    }
    pub fn waiting_since(&self, id: &str) -> Option<u64> {
        self.with(|j| j.waiting_since(id))
    }
    pub fn pending(&self) -> Vec<Value> {
        self.with(|j| j.pending())
    }
    pub fn broken(&self) -> Option<String> {
        self.with(|j| j.stuck())
    }
    pub fn emit_event(
        &self,
        addr: &str,
        path: &str,
        kind: &str,
        n: u32,
        data: Value,
    ) -> Option<Value> {
        self.with(|j| {
            self.counted(addr, kind, n);
            j.emit_event(addr, path, kind, n, data)
        })
    }
}

/// A number that stands for these words in an event's key. Events are told
/// apart by what they are about, never by how many a process happened to write
/// before them: a resumed run does not walk the same road as the first.
/// Whether this ends an attempt that was refused: in this run, or in the one
/// it goes on from (`fork --failed`).
/// (An attempt whose model could not be had was not refused: the next one goes
/// on from its last turn, `goes_on`.)
pub fn fell(e: &Value) -> bool {
    e["kind"] == "task.attempt_failed" && e["data"]["goes_on"].is_null()
        || e["kind"] == "task.attempt_interrupted" && e["data"]["failed"] == true
}

/// Whether this ends the conversation an attempt of `agent` could go on in:
/// an attempt that fell, or one that another agent was to go on from.
pub fn ended(e: &Value, agent: &str) -> bool {
    fell(e)
        || e["kind"] == "task.handed"
        || e["kind"] == "task.attempt_failed" && e["data"]["goes_on"] != agent
}

pub fn key_of(parts: &[&str]) -> u32 {
    let mut h: u32 = 2166136261;
    for part in parts {
        for b in part.bytes().chain([0]) {
            h = (h ^ b as u32).wrapping_mul(16777619);
        }
    }
    h
}

/// What a step did to a note or a figure: `= 3`, `+= 2`, and `-= 2` for a
/// number below zero that was added.
fn changed(d: &Value, (more, less): (&str, &str)) -> String {
    let by = short(&d["value"], 40);
    match (d["add"] == true, by.strip_prefix('-')) {
        (true, Some(by)) if d["value"].is_number() => format!("{less} {by}"),
        (true, _) => format!("{more} {by}"),
        (false, _) => format!("= {by}"),
    }
}

/// A value as it is told beside what holds it whole: its long texts and its
/// long lists cut, with how long they are.
pub fn brief(v: &Value) -> Value {
    const TEXT: usize = 500;
    const ITEMS: usize = 20;
    match v {
        Value::String(s) => match s.char_indices().nth(TEXT) {
            Some((i, _)) => json!(format!("{}… ({} characters)", &s[..i], s.chars().count())),
            None => v.clone(),
        },
        Value::Array(all) => {
            let mut some: Vec<Value> = all.iter().take(ITEMS).map(brief).collect();
            if all.len() > ITEMS {
                some.push(json!(format!("… ({} items)", all.len())));
            }
            Value::Array(some)
        }
        Value::Object(all) => {
            let mut some: serde_json::Map<String, Value> = (all.iter().take(2 * ITEMS))
                .map(|(k, x)| (k.clone(), brief(x)))
                .collect();
            if all.len() > 2 * ITEMS {
                some.insert("…".into(), json!(format!("({} in all)", all.len())));
            }
            Value::Object(some)
        }
        _ => v.clone(),
    }
}

/// The model a `turn.asked` was put to, in a word: of the hub, the last part
/// of its repository's name.
pub fn asked_model(d: &Value) -> &str {
    let of = |k: &str| d[k].as_str().filter(|m| !m.is_empty());
    let repo = of("repo").and_then(|r| r.rsplit('/').next());
    repo.or(of("model")).unwrap_or("")
}

pub fn fmt_event(ev: &Value) -> String {
    let d = &ev["data"];
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let words = |v: &Value| {
        let all: Vec<&str> = v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        all.join(", ")
    };
    // Those a `hold` asked for: all of them, or any one of them.
    let locks = |d: &Value| match d["any"] == true {
        true => words(&d["locks"]).replace(", ", " or "),
        false => words(&d["locks"]),
    };
    // The runs a wait read, as they stood when it ended.
    let runs_seen = |d: &Value| {
        let all = d["runs"].as_array().into_iter().flatten();
        let said = |r: &Value| {
            format!(
                "{}({}) is {}",
                s(&r["workflow"]),
                r["which"],
                s(&r["state"])
            )
        };
        all.map(said).collect::<Vec<_>>().join(", ")
    };
    let kind = s(&ev["kind"]);
    let detail = match kind.as_str() {
        // A program with no roles is run by nobody in particular.
        "run.started" => format!(
            "{}{}  plan {}{}",
            s(&d["workflow"]),
            match s(&d["by"]) {
                by if by.is_empty() => String::new(),
                by => format!(" by {by}"),
            },
            short(&ev["plan"], 12),
            d["trials"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(t, took)| format!("  trial {t}: {}", s(&took["agent"])))
                .collect::<String>()
        ),
        "run.done" => short(&d["output"], 70),
        "task.started" => format!("attempt {}  agent {}", d["attempt"], s(&d["agent"])),
        "tool.called" => format!("{}({})", s(&d["tool"]), short(&d["args"], 50)),
        "tools.together" => words(&d["tools"]),
        "signal.sent" => format!("{}  by {}", s(&d["signal"]), words(&d["to"])),
        "signal.unsent" => match d["kind"].as_str() {
            Some(kind) => format!("{kind}: {}", s(&d["reason"])),
            None => s(&d["reason"]),
        },
        "signal.emitted" => format!(
            "{}  -> {}",
            short(&d["value"], 60),
            d["begun"]
                .as_array()
                .map(
                    |b| if let (true, Some(no)) = (b.is_empty(), d["refused"][0].as_object()) {
                        let text = |k: &str| no.get(k).and_then(|v| v.as_str()).unwrap_or("");
                        format!("`{}` does not begin: {}", text("workflow"), text("why"))
                    } else if b.is_empty() {
                        "nobody listens".to_string()
                    } else {
                        b.iter()
                            .filter_map(|x| x["workflow"].as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                )
                .unwrap_or_default()
        ),
        "metric.posted" => format!("{} -> now {}", changed(d, ("+", "-")), short(&d["now"], 40)),
        "run.shown" => short(&d["value"], 80),
        "run.looked" => format!(
            "{}({}): {}{}",
            s(&d["workflow"]),
            short(&d["which"], 40),
            s(&d["status"]["state"]),
            match d["status"]["shown"].is_null() {
                true => String::new(),
                false => format!(", shows {}", short(&d["status"]["shown"], 60)),
            }
        ),
        "runs.stopped" => format!(
            "every {}: {} {}",
            s(&d["workflow"]),
            d["runs"].as_array().map_or(0, Vec::len),
            short(&d["reason"], 60)
        ),
        "run.stopped" | "run.spoken" => format!(
            "{}({}) {}{}",
            s(&d["workflow"]),
            short(&d["which"], 40),
            short(
                if d["text"].is_null() {
                    &d["reason"]
                } else {
                    &d["text"]
                },
                60
            ),
            match (d["heard"] == true, kind.as_str()) {
                (true, _) => "",
                (_, "run.stopped") => ": it was not going on",
                _ => ": nobody was there to hear",
            }
        ),
        "note.written" => format!(
            "{} {} -> now {} (version {})",
            s(&d["note"]),
            match d["back"] == true {
                true => "put back".to_string(),
                false => changed(d, ("+=", "-=")),
            },
            match &d["items"] {
                Value::Number(n) => format!("a list of {n}"),
                _ => short(&d["now"], 40),
            },
            d["version"]
        ),
        "memory.read" => format!(
            "{} {}: version {}{}",
            s(&d["memory"]),
            s(&d["key"]),
            d["version"],
            if d["cached"] == true {
                " (as this run had it)"
            } else {
                ""
            }
        ),
        "memory.written" => format!(
            "{} {}:{} now version {}",
            s(&d["memory"]),
            s(&d["key"]),
            if d["back"] == true { " put back," } else { "" },
            d["version"]
        ),
        "memory.forgotten" => format!(
            "{} {}{}",
            s(&d["memory"]),
            s(&d["key"]),
            if d["existed"] == true {
                ""
            } else {
                ": nothing was kept of it"
            }
        ),
        "memory.recalled" => format!(
            "{}: {} subject(s){}{} ({})",
            s(&d["memory"]),
            d["subjects"].as_array().map(|c| c.len()).unwrap_or(0),
            match d["of"].as_u64() {
                Some(n) => format!(" of {n}, the others left out (`top`)"),
                None => String::new(),
            },
            match d["query"].is_null() {
                true => String::new(),
                false => format!(" nearest \"{}\"", short(&d["query"], 40)),
            },
            d["subjects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x["key"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        "knowledge.retrieved" => format!(
            "{}: {} passage(s) for \"{}\"",
            s(&d["source"]),
            d["chunks"].as_array().map(|c| c.len()).unwrap_or(0),
            short(&d["query"], 40)
        ),
        "lock.waiting" => format!("{}: {}", locks(d), crate::lock::who(&d["by"])),
        "lock.taken" if d["around"] == true => format!("{}: held around it already", locks(d)),
        "lock.taken" => match d["notes"].as_object().filter(|n| !n.is_empty()) {
            Some(n) => {
                let names: Vec<&str> = n.keys().map(String::as_str).collect();
                format!("{}, {} read again", locks(d), names.join(", "))
            }
            None => locks(d),
        },
        "notes.read" => d["shared"]
            .as_object()
            .map(|o| o.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default(),
        "undo.begun" => format!(
            "{} thing(s) to put right: {}",
            d["of"],
            short(&d["why"], 160)
        ),
        "undo.failed" => short(&d["reason"], 160),
        "until.waiting" if d["connect"].is_object() => format!(
            "{} signs in to {}, at most {}",
            s(&d["connect"]["for"]),
            s(&d["connect"]["set"]),
            s(&d["for"])
        ),
        "until.waiting" => format!("until {}, at most {}", s(&d["cond"]), s(&d["for"])),
        "account.asked" => format!("{} to sign in to {}", s(&d["for"]), s(&d["set"])),
        "until.held" if d["runs"].is_array() => runs_seen(d),
        "until.timeout" if d["runs"].is_array() => {
            format!(
                "it did not hold within {}: {}",
                s(&d["after"]),
                runs_seen(d)
            )
        }
        "until.timeout" => format!("it did not hold within {}", s(&d["after"])),
        "lock.timeout" if d["none"] == true => "there was none to choose from".to_string(),
        "lock.timeout" => format!("{}: not had within {}", locks(d), s(&d["within"])),
        "lock.released" if d["lost"] == true => {
            format!("{}: held no more when the run came back", locks(d))
        }
        "lock.released" | "lock.kept" if d["unsaid"].is_string() => {
            format!(
                "{}: done with, and held until that can be said: {}",
                locks(d),
                s(&d["unsaid"])
            )
        }
        "lock.released" if d["failed"].is_string() => {
            format!("{}: its steps failed", locks(d))
        }
        "lock.released" if d["around"] == true => format!("{}: held on, around it", locks(d)),
        "lock.released" => locks(d),
        "figures.read" => {
            let all = d["figures"].as_object().into_iter().flatten();
            let all: Vec<String> = all.map(|(k, v)| format!("{k} = {v}")).collect();
            all.join(", ")
        }
        "uuid.made" | "now.read" | "run.named" | "env.read" | "text.sealed" | "text.signed" => {
            s(&d["value"])
        }
        "version.read" => s(&d["value"]).chars().take(12).collect(),
        "events.counted" | "random.drawn" | "turn.given" | "least.given" | "worked.counted"
        | "present.read" | "text.unsealed" | "mark.checked" => match &d["value"] {
            Value::String(s) => s.clone(),
            Value::Array(all) => format!("of {}", all.len()),
            v => v.to_string(),
        },
        "mandate.signed" => format!(
            "{} for checkout {}: {}",
            s(&d["total"]),
            s(&d["checkout"]),
            s(&d["state"])
        ),
        "payment.signed" => format!("{} to {}: {}", s(&d["paid"]), s(&d["to"]), s(&d["state"])),
        crate::changing::KIND => s(&d["path"]),
        "tool.resent" => format!(
            "{} sent {} times: {}",
            s(&d["tool"]),
            d["times"],
            s(&d["why"])
        ),
        "queue.put" => format!(
            "{} {}: {}{}",
            s(&d["queue"]),
            s(&d["id"]),
            s(&d["state"]),
            match d["created"] == true {
                true => "",
                false if d["replaced"] == true => " (found again, and replaced)",
                false if d["newer"] == true => " (found again, and replaced once its run lets go)",
                false => " (found again)",
            }
        ),
        "queue.taken" => format!(
            "{}: took {}, {} waiting{}",
            s(&d["queue"]),
            d["items"].as_array().map(|i| i.len()).unwrap_or(0),
            d["waiting"],
            match d["others"].as_u64() {
                Some(n) => format!(", {n} not asked for"),
                None => String::new(),
            }
        ),
        "queue.aside" => format!(
            "{} {}: set aside after {} failed run(s) ({})",
            s(&d["queue"]),
            s(&d["id"]),
            d["failed"],
            short(&d["why"], 100)
        ),
        "queue.released" => {
            let list = |k: &str| {
                let all = d[k].as_array().into_iter().flatten();
                let all = all.map(|i| format!("{} {}", s(&i["queue"]), s(&i["id"])));
                all.collect::<Vec<_>>().join(", ")
            };
            let mut parts = vec![];
            for (k, what) in [
                ("items", "back"),
                ("failed", "waits, and is tried again later"),
            ] {
                let its = list(k);
                if !its.is_empty() {
                    parts.push(format!("{its}: {what}"));
                }
            }
            format!("{} ({})", parts.join("; "), short(&d["why"], 80))
        }
        "queue.marked" => format!(
            "{} {}: marked {}",
            s(&d["queue"]),
            s(&d["id"]),
            short(&d["work"], 80)
        ),
        "queue.handed" => format!(
            "{} {}: handed to {}{}",
            s(&d["from"]),
            s(&d["id"]),
            s(&d["queue"]),
            if d["handed"] == true {
                ""
            } else {
                " (it had it already)"
            }
        ),
        "queue.refused" => format!(
            "{} {}: refused ({})",
            s(&d["queue"]),
            s(&d["id"]),
            short(&d["reason"], 60)
        ),
        "queue.counted" => format!("{}: {}", s(&d["queue"]), short(&d["figures"], 100)),
        "queue.looked" => format!(
            "{} {}: {}{}",
            s(&d["queue"]),
            s(&d["id"]),
            s(&d["status"]["state"]),
            match d["status"]["by"].as_str() {
                Some(b) if !b.is_empty() => format!(" (by {b})"),
                _ => String::new(),
            }
        ),
        "together.kept" => {
            let many = |n: &Value, one: &str| match n.as_u64().unwrap_or(0) {
                1 => format!("1 {one}"),
                n => format!("{n} {one}s"),
            };
            format!(
                "{} kept as one, {} to say",
                many(&d["changes"], "change"),
                many(&d["signals"], "signal")
            )
        }
        "queue.closed" => format!(
            "{} {}: {}{}",
            s(&d["queue"]),
            s(&d["id"]),
            s(&d["state"]),
            match d["reason"].as_str() {
                Some(r) if !r.is_empty() => format!(" ({})", short(&d["reason"], 60)),
                _ => String::new(),
            }
        ),
        "said" => match d["name"].as_str() {
            Some(name) => format!("{name}: {}", s(&d["text"])),
            None => s(&d["text"]),
        },
        "wait.started" => match s(&d["for"]) {
            up_to if up_to.starts_with("until ") => up_to,
            long if d["limit"] == true => format!("the steps beside it have {long}"),
            long => format!("for {long}"),
        },
        "when.began" => format!(
            "{}: {} {}",
            short(&d["when"], 60),
            short(&d["workflow"], 40),
            match (d["refused"].as_str(), d["lives"].as_str()) {
                (Some(why), _) => format!("does not begin ({why})"),
                (_, Some(run)) => format!("has a run already, {run}"),
                _ => format!("begun on its own as {}", short(&d["run"], 60)),
            }
        ),
        "run.spawned" if d["again"].is_u64() => format!(
            "{} begins again: {} goes on in this run's place",
            short(&d["workflow"], 40),
            short(&d["child"], 60)
        ),
        "run.spawned" => format!(
            "{} begun on its own as {}",
            short(&d["workflow"], 40),
            short(&d["child"], 60)
        ),
        "turn.asked" => {
            let of = match asked_model(d) {
                "" => s(&d["agent"]),
                m => format!("{} ({m})", s(&d["agent"])),
            };
            match d["what"].as_str() {
                Some("hear") => format!("{of}: what {} says", s(&d["file"])),
                Some("pick") => format!("{of}: which of {} candidates", d["candidates"]),
                Some(_) => format!("{of}: its verdict"),
                None => format!("turn {} of {of}", d["turn"]),
            }
        }
        "agent.turn" if d["pick"].is_u64() => {
            let by = d["agent"]
                .as_str()
                .map(|a| format!(" by {a}"))
                .unwrap_or_default();
            format!(
                "pick{by}: candidate {}  ({})",
                d["pick"],
                short(&d["why"], 40)
            )
        }
        "judge.sampled" => format!("{}: {}", s(&d["decision"]), short(&d["why"], 70)),
        "fail.given" => short(&d["reason"], 90),
        "candidate.dropped" => format!("candidate {}: {}", d["candidate"], short(&d["reason"], 70)),
        "candidate.picked" => format!(
            "candidate {} of {}: {}",
            d["choice"],
            d["candidates"],
            short(&d["why"], 60)
        ),
        "task.candidate" => format!("candidate {} of {}", d["candidate"], d["of"]),
        "agent.turn" if d["judge"] == true => {
            let by = d["agent"]
                .as_str()
                .map(|a| format!(" by {a}"))
                .unwrap_or_default();
            format!("judge{by}: {}  ({})", short(&d["text"], 40), d["verdict"])
        }
        "judge.voted" if d["cascade"] == true => format!(
            "cascade of {}, decided by {}: {}",
            d["judges"],
            s(&d["decided_by"]),
            if d["passed"] == true {
                "passed"
            } else {
                "refused"
            }
        ),
        "judge.voted" => format!(
            "{} of {} (quorum {}): {}",
            d["yes"],
            d["judges"],
            d["quorum"],
            if d["passed"] == true {
                "passed"
            } else {
                "refused"
            }
        ),
        "agent.turn" => {
            let calls = list(&d["calls"]);
            let said = if calls.is_empty() {
                short(&d["text"], 60)
            } else {
                format!("turn {} -> {calls}", d["turn"])
            };
            match d["resent"].is_object() {
                true => format!(
                    "{said}  (asked {} times: {})",
                    d["resent"]["times"],
                    short(&d["resent"]["why"], 60)
                ),
                false => said,
            }
        }
        "tool.returned" if d["kind"].is_string() => {
            format!("error ({})  {}", s(&d["kind"]), short(&d["result"], 50))
        }
        "tool.returned" => format!(
            "{}  {}",
            if d["ok"] == true { "ok" } else { "error" },
            short(&d["result"], 50)
        ),
        "task.attempt_failed" if d["kind"].is_string() => {
            format!("{}: {}", s(&d["kind"]), s(&d["reason"]))
        }
        "task.failed" if d["kind"].is_string() => {
            format!("{}: {}", s(&d["kind"]), s(&d["reason"]))
        }
        "tool.broken" => match d["for"].as_u64() {
            Some(ms) => format!(
                "{} is not called again for {}: {}",
                s(&d["tool"]),
                crate::recorded::duration(ms),
                s(&d["reason"])
            ),
            None => format!(
                "{} is not called again in this run: {}",
                s(&d["tool"]),
                s(&d["reason"])
            ),
        },
        "handler.failed" => format!("{}: {}", s(&d["handler"]), s(&d["reason"])),
        "task.attempt_interrupted" if d["failed"] == true => format!(
            "{}: {} (tried again since: `fork --failed`)",
            s(&d["kind"]),
            s(&d["reason"])
        ),
        "task.attempt_interrupted" => {
            format!("attempt {} was cut short: it is run again", d["attempt"])
        }
        "task.attempt_resumed" => {
            format!("attempt {} goes on after a person's answer", d["attempt"])
        }
        "agent.rests" | "service.rests" => format!(
            "{} is left alone for a while, after {} failures in a row: {}",
            s(d.get("agent").unwrap_or(&d["service"])),
            d["failures"],
            s(&d["reason"])
        ),
        "task.handed" if d["person"] == true => short(&json!(crate::desks::line(d)), 100),
        "task.handed" if d["back"] == true => {
            format!("{}: {}", s(&d["from"]), short(&d["why"], 80))
        }
        "task.handed" => format!(
            "{} to {}: {}",
            s(&d["from"]),
            s(&d["to"]),
            short(&d["why"], 80)
        ),
        "task.escalated" => format!(
            "handed up from {} to {} after {} refused attempt(s)",
            s(&d["from"]),
            s(&d["to"]),
            d["after"]
        ),
        "branch.taken" => format!("{}  ({} branch)", s(&d["condition"]), s(&d["taken"])),
        "repeat.round" if d["of"].is_null() => format!(
            "round {}: {}",
            d["round"],
            if d["met"] == true {
                "condition met"
            } else {
                "not yet"
            }
        ),
        "listen.begun" | "listen.round" | "listen.over" => listen_told(ev),
        "stage.begun" | "stages.over" => stages_told(ev),
        "repeat.round" => format!(
            "round {} of {}: {}",
            d["round"],
            d["of"],
            if d["met"] == true {
                "condition met"
            } else {
                "not yet"
            }
        ),
        "ask.timeout" => format!("no answer after {}", s(&d["after"])),
        "ask.escalated" => format!(
            "no answer after {}: asked of {} as well",
            s(&d["after"]),
            s(&d["to"])
        ),
        "work.moved" => format!(
            "{}{}{}{}",
            s(&d["what"]),
            match d["to"].as_str() {
                Some(to) => format!(" to {to}"),
                None => String::new(),
            },
            match d["moved"] == true {
                true => "",
                false => ": it was not there to be moved",
            },
            match d["reason"].as_str() {
                Some(why) => format!(" ({})", short(&json!(why), 60)),
                None => String::new(),
            }
        ),
        "ask.moved" if d["step"] == true => format!(
            "passed on by the program: {} to answer now",
            match d["only"].as_array().is_some_and(|o| !o.is_empty()) {
                true => format!("{}'s, as {},", list(&d["only"]), s(&d["to"])),
                false => format!("{}'s", s(&d["to"])),
            }
        ),
        "ask.passed" if d["step"] == true => {
            format!(
                "passed on by the program: in the hands of {} now",
                s(&d["to"])
            )
        }
        "ask.begun" if d["again"] == true => {
            format!("{} is to begin again, from the start", s(&d["who"]))
        }
        "ask.released" if d["step"] == true => "given back by the program: to all it is for".into(),
        "ask.moved" => format!(
            "no answer after {}: {} to answer now{}",
            s(&d["after"]),
            match d["only"].as_array().is_some_and(|o| !o.is_empty()) {
                true => format!("{}'s, as {},", list(&d["only"]), s(&d["to"])),
                false => format!("{}'s", s(&d["to"])),
            },
            match d["held"].as_str() {
                Some(who) => format!(", and no longer in the hands of {who}"),
                None => String::new(),
            }
        ),
        "ask.released" if d["after"].is_string() => format!(
            "no answer from {} {} after they took it: given back to all it is for",
            s(&d["from"]),
            s(&d["after"])
        ),
        "approval.skipped" if d["refused"] == true => {
            format!("{} not called: {}", s(&d["tool"]), s(&d["why"]))
        }
        "approval.skipped" => format!(
            "{} not called: nobody approved it in time ({})",
            s(&d["tool"]),
            s(&d["why"])
        ),
        "approval.queued" if d["collapsed"] == true => format!(
            "{} already waits for approval in {}: not queued twice",
            s(&d["tool"]),
            short(&d["child"], 60)
        ),
        "approval.queued" => format!(
            "{} queued for approval: {} asks, and makes it on a yes",
            s(&d["tool"]),
            short(&d["child"], 60)
        ),
        "approval.edited" if d["ok"] == true => format!(
            "{}: {} changed by {} before letting it through",
            s(&d["tool"]),
            list(&d["changed"]),
            s(&d["by"])
        ),
        "approval.edited" => format!(
            "{} as edited by {} may not be made: {}",
            s(&d["tool"]),
            s(&d["by"]),
            short(&d["why"], 120)
        ),
        "approval.decided" => format!(
            "{} {}",
            s(&d["tool"]),
            match d["decision"].as_str().unwrap_or("") {
                "made" => "approved and made".to_string(),
                "refused" => "refused: not made".to_string(),
                "skipped" => "not answered in time: not made".to_string(),
                other => format!("{other}: {}", short(&d["result"], 80)),
            }
        ),
        "run.migrated" => format!("carried over to plan {}", short(&d["to"], 12)),
        "tool.denied" if d["broken"] == true && d["why"].is_string() => s(&d["why"]),
        "tool.denied" if d["broken"] == true => {
            format!("{} is not connected", s(&d["tool"]))
        }
        "tool.denied" if d["reason"].is_string() => {
            format!("{}: {} ({})", s(&d["tool"]), s(&d["why"]), s(&d["reason"]))
        }
        "tool.denied" if d["contract"].is_string() || d["why"].is_string() => {
            let why = d["contract"].as_str().or(d["why"].as_str());
            format!("{} was not called: {}", s(&d["tool"]), why.unwrap_or(""))
        }
        "data.masked" => format!(
            "{} {} masked before the model of {} read them ({} different)",
            d["n"],
            s(&d["kind"]),
            s(&d["agent"]),
            d["values"]
        ),
        "data.denied" => format!("{}: {} not sent to its model", s(&d["agent"]), s(&d["why"])),
        "spotlight.applied" => format!(
            "untrusted text marked {} ({} texts)",
            list(&d["modes"]),
            d["texts"]
        ),
        "tool.denied" => format!("{} is not in this task's tools", s(&d["tool"])),
        "rule.applied" => format!(
            "{} {}: {} ({}){}{}",
            s(&d["rule"]),
            s(&d["tool"]),
            s(&d["level"]),
            match (d["from"].as_str(), d["scope"].as_str()) {
                (Some("run"), _) => format!("for this run, set by {}", s(&d["set_by"])),
                (_, Some(sc)) => format!(
                    "{} for {sc}, set by {}, version {}",
                    s(&d["from"]),
                    s(&d["set_by"]),
                    d["version"]
                ),
                _ => format!("{}, version {}", s(&d["from"]), d["version"]),
            },
            if d["untrusted"] == true {
                ": it may carry untrusted text"
            } else {
                ""
            },
            if d["note"].as_str().is_some_and(|n| !n.is_empty()) {
                format!(": {}", s(&d["note"]))
            } else {
                String::new()
            }
        ),
        "rule.proposed" => format!(
            "{} {}{}: {}",
            s(&d["rule"]),
            s(&d["level"]),
            d["when"]
                .as_str()
                .map(|w| format!(" when {w}"))
                .unwrap_or_default(),
            if d["accepted"] == true {
                "set"
            } else {
                "not set"
            }
        ),
        "policy.applied" => format!(
            "{} {}: {} ({})",
            s(&d["agent"]),
            s(&d["tool"]),
            s(&d["level"]),
            s(&d["rule"])
        ),
        "limit.window" => format!(
            "{}: {} of {} used{}",
            s(&d["line"]),
            d["used"],
            d["most"],
            if d["ok"] == true { "" } else { ", refused" }
        ),
        "clock.read" => format!("read the clock for {}", short(&d["key"], 12)),
        "gate.blocked" => format!("{}: require {}", s(&d["tool"]), s(&d["require"])),
        "ensure.passed" => s(&d["ensure"]),
        "ensure.failed" => {
            let why = s(&d["why"]);
            if why.is_empty() {
                s(&d["ensure"])
            } else {
                format!("{}  ({why})", s(&d["ensure"]))
            }
        }
        "should.asked" => format!(
            "asked once more: {}",
            d["unmet"]
                .as_array()
                .map(|all| all
                    .iter()
                    .map(|u| s(&u["should"]))
                    .collect::<Vec<_>>()
                    .join("; "))
                .unwrap_or_default()
        ),
        "output.taken" => format!("from {}: {}", s(&d["from"]), short(&d["output"], 60)),
        "output.fixed" if d["by"].is_string() => {
            format!("repaired by {}: {}", s(&d["by"]), short(&d["to"], 60))
        }
        "should.unmet" => format!(
            "kept, though not met: {}{}{}",
            s(&d["should"]),
            s(&d["why"]),
            // Within a tenth of the length: why it was not asked for again.
            if d["slight"] == true {
                "  (by little: not asked again)"
            } else {
                ""
            }
        ),
        "task.done" => format!("by {}  {}", s(&d["by"]), short(&d["output"], 60)),
        "ask.waiting" => format!(
            "{}: {}  [{}]",
            list(&d["roles"]),
            s(&d["message"]),
            list(&d["choices"])
        ),
        "ask.answered" => format!(
            "{}: {}{}",
            s(&d["by"]),
            s(&d["answer"]),
            if d["edits"].is_object() {
                format!(" with edits {}", short(&d["edits"], 80))
            } else {
                String::new()
            }
        ),
        "notify.sent" => format!("-> {}: {}", s(&d["to"]), s(&d["message"])),
        "handler.called" => format!("{}: call {}", s(&d["hook"]), s(&d["handler"])),
        "hook.fired" => format!("{}: log {}", s(&d["hook"]), s(&d["log"])),
        "loop.expanded" => format!("{} x {}", d["count"], s(&d["over"])),
        "loop.grew" => format!("one more {}: {} now", s(&d["over"]), d["count"]),
        "loop.closed" => format!("no more {}: {}", s(&d["over"]), s(&d["until"])),
        "branch.begun" | "branch.skipped" | "branch.stopped" | "branch.settled"
        | "branch.ended" | "stop.said" => branch_told(ev),
        "item.came" => format!(
            "item {}, before the answer was whole",
            d["item"].as_u64().unwrap_or(0) + 1
        ),
        "loop.broke" => left_early(d, "broke"),
        "item.skipped" => left_early(d, "skipped"),
        "race.won" | "race.failed" | "loop.enough" | "race.settled" | "block.left" => race_told(ev),
        "way.failed" => format!(
            "way {} of {}: {}",
            d["way"].as_u64().unwrap_or(0) + 1,
            d["of"],
            s(&d["reason"])
        ),
        "turn.dropped" => format!(
            "{} was still answering after {} ms: not waited for",
            s(&d["agent"]),
            d["ms"]
        ),
        "context.trimmed" => trimmed_told(d),
        "context.summed" => {
            let what = match d["what"].as_str() {
                Some("answer") => format!("the answer of {}", s(&d["tool"])),
                Some("message") => "a text it was to read".to_string(),
                Some("before") => format!("{} turns from before", d["turns"]),
                _ => format!("{} turns", d["turns"]),
            };
            let by = s(&d["by"]);
            match d["summary"].as_str() {
                Some(now) => format!(
                    "{what}, {} characters, summed up in {} by {by}",
                    d["chars"],
                    now.chars().count()
                ),
                None => format!(
                    "{what}, {} characters, not summed up by {by}: {}",
                    d["chars"],
                    s(&d["why"])
                ),
            }
        }
        "task.reused" => format!(
            "the result {} had in run {}, {}",
            s(&d["agent"]),
            s(&d["run"]),
            d["at"].as_u64().map(crate::keep::show).unwrap_or_default()
        ),
        _ => s(&d["reason"]),
    };
    let path = s(&ev["path"]);
    let name = path.rsplit('/').next().unwrap_or("");
    format!(
        "#{:<4} {:<13} {:<16} {:<19} {}",
        ev["seq"].as_u64().unwrap_or(0),
        s(&ev["addr"]),
        short(&Value::from(name), 16),
        kind,
        crate::expr::one_line(&detail)
    )
}

/// What a conversation let go of, in words: `2 answers let go of (96000
/// characters), 1 cut (9000 of 52000)`.
fn trimmed_told(d: &Value) -> String {
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let (mut gone, mut chars, mut cut) = (0, 0, vec![]);
    for g in d["went"].as_array().into_iter().flatten() {
        let (all, kept) = (
            g["chars"].as_u64().unwrap_or(0),
            g["kept"].as_u64().unwrap_or(0),
        );
        if kept > 0 {
            cut.push(format!(
                "`{}` cut to {kept} characters of {all}",
                s(&g["tool"])
            ));
        } else {
            gone += 1;
            chars += all;
        }
    }
    let mut told = vec![];
    if gone > 0 {
        told.push(format!(
            "{gone} answer{} already read let go of ({chars} characters)",
            if gone == 1 { "" } else { "s" }
        ));
    }
    told.extend(cut);
    format!("{}: {}", s(&d["agent"]), told.join(", "))
}

/// Where a loop was left early, in words: `break in item 2 of 5` (counted
/// from 1), `continue in round 3`.
pub fn left_early(d: &Value, how: &str) -> String {
    let word = if how == "broke" { "break" } else { "continue" };
    match d["item"].as_u64() {
        Some(i) => format!("{word} in item {} of {}", i + 1, d["of"]),
        None => format!("{word} in round {}", d["round"]),
    }
}

/// Where `stages` stand, in words.
pub fn stages_told(ev: &Value) -> String {
    let d = &ev["data"];
    let stage = d["stage"].as_str().unwrap_or("");
    let round = d["round"].as_u64().unwrap_or(0);
    match (ev["kind"].as_str(), d["after"].as_str()) {
        (Some("stage.begun"), None) => format!("begins with `{stage}`"),
        (Some("stage.begun"), Some(was)) => format!("`{was}` goes to `{stage}` ({round})"),
        _ => {
            let n = match round {
                1 => "1 stage was played".to_string(),
                n => format!("{n} stages were played"),
            };
            match d["why"].as_str() {
                Some("return") => format!("{n}; the workflow returned in `{stage}`"),
                _ => format!("{n}; `{stage}` was the last"),
            }
        }
    }
}

/// Where a `listen` stands, in words.
pub fn listen_told(ev: &Value) -> String {
    let d = &ev["data"];
    let signal = || d["signal"].as_str().unwrap_or("").to_string();
    match ev["kind"].as_str() {
        Some("listen.begun") => {
            let all = d["hears"].as_array().into_iter().flatten();
            let names: Vec<&str> = all.filter_map(Value::as_str).collect();
            format!("hears {}", names.join(", "))
        }
        Some("listen.round") => format!("signal {} (`{}`) is dealt with", d["round"], signal()),
        _ => {
            let n = match d["rounds"].as_u64().unwrap_or(0) {
                0 => "nothing came".to_string(),
                1 => "1 signal came".to_string(),
                n => format!("{n} signals came"),
            };
            let why = match d["why"].as_str().unwrap_or("") {
                "signal" => format!("`{}` was the last", signal()),
                "until" => format!("{} holds", d["until"].as_str().unwrap_or("its condition")),
                "timeout" => "its time is over".to_string(),
                "quiet" => "it was quiet for so long".to_string(),
                "return" => "the workflow returned".to_string(),
                _ => "it was left by a `break`".to_string(),
            };
            format!("{n}; {why}")
        }
    }
}

/// A branch of a `parallel` that began, or was left out, in words.
pub fn branch_told(ev: &Value) -> String {
    let d = &ev["data"];
    if ev["kind"] == "stop.said" {
        let names = d["names"].as_array().into_iter().flatten();
        let names: Vec<String> = (names.filter_map(Value::as_str))
            .map(|n| format!("`{n}`"))
            .collect();
        return match names.len() {
            1 => format!("{} goes no further, wherever it is", names[0]),
            _ => format!("{} go no further, wherever they are", names.join(", ")),
        };
    }
    let which = match d["name"].as_str() {
        Some(name) => format!("`{name}`"),
        None => format!("branch {}", d["branch"].as_u64().unwrap_or(0) + 1),
    };
    match (ev["kind"].as_str(), d["why"].as_str()) {
        (Some("branch.stopped"), _) if d["over"] == true => {
            format!("{which} had ended: there is nothing to stop")
        }
        (Some("branch.stopped"), _) if d["while"].is_array() => {
            format!("{which} is stopped: what it went on beside has ended")
        }
        (Some("branch.stopped"), _) => format!("{which} is stopped"),

        (Some("branch.settled"), _) => match d["back"].as_array().map_or(0, |b| b.len()) {
            0 => format!("{which} has ended, for it was stopped"),
            1 => format!("{which} has ended, for it was stopped; a signal it had only heard is given back"),
            n => format!("{which} has ended, for it was stopped; {n} signals it had only heard are given back"),
        },
        (Some("branch.ended"), _) => format!("{which} has ended"),
        (_, Some(why)) => format!("{which} is left out: {why}"),
        _ => format!("{which} begins"),
    }
}

/// How a race ended, in words, its ways counted from 1.
pub fn race_told(ev: &Value) -> String {
    let d = &ev["data"];
    let from_1 = |v: &Value| v.as_u64().unwrap_or(0) + 1;
    match ev["kind"].as_str().unwrap_or("") {
        "race.won" => format!("way {} of {} came in first", from_1(&d["won"]), d["of"]),
        "block.left" => format!(
            "{} of {} returned: the workflow ends there",
            from_1(&d["lane"]),
            d["of"]
        ),
        "race.failed" => format!(
            "{} of {} failed: {}",
            from_1(&d["lane"]),
            d["of"],
            d["reason"].as_str().unwrap_or("")
        ),
        "loop.enough" => {
            let items: Vec<String> = d["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| from_1(i).to_string())
                .collect();
            match d["came"] == true {
                true => format!(
                    "item {} of {} begun: the answer's",
                    items.join(", "),
                    d["of"]
                ),
                false => format!("item {} of {}: enough", items.join(", "), d["of"]),
            }
        }
        _ => match d["back"].as_array().map_or(0, |b| b.len()) {
            0 => "the others have ended".to_string(),
            1 => "the others have ended; a signal one had only heard is given back".to_string(),
            n => format!("the others have ended; {n} signals they had only heard are given back"),
        },
    }
}

fn list(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|x| x.as_str().unwrap_or(""))
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the indexes and the totals say is what reading every event says.
    fn as_read_whole(j: &Journal) {
        let mut addrs: Vec<&str> = j.events.iter().filter_map(|e| e["addr"].as_str()).collect();
        addrs.extend(["1.9", ""]);
        for a in addrs {
            let whole: Vec<(usize, &Value)> = (j.events.iter().enumerate())
                .filter(|(_, e)| e["addr"] == a)
                .collect();
            assert_eq!(j.placed(a).collect::<Vec<_>>(), whole, "{a}");
        }
        for k in ["agent.turn", "task.done", "ask.waiting", "no.such"] {
            let whole: Vec<&Value> = j.events.iter().filter(|e| e["kind"] == k).collect();
            assert_eq!(j.of_kind(k).collect::<Vec<_>>(), whole, "{k}");
        }
        let turns = || j.events.iter().filter(|e| e["kind"] == "agent.turn");
        let sum = |k: &str| {
            turns()
                .map(|e| e["data"][k].as_i64().unwrap_or(0))
                .sum::<i64>()
        };
        let read = sum("input_tokens") + sum("cache_read") + sum("cache_write");
        assert_eq!(j.tokens(), (read, sum("output_tokens")));
        for c in ["USD", "EUR", ""] {
            let micros = turns()
                .filter(|e| e["data"]["money"]["currency"] == c)
                .map(|e| e["data"]["money"]["micros"].as_i64().unwrap_or(0))
                .sum::<i64>();
            assert_eq!(j.spent(c), (turns().count() as i64, micros), "{c}");
        }
    }

    #[test]
    fn a_step_is_found_as_if_every_event_were_read() {
        let dir = std::env::temp_dir().join(format!("leash-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.jsonl").to_string_lossy().to_string();
        {
            let mut j = Journal::open(Some(&path), "p", false).unwrap();
            as_read_whole(&j);
            j.emit("1", "main", "run.started", 0, json!({"workflow": "main"}));
            for turn in 0..3u32 {
                for lane in 0..12 {
                    let a = format!("1.2[{lane}].1");
                    let money = match lane % 3 {
                        0 => json!({"currency": "USD", "micros": 10 + turn}),
                        1 => json!({"currency": "EUR", "micros": 7}),
                        _ => Value::Null,
                    };
                    j.emit(&a, "main.say", "agent.turn", 1, json!({"input_tokens": lane, "cache_read": 2, "output_tokens": turn, "money": money}));
                }
                as_read_whole(&j);
            }
            j.emit("1.2[3].1", "main.say", "task.attempt_failed", 1, json!({}));
            j.emit("1.2[3].1", "main.say", "task.done", 2, json!({"output": 1}));
            assert_eq!(j.attempt_from("1.2[3].1", "a"), j.events.len() - 1);
            assert_eq!(j.done_event("1.2[3].1").unwrap()["data"]["output"], 1);
            assert!(j.done_event("1.2[4].1").is_none() && j.ended().is_none());
        }
        // Read back from its file, and gone on with.
        let mut j = Journal::open(Some(&path), "p", false).unwrap();
        as_read_whole(&j);
        j.emit("1", "main", "run.failed", 0, json!({"reason": "no"}));
        as_read_whole(&j);
        assert_eq!(j.ended(), Some(Err("no".to_string())));
        assert!(j.cancelled().is_none() && j.pending().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether a run is over, read from its last lines, is what the whole
    /// journal says.
    #[test]
    fn the_ending_read_from_the_last_lines_is_that_of_the_journal() {
        let dir = std::env::temp_dir().join(format!("leash-ending-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.jsonl");
        let line = |ts: u64, kind: &str, data: Value| {
            json!({"ts": ts, "addr": "1", "kind": kind, "data": data}).to_string()
        };
        let shown = line(
            2,
            "run.shown",
            json!({"value": "a \"run.done\" said, run.failed too"}),
        );
        let twice = line(
            3,
            "run.shown",
            json!({"value": ["run.done", "run.cancelled"]}),
        );
        let started = line(1, "run.started", json!({"id": "r"}));
        let failed = line(4, "run.failed", json!({"reason": "no"}));
        let over = line(6, "run.done", json!({"output": 3, "goes_on": "next"}));
        let stopped = line(7, "run.cancelled", json!({"by": "owner", "reason": "x"}));
        let all: Vec<Vec<&str>> = vec![
            vec![],
            vec![&started],
            vec![&started, &shown, &twice],
            vec![&started, &failed],
            vec![&started, &failed, &twice, &shown],
            vec![&started, &failed, &shown, &over],
            vec![&started, &over, "not json", "{\"run.done\": 1}"],
            vec![&started, &over, &stopped],
        ];
        for lines in all {
            for half in ["", "{\"ts\": 9, \"kind\": \"run.done\""] {
                let mut text = lines.join("\n");
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(half);
                std::fs::write(&path, &text).unwrap();
                let j = Journal::existing(&path.to_string_lossy()).unwrap();
                let e = ending(&path).unwrap();
                assert_eq!(e.last_at, j.last_at(), "{text}");
                let kind = |e: &Value| e["kind"].clone();
                assert_eq!(e.over.as_ref().map(kind), j.over().map(kind), "{text}");
                let next = e.over.as_ref().and_then(|o| o["data"]["goes_on"].as_str());
                assert_eq!(next, j.goes_on(), "{text}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
