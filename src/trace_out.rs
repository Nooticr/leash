//! `leash serve --trace http://collector:4318`: what the runs of a server do,
//! sent to an OpenTelemetry collector while they do it.
//!
//! The journals are what is sent from. A step's span goes out once it has
//! ended, within some seconds, and once: what was sent of a run is told by how
//! many lines of its journal had been read, so nothing is kept beside the
//! journals, and a collector that is down for a while is sent the rest when it
//! answers again. What a run did before this server took it up was for the
//! server before it to send.
//!
//! `--trace-events yes`: what begins, happens and ends is sent as well, as log
//! records (`trace::logs_with`), in the same way and on its own.
//! `--trace-events pieces`: and the pieces of the models' answers, as they are
//! written (`<journal>.stream`).

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Where the traces go, and what they say.
#[derive(Debug, Clone)]
pub struct To {
    pub url: String,
    /// Which of several this is, from 0 (`trace::send`).
    pub nth: usize,
    /// `service.name`.
    pub service: String,
    /// What the models were asked and answered, and what the tools were given
    /// and gave, too.
    pub words: bool,
    /// Not the spans: what begins, happens and ends, as it does.
    pub events: bool,
    /// With those, the pieces of the models' answers.
    pub pieces: bool,
}

impl To {
    /// What the runs did, as this one is sent it: the list, what is in it, and
    /// where that has its pieces.
    fn names(&self) -> [&'static str; 3] {
        match self.events {
            true => ["resourceLogs", "scopeLogs", "logRecords"],
            false => ["resourceSpans", "scopeSpans", "spans"],
        }
    }

    fn piece(&self) -> &'static str {
        match self.events {
            true => "events",
            false => "spans",
        }
    }

    /// What tells one piece from the others of its run.
    fn id(&self, piece: &Value) -> Option<String> {
        if !self.events {
            return piece["spanId"].as_str().map(String::from);
        }
        let mut all = piece["attributes"].as_array().into_iter().flatten();
        let id = all.find(|a| a["key"] == "leash.event.id")?;
        id["value"]["stringValue"].as_str().map(String::from)
    }
}

/// The events of a run that is kept in no file: the one this process plays.
static HERE: Mutex<Option<Arc<Mutex<Vec<Value>>>>> = Mutex::new(None);

/// The pieces of the answers its models wrote.
static HERE_PIECES: Mutex<Vec<Value>> = Mutex::new(vec![]);

/// Whether the pieces of the models' answers are sent anywhere.
pub fn pieces() -> bool {
    outs().any(|o| o.to.pieces)
}

/// Keeps the pieces of a run that no file keeps.
pub fn keep_here() -> crate::host::Sink {
    crate::aloud::lines_of(|_| true, |line| lock(&HERE_PIECES).push(line))
}

/// The pieces written past the first `at`, and how far that is. (Of a file,
/// bytes, up to the end of its last whole line.)
fn pieces_past(path: &str, at: u64) -> (Vec<Value>, u64) {
    if path == KEPT_NOWHERE {
        let all = lock(&HERE_PIECES);
        let new = all.get(at as usize..).unwrap_or_default().to_vec();
        return (new, all.len() as u64);
    }
    let mut tail = crate::aloud::Tail::from(&format!("{path}.stream"), at);
    let lines = tail.more();
    let new = lines.iter().filter_map(|l| serde_json::from_str(l).ok());
    (new.collect(), tail.whole())
}

/// The path such a run has here.
pub const KEPT_NOWHERE: &str = "";

fn here() -> Vec<Value> {
    lock(&HERE).as_ref().map_or(vec![], |all| lock(all).clone())
}

/// How often the runs under way are looked at.
const EVERY: Duration = Duration::from_secs(2);

/// Spans in one request, and the bytes they take: a collector takes a few
/// megabytes at once.
const AT_ONCE: usize = 500;
const BYTES: usize = 1 << 20;

