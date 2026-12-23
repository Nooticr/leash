//! `leash serve --trace http://collector:4318`: what the runs of a server do,
//! sent to an OpenTelemetry collector while they do it.
//!
//! The journals are what is sent from. A step's span goes out once it has
//! ended, within some seconds, and once: what was sent of a run is told by how
//! many lines of its journal had been read, so nothing is kept beside the
//! journals, and a collector that is down for a while is sent the rest when it
//! answers again. What a run did before this server took it up was for the
//! server before it to send.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Where the traces go, and what they say.
#[derive(Debug, Clone)]
pub struct To {
    pub url: String,
    /// `service.name`.
    pub service: String,
    /// What the models were asked and answered, and what the tools were given
    /// and gave, too.
    pub words: bool,
}

/// How often the runs under way are looked at.
const EVERY: Duration = Duration::from_secs(2);

/// Spans in one request: a collector takes a few megabytes at once.
const AT_ONCE: usize = 500;

#[derive(Default)]
struct Followed {
    /// The lines of its journal that were read for what was sent.
    sent: usize,
    /// How long the journal was then.
    len: u64,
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
}

/// What is wrong with the collector, said once a minute and not at each look.
#[derive(Default)]
struct Trouble {
    since: Option<Instant>,
    said: Option<Instant>,
    until: Option<Instant>,
}

static OUT: OnceLock<Arc<Out>> = OnceLock::new();

/// From now on, the runs this process plays are sent there.
pub fn begin(to: To) -> Result<(), String> {
    if !to.url.starts_with("http://") && !to.url.starts_with("https://") {
        return Err(format!(
            "--trace takes the address of an OpenTelemetry collector, `http://localhost:4318`, not `{}`",
            to.url
        ));
    }
    let out = Arc::new(Out {
        to,
        runs: Mutex::default(),
        stood: Condvar::new(),
        looking: Mutex::default(),
    });
    if OUT.set(out.clone()).is_err() {
        return Err("the traces of this process go somewhere already".into());
    }
    std::thread::spawn(move || loop {
        let runs = lock(&out.runs);
        drop(out.stood.wait_timeout(runs, EVERY));
        out.look(false);
    });
    Ok(())
}

/// A run is played from here on, from what its journal holds now.
pub(crate) fn walks(path: &str) {
    let Some(out) = OUT.get() else { return };
    let mut runs = lock(&out.runs);
    let run = runs.entry(path.to_string()).or_insert_with(|| Followed {
        sent: played(&std::fs::read_to_string(path).unwrap_or_default()),
        ..Default::default()
    });
    run.walking = true;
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
pub(crate) fn stands(path: &str) {
    let Some(out) = OUT.get() else { return };
    if let Some(run) = lock(&out.runs).get_mut(path) {
        (run.walking, run.due, run.not_before) = (false, true, None);
    }
    out.stood.notify_one();
}

/// The server stops: what has ended and was not sent is sent now.
pub(crate) fn flush() {
    if let Some(out) = OUT.get() {
        out.look(true);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The spans that have ended in the first `n` lines of a run, by their ids.
fn ended(events: &[Value], to: &To) -> Result<(Value, Vec<Value>), String> {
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

impl Out {
    /// Sends what ended since the last look, of each run that moved.
    fn look(&self, all: bool) {
        let mut trouble = lock(&self.looking);
        let now = Instant::now();
        if !all && trouble.until.is_some_and(|t| now < t) {
            return;
        }
        let due: Vec<(String, usize, u64)> = lock(&self.runs)
            .iter()
            .filter(|(_, r)| r.walking || r.due)
            .filter(|(_, r)| all || r.not_before.is_none_or(|t| now >= t))
            .map(|(p, r)| (p.clone(), r.sent, r.len))
            .collect();
        for (path, sent, len) in due {
            let began = Instant::now();
            match self.one(&path, sent, len) {
                Ok(read) => {
                    let mut runs = lock(&self.runs);
                    let Some(run) = runs.get_mut(&path) else {
                        continue;
                    };
                    if let Some((lines, len, over)) = read {
                        (run.sent, run.len) = (lines, len);
                        run.not_before = Some(Instant::now() + began.elapsed() * 10);
                        // What it writes as it stops is read at the next look.
                        if !run.walking && over {
                            runs.remove(&path);
                        }
                    } else if !run.walking {
                        run.due = false;
                    }
                    *trouble = Trouble::default();
                }
                Err(why) => {
                    let since = *trouble.since.get_or_insert(now);
                    let each = Duration::from_secs(60);
                    if trouble.said.is_none_or(|t| now.duration_since(t) >= each) {
                        trouble.said = Some(now);
                        eprintln!("leash: a trace could not be sent, and is tried again: {why}");
                    }
                    // Longer each time, a minute at most.
                    let wait = now.duration_since(since).clamp(EVERY, each);
                    trouble.until = Some(now + wait);
                    return;
                }
            }
        }
    }

    /// Sends what ended of a run past its first `sent` lines: how many lines
    /// were read, how long the journal was, and whether the run is over. None
    /// where it has not moved.
    #[allow(clippy::type_complexity)]
    fn one(&self, path: &str, sent: usize, len: u64) -> Result<Option<(usize, u64, bool)>, String> {
        let Ok(is) = std::fs::metadata(path).map(|m| m.len()) else {
            // Taken away since: nothing more to say of it.
            return Ok(Some((sent, len, true)));
        };
        if is == len || is == 0 {
            return Ok(None);
        }
        let events = match crate::trace::read(path) {
            Ok(events) => events,
            Err(why) => {
                eprintln!("leash: no trace of this run is sent: {why}");
                return Ok(Some((sent, is, true)));
            }
        };
        let over = events.last().is_some_and(|e| {
            let kind = e["kind"].as_str().unwrap_or("");
            matches!(kind, "run.done" | "run.failed" | "run.cancelled")
        });
        if events.len() <= sent {
            return Ok(Some((sent, is, over)));
        }
        let before: HashSet<String> = match sent {
            0 => HashSet::new(),
            n => ended(&events[..n], &self.to)?
                .1
                .iter()
                .filter_map(|s| s["spanId"].as_str().map(String::from))
                .collect(),
        };
        let (mut trace, mut spans) = ended(&events, &self.to)?;
        spans.retain(|s| s["spanId"].as_str().is_none_or(|id| !before.contains(id)));
        for part in spans.chunks(AT_ONCE) {
            trace["resourceSpans"][0]["scopeSpans"][0]["spans"] = part.into();
            if let Err((again, why)) = crate::trace::post(&trace, &self.to.url) {
                if again {
                    return Err(why);
                }
                // It will not take these, however often it is asked.
                eprintln!("leash: spans of {path} were refused, and are left out: {why}");
            }
        }
        Ok(Some((events.len(), is, over)))
    }
}