#[derive(Default)]
struct Followed {
    /// The lines of its journal that were read for what was sent.
    sent: usize,
    /// How long the journal was then.
    len: u64,
    /// How far the pieces of its models' answers were read.
    pieces: u64,
    walking: bool,
    /// It moved since it was last sent.
    due: bool,
    /// A long journal is looked at less often: each look reads it.
    not_before: Option<Instant>,
}

struct Out {
    to: To,
    runs: Mutex<HashMap<String, Followed>>,
    stood: Condvar,
    /// One look at a time.
    looking: Mutex<Trouble>,
    /// When it was last said that the collector takes some of them never.
    refused: Mutex<Option<Instant>>,
}

/// What is wrong with the collector, said once a minute and not at each look.
#[derive(Default)]
struct Trouble {
    since: Option<Instant>,
    said: Option<Instant>,
    until: Option<Instant>,
}

/// Each collector is sent to on its own: one that is down keeps none of the
/// others waiting.
static OUT: OnceLock<Vec<Arc<Out>>> = OnceLock::new();

fn outs() -> impl Iterator<Item = &'static Arc<Out>> {
    OUT.get().into_iter().flatten()
}

/// From now on, the runs this process plays are sent there.
pub fn begin(all: Vec<To>) -> Result<(), String> {
    if let Some(to) =
        (all.iter()).find(|to| !to.url.starts_with("http://") && !to.url.starts_with("https://"))
    {
        return Err(format!(
            "--trace takes the address of an OpenTelemetry collector, `http://localhost:4318`, not `{}`",
            to.url
        ));
    }
    let all: Vec<Arc<Out>> = (all.into_iter())
        .map(|to| {
            Arc::new(Out {
                to,
                runs: Mutex::default(),
                stood: Condvar::new(),
                looking: Mutex::default(),
                refused: Mutex::default(),
            })
        })
        .collect();
    if OUT.set(all).is_err() {
        return Err("the traces of this process go somewhere already".into());
    }
    for out in outs() {
        std::thread::spawn(move || loop {
            let runs = lock(&out.runs);
            drop(out.stood.wait_timeout(runs, EVERY));
            out.look(false);
        });
    }
    Ok(())
}

/// A run that no file keeps is played from here on: `all` is what it does.
pub fn walks_here(all: Arc<Mutex<Vec<Value>>>) {
    *lock(&HERE) = Some(all);
    walks(KEPT_NOWHERE);
}

/// A run is played from here on, from what its journal holds now.
pub fn walks(path: &str) {
    for out in outs() {
        let mut runs = lock(&out.runs);
        let run = runs.entry(path.to_string()).or_insert_with(|| Followed {
            sent: played(&std::fs::read_to_string(path).unwrap_or_default()),
            pieces: match out.to.pieces {
                true => pieces_past(path, 0).1,
                false => 0,
            },
            ..Default::default()
        });
        run.walking = true;
    }
}

/// The lines of a journal that were there when its run last stood. What comes
/// after them was written from outside, to have it go on: an answer ends its
/// question's span, and nobody has sent that.
fn played(journal: &str) -> usize {
    const FROM_OUTSIDE: [&str; 6] = [
        "ask.answered",
        "run.migrated",
        "run.paused",
        "run.resumed",
        "task.paused",
        "task.told",
    ];
    let whole = &journal[..journal.rfind('\n').map_or(0, |i| i + 1)];
    let after = whole.lines().rev().take_while(|l| {
        serde_json::from_str::<Value>(l)
            .is_ok_and(|e| FROM_OUTSIDE.contains(&e["kind"].as_str().unwrap_or("")))
    });
    whole.lines().count() - after.count()
}

/// It ended, or waits for somebody.
pub fn stands(path: &str) {
    for out in outs() {
        if let Some(run) = lock(&out.runs).get_mut(path) {
            (run.walking, run.due, run.not_before) = (false, true, None);
        }
        out.stood.notify_one();
    }
}

/// The server stops: what has ended and was not sent is sent now.
pub fn flush() {
    // Side by side: one that does not answer takes its time from no other.
    std::thread::scope(|s| {
        for out in outs() {
            s.spawn(|| out.look(true));
        }
    });
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What there is to send of these events: the spans that have ended, or what
/// has happened; and what stands around them.
fn ended(events: &[Value], pieces: &[Value], to: &To) -> Result<(Value, Vec<Value>), String> {
    if to.events {
        let mut told = crate::trace::logs_and(events, pieces, &to.service, to.words)?;
        let all = told["resourceLogs"][0]["scopeLogs"][0]["logRecords"].take();
        let Value::Array(all) = all else {
            return Ok((told, vec![]));
        };
        return Ok((told, all));
    }
    let mut trace = crate::trace::otlp_with(events, &to.service, to.words)?;
    let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"].take();
    let Value::Array(mut spans) = spans else {
        return Ok((trace, vec![]));
    };
    let open = |s: &Value| {
        let mut all = s["attributes"].as_array().into_iter().flatten();
        all.any(|a| a["key"] == "leash.open")
    };
    spans.retain(|s| !open(s));
    Ok((trace, spans))
}

/// What one request takes, of several runs.
#[derive(Default)]
struct Load {
    /// A `resourceSpans` for each part of a run.
    parts: Vec<Value>,
    spans: usize,
    bytes: usize,
    /// The runs of which all is in it, or went before it.
    whole: Vec<Read>,
}

/// How far a run was read.
struct Read {
    path: String,
    lines: usize,
    len: u64,
    pieces: u64,
    over: bool,
    took: Duration,
}

impl Out {
    /// Sends what ended since the last look, of each run that moved.
    fn look(&self, all: bool) {
        let mut trouble = lock(&self.looking);
        let now = Instant::now();
        if !all && trouble.until.is_some_and(|t| now < t) {
            return;
        }
        let due: Vec<(String, usize, u64, u64)> = lock(&self.runs)
            .iter()
            .filter(|(_, r)| r.walking || r.due)
            .filter(|(_, r)| all || r.not_before.is_none_or(|t| now >= t))
            .map(|(p, r)| (p.clone(), r.sent, r.len, r.pieces))
            .collect();
        let mut load = Load::default();
        for (path, sent, len, pieces) in due {
            let went = match self.read(&path, sent, len, pieces) {
                Some((read, trace, spans)) => self.put(&mut load, read, trace, spans),
                None => {
                    // It stands, and all it did is sent: whoever plays it
                    // again counts from what its journal holds then.
                    let mut runs = lock(&self.runs);
                    if runs.get(&path).is_some_and(|r| !r.walking) {
                        runs.remove(&path);
                    }
                    Ok(())
                }
            };
            if let Err(why) = went {
                return trouble.met(now, why);
            }
        }
        match self.go(&mut load) {
            Ok(()) => *trouble = Trouble::default(),
            Err(why) => trouble.met(now, why),
        }
    }

    /// The spans that ended in a run past its first `sent` lines. None where
    /// it has not moved.
    fn read(
        &self,
        path: &str,
        sent: usize,
        len: u64,
        pieces: u64,
    ) -> Option<(Read, Value, Vec<Value>)> {
        let began = Instant::now();
        let mut read = Read {
            path: path.to_string(),
            lines: sent,
            len,
            pieces,
            over: true,
            took: Duration::ZERO,
        };
        let of_file = path != KEPT_NOWHERE;
        let is = match of_file {
            true => std::fs::metadata(path).map(|m| m.len()),
            false => Ok(here().len() as u64),
        };
        let Ok(is) = is else {
            // Taken away since: nothing more to say of it.
            return Some((read, Value::Null, vec![]));
        };
        // Read before the journal: the turn that wrote a piece was on it by
        // then.
        let mut new = vec![];
        if self.to.pieces {
            (new, read.pieces) = pieces_past(path, pieces);
        }
        if (is == len && new.is_empty()) || is == 0 {
            return None;
        }
        read.len = is;
        let events = match of_file {
            true => crate::trace::read(path),
            false => Ok(here()),
        };
        let told = events.and_then(|events| {
            let over = events.last().is_some_and(|e| {
                let kind = e["kind"].as_str().unwrap_or("");
                matches!(kind, "run.done" | "run.failed" | "run.cancelled")
            });
            let before: HashSet<String> = match sent.min(events.len()) {
                0 => HashSet::new(),
                n => ended(&events[..n], &[], &self.to)?
                    .1
                    .iter()
                    .filter_map(|s| self.to.id(s))
                    .collect(),
            };
            let (trace, mut spans) = ended(&events, &new, &self.to)?;
            spans.retain(|s| self.to.id(s).is_none_or(|id| !before.contains(&id)));
            Ok((events.len().max(sent), over, trace, spans))
        });
        let (trace, spans) = match told {
            Ok((lines, over, trace, spans)) => {
                (read.lines, read.over) = (lines, over);
                (trace, spans)
            }
            Err(why) => {
                eprintln!("leash: no trace of this run is sent: {why}");
                (Value::Null, vec![])
            }
        };
        read.took = began.elapsed();
        Some((read, trace, spans))
    }

    /// Adds a run to what is sent next, and sends what is full.
    fn put(
        &self,
        load: &mut Load,
        read: Read,
        mut trace: Value,
        spans: Vec<Value>,
    ) -> Result<(), String> {
        let [list, scopes, pieces] = self.to.names();
        let mut of = trace[list][0].take();
        let mut part = vec![];
        for span in spans {
            let bytes = span.to_string().len();
            if load.spans > 0 && (load.spans >= AT_ONCE || load.bytes + bytes > BYTES) {
                if !part.is_empty() {
                    of[scopes][0][pieces] = std::mem::take(&mut part).into();
                    load.parts.push(of.clone());
                }
                self.go(load)?;
            }
            load.spans += 1;
            load.bytes += bytes;
            part.push(span);
        }
        if !part.is_empty() {
            of[scopes][0][pieces] = part.into();
            load.parts.push(of);
        }
        load.whole.push(read);
        Ok(())
    }

    /// Sends it, and notes how far each run that is in it to its end was read.
    fn go(&self, load: &mut Load) -> Result<(), String> {
        let load = std::mem::take(load);
        if !load.parts.is_empty() {
            let trace = serde_json::json!({ self.to.names()[0]: load.parts });
            if let Err((again, why)) = crate::trace::post(&trace, &self.to.url, self.to.nth) {
                if again {
                    return Err(why);
                }
                // It will not take these, however often it is asked.
                let mut said = lock(&self.refused);
                let each = Duration::from_secs(60);
                if said.is_none_or(|t| t.elapsed() >= each) {
                    *said = Some(Instant::now());
                    let (n, what) = (load.spans, self.to.piece());
                    eprintln!("leash: {n} {what} were refused, and are left out: {why}");
                }
            }
        }
        let mut runs = lock(&self.runs);
        for read in load.whole {
            let Some(run) = runs.get_mut(&read.path) else {
                continue;
            };
            (run.sent, run.len, run.pieces) = (read.lines, read.len, read.pieces);
            run.not_before = Some(Instant::now() + read.took * 10);
            // What it writes as it stops is read at the next look.
            if !run.walking && read.over {
                runs.remove(&read.path);
            }
        }
        Ok(())
    }
}

impl Trouble {
    /// The collector did not take them: it is asked again, later each time, a
    /// minute at most.
    fn met(&mut self, now: Instant, why: String) {
        let each = Duration::from_secs(60);
        let since = *self.since.get_or_insert(now);
        if self.said.is_none_or(|t| now.duration_since(t) >= each) {
            self.said = Some(now);
            eprintln!("leash: a trace could not be sent, and is tried again: {why}");
        }
        self.until = Some(now + now.duration_since(since).clamp(EVERY, each));
    }
}
