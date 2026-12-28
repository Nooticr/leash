//! `leash test --crash`: each test played again and again, its process ended
//! at one line of the record after the other and the run taken up again by
//! the next, as a crash would have it. What the test expects must hold all
//! the same.
//!
//! A line is where a crash can be told from another: what is on record is not
//! done again, and what is not on record yet may be. So a run is ended twice
//! at each: once the line is written, and just before it is, when what it
//! tells of has been done and nothing says so.

use crate::ast::{File, TestDecl};
use crate::testing::TestReport;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;

/// What is on record of a call that was out as the process ended, where its
/// step was over by the time the run was taken up again.
pub(crate) const NOT_KNOWN: &str = "the process ended before it answered, and the step it is of is over: nobody knows whether it was done";

/// One end of a process: where, and what it left behind.
pub(crate) struct Crash {
    /// The line, counted from 1 over all the runs of the test.
    at: usize,
    /// Ended before the line is written, and not after.
    before: bool,
    lines: AtomicUsize,
    /// Whether a run is being played: an answer is written by somebody else.
    plays: AtomicBool,
    /// Whether the process is ending: whatever else of it still runs says
    /// nothing more.
    dead: AtomicBool,
    /// What was on record as it ended, and the line it ended at.
    left: Mutex<Option<Vec<Value>>>,
    line: Mutex<String>,
    /// Every line, of a test that is played whole (`at` is 0).
    said: Mutex<Vec<String>>,
    /// What each thread was answered and has not put on record yet, one
    /// answer at a time.
    unsaid: Mutex<HashMap<ThreadId, Vec<Unsaid>>>,
    /// The tools whose answer was lost with the process: each is asked again.
    again: Mutex<BTreeSet<String>>,
    one: Mutex<()>,
}

/// Who is asked for an answer.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Asked<'a> {
    Anyone,
    /// Several judges are asked before the first of their answers is on
    /// record.
    Judge(&'a str),
    Tool(&'a str),
}

/// An answer nothing on record tells of.
struct Unsaid {
    judge: Option<String>,
    tool: Option<String>,
    undo: Undo,
}

/// Puts back where the script of a test stood before an answer.
pub(crate) type Undo = Box<dyn FnOnce() + Send>;

thread_local! {
    static ANSWERS: Cell<bool> = const { Cell::new(false) };
}

/// What a thread of an ended process unwinds with.
struct Ended;

/// A line of the record, as a person is told of it.
pub(crate) fn line(kind: &str, path: &str) -> String {
    match path {
        "" => kind.to_string(),
        _ => format!("{kind} in {path}"),
    }
}

impl Crash {
    fn new(at: usize, before: bool) -> Arc<Crash> {
        Arc::new(Crash {
            at,
            before,
            lines: AtomicUsize::new(0),
            plays: AtomicBool::new(false),
            dead: AtomicBool::new(false),
            left: Mutex::new(None),
            line: Mutex::new(String::new()),
            said: Mutex::new(vec![]),
            unsaid: Mutex::new(HashMap::new()),
            again: Mutex::new(BTreeSet::new()),
            one: Mutex::new(()),
        })
    }

    /// A line is about to be written. False: it is not, by a thread that is
    /// being let go of already.
    pub(crate) fn before(&self, events: &[Value], kind: &str, path: &str, data: &Value) -> bool {
        if !self.plays.load(SeqCst) {
            return true;
        }
        if self.dead.load(SeqCst) {
            return self.end();
        }
        let n = self.lines.fetch_add(1, SeqCst) + 1;
        let line = || line(kind, path);
        if self.at == 0 {
            let mut said = self.said.lock().unwrap_or_else(|e| e.into_inner());
            said.push(line());
        }
        // A failure that is counted, with those of other runs, has been heard:
        // whoever is left alone for it is not asked again.
        if matches!(kind, "agent.rests" | "service.rests") {
            self.unsaid().remove(&std::thread::current().id());
        }
        if n == self.at {
            *self.line.lock().unwrap_or_else(|e| e.into_inner()) = line();
            if self.before {
                return self.leave(events);
            }
        }
        // That somebody is asked tells of no answer.
        if kind == "turn.asked" {
            return true;
        }
        let me = std::thread::current().id();
        let judge = data["agent"].as_str().filter(|_| data["judge"] == true);
        let mut all = self.unsaid();
        match (judge, all.get_mut(&me)) {
            // The other judges' answers are on record each in its turn.
            (Some(judge), Some(mine)) => {
                mine.retain(|a| a.judge.as_deref().is_some_and(|by| by != judge))
            }
            _ => _ = all.remove(&me),
        }
        drop(all);
        true
    }

    fn unsaid(&self) -> MutexGuard<'_, HashMap<ThreadId, Vec<Unsaid>>> {
        self.unsaid.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The script answers: `stood` says how to put it back where it stood, for
    /// an answer that is never put on record is asked for again.
    pub(crate) fn answers<T>(
        &self,
        of: Asked,
        stood: impl FnOnce() -> Box<dyn FnOnce() -> Undo>,
        f: impl FnOnce() -> T,
    ) -> T {
        if ANSWERS.get() {
            return f();
        }
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let after = stood();
        ANSWERS.set(true);
        let out = catch_unwind(AssertUnwindSafe(f));
        ANSWERS.set(false);
        let me = std::thread::current().id();
        let (judge, tool) = match of {
            Asked::Anyone => (None, None),
            Asked::Judge(name) => (Some(name.to_string()), None),
            Asked::Tool(name) => (None, Some(name.to_string())),
        };
        let undo = after();
        let answer = Unsaid { judge, tool, undo };
        self.unsaid().entry(me).or_default().push(answer);
        out.unwrap_or_else(|e| resume_unwind(e))
    }

    /// The line has been written.
    pub(crate) fn after(&self, events: &[Value]) {
        let now = self.plays.load(SeqCst) && self.lines.load(SeqCst) == self.at;
        if now && !self.before && !self.dead.load(SeqCst) {
            self.leave(events);
        }
    }

    fn leave(&self, events: &[Value]) -> bool {
        *self.left.lock().unwrap_or_else(|e| e.into_inner()) = Some(events.to_vec());
        self.dead.store(true, SeqCst);
        self.end()
    }

    fn end(&self) -> bool {
        if !std::thread::panicking() {
            resume_unwind(Box::new(Ended));
        }
        false
    }
}

/// Plays a run up to where its process ends, if it does: then what was on
/// record.
pub(crate) fn until_it_ends<T>(
    crash: &Option<Arc<Crash>>,
    f: impl FnOnce() -> T,
) -> Result<T, Vec<Value>> {
    let Some(c) = crash else {
        return Ok(f());
    };
    c.plays.store(true, SeqCst);
    let out = catch_unwind(AssertUnwindSafe(f));
    c.plays.store(false, SeqCst);
    match out {
        Ok(out) => Ok(out),
        Err(e) => {
            let left = c.left.lock().unwrap_or_else(|e| e.into_inner()).take();
            match left {
                Some(events) => {
                    c.dead.store(false, SeqCst);
                    let lost = std::mem::take(&mut *c.unsaid());
                    let mut again = c.again.lock().unwrap_or_else(|e| e.into_inner());
                    for a in lost.into_values().flat_map(|all| all.into_iter().rev()) {
                        again.extend(a.tool);
                        (a.undo)();
                    }
                    drop(again);
                    Err(events)
                }
                None => resume_unwind(e),
            }
        }
    }
}

/// Of these lines, those that say a second time what an attempt had done before
/// its process ended: the attempt is begun again, reads back the turns and the
/// calls it has on record, and weighs them again. A test counts none of them
/// twice.
pub(crate) fn repeats<'e>(events: impl Iterator<Item = &'e Value>) -> HashSet<*const Value> {
    /// What the attempt of one step wrote, and what of an attempt cut short
    /// the one after it has not said again yet.
    #[derive(Default)]
    struct Step<'e> {
        wrote: Vec<&'e Value>,
        cut: bool,
        before: Vec<&'e Value>,
    }
    let mut out = HashSet::new();
    let mut steps: HashMap<&str, Step> = HashMap::new();
    for e in events {
        let kind = e["kind"].as_str().unwrap_or("");
        let step = steps.entry(e["addr"].as_str().unwrap_or("")).or_default();
        match kind {
            // The lines of the next run.
            "run.started" => steps.clear(),
            "task.attempt_interrupted" => {
                step.cut = true;
                step.before.append(&mut step.wrote);
                out.insert(e as *const Value);
            }
            "task.started" => {
                if std::mem::take(&mut step.cut) {
                    out.insert(e as *const Value);
                } else {
                    step.before.clear();
                }
                step.wrote.clear();
            }
            _ if e["data"]["replayed"] == true => {
                out.insert(e as *const Value);
            }
            _ => {
                let same = |b: &&Value| b["kind"] == e["kind"] && b["data"] == e["data"];
                if let Some(i) = step.before.iter().position(same) {
                    step.before.remove(i);
                    out.insert(e as *const Value);
                }
                step.wrote.push(e);
            }
        }
    }
    out
}

/// A test that no longer holds once its run was taken up again.
#[derive(Debug)]
pub struct Broken {
    /// The line it ended at, counted from 1, and what that line says:
    /// `tool.called in main/pay`.
    pub at: usize,
    pub line: String,
    pub before: bool,
    pub failures: Vec<String>,
    /// The tools that were out as it ended, and that nobody asked again:
    /// their step was over. What the test expects may hang on it.
    pub unknown: BTreeSet<String>,
}

/// What came of a test ended at each of its lines.
#[derive(Debug, Default)]
pub struct Crashed {
    pub name: String,
    /// The lines its runs write, and at how many of them it was ended.
    pub lines: usize,
    pub ended: usize,
    /// How often it was played: ended before a line, and after it.
    pub played: usize,
    pub broken: Vec<Broken>,
    /// The tools that act and were asked a second time, under the same key:
    /// the process ended between a request and its answer.
    pub again: BTreeSet<String>,
}

/// A process that ends here ends by a panic nobody is told of. One that ends in
/// a branch that plays beside others is said aloud by the thread that waits for
/// them: not that one either.
fn quiet_of_its_branches() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |p| {
            if p.payload().downcast_ref::<&str>() != Some(&"a scoped thread panicked") {
                before(p)
            }
        }));
    });
}

/// At how many of its lines a test is ended, at the most; and how many lines
/// all of that may come to, for a test that writes thousands.
const MOST_LINES: usize = 200;
const MOST_WRITTEN: usize = 40_000;

/// The lines a test is ended at: all of them, or of a long one the first of
/// each kind in each place, and others from its beginning to its end.
fn where_to_end(lines: &[String]) -> Vec<usize> {
    let most = (MOST_WRITTEN / lines.len().max(1)).clamp(10, MOST_LINES);
    if lines.len() <= most {
        return (1..=lines.len()).collect();
    }
    /// As many as `n` of these, from the first to the last.
    fn spread(all: &[usize], n: usize) -> impl Iterator<Item = usize> + '_ {
        let n = n.min(all.len());
        (0..n).map(move |k| all[k * (all.len() - 1) / (n - 1).max(1)])
    }
    // One round of a loop is like another.
    let place = |l: &String| {
        let parts = l.split('[').enumerate();
        let cut = |(i, p): (usize, &str)| match (i, p.split_once(']')) {
            (1.., Some((_, rest))) => rest.to_string(),
            _ => p.to_string(),
        };
        parts.map(cut).collect::<Vec<_>>().join("[")
    };
    let mut known = HashSet::new();
    let all: Vec<usize> = (1..=lines.len()).collect();
    let first = |at: &usize| known.insert(place(&lines[at - 1]));
    let firsts: Vec<usize> = all.iter().copied().filter(first).collect();
    let mut out: BTreeSet<usize> = spread(&firsts, most).collect();
    let left = most - out.len();
    out.extend(spread(&all, left));
    out.into_iter().collect()
}

pub fn each_line(file: &File, plan: &str, test: &TestDecl) -> Result<Crashed, Box<TestReport>> {
    quiet_of_its_branches();
    let whole = Crash::new(0, false);
    let report = crate::testing::run_test_ended(file, plan, test, whole.clone());
    if !report.failures.is_empty() {
        return Err(Box::new(report));
    }
    let lines = std::mem::take(&mut *whole.said.lock().unwrap_or_else(|e| e.into_inner()));
    let ends = where_to_end(&lines);
    let mut out = Crashed {
        name: test.name.clone(),
        lines: lines.len(),
        ended: ends.len(),
        ..Crashed::default()
    };
    for at in ends {
        for before in [true, false] {
            let c = Crash::new(at, before);
            let r = crate::testing::run_test_ended(file, plan, test, c.clone());
            out.played += 1;
            let again = std::mem::take(&mut *c.again.lock().unwrap_or_else(|e| e.into_inner()));
            let acts = |t: &String| crate::offered::one_acts(file, t);
            out.again.extend(again.into_iter().filter(acts));
            if !r.failures.is_empty() {
                let line = c.line.lock().unwrap_or_else(|e| e.into_inner()).clone();
                out.broken.push(Broken {
                    at,
                    line,
                    before,
                    unknown: not_known(&r.journal),
                    failures: r.failures,
                });
            }
        }
    }
    Ok(out)
}

/// The tools of whose last call nobody knows whether it was done.
fn not_known(journal: &[Value]) -> BTreeSet<String> {
    let told = journal.iter().filter(|e| e["kind"] == "tool.returned");
    let told = told.filter(|e| e["data"]["result"] == NOT_KNOWN);
    told.filter_map(|e| e["data"]["tool"].as_str().map(String::from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Each line of a short test. Of a long one, the first of each kind in each
    /// place, whatever the round of the loop, with its first line and its last.
    #[test]
    fn a_long_test_is_ended_at_some_of_its_lines() {
        let short: Vec<String> = (0..MOST_LINES).map(|i| format!("say in a[{i}]")).collect();
        let every: Vec<usize> = (1..=MOST_LINES).collect();
        assert_eq!(where_to_end(&short), every);
        assert!(where_to_end(&[]).is_empty());

        let mut long: Vec<String> = (0..1000).map(|i| format!("say in a[{i}].b[2]")).collect();
        long[500] = "tool.called in a[7].c[1]".into();
        long[501] = "tool.called in a[8].c[1]".into();
        let ends = where_to_end(&long);
        assert!((30..=MOST_WRITTEN / 1000).contains(&ends.len()));
        assert_eq!((ends[0], ends[ends.len() - 1]), (1, 1000));
        assert!(ends.contains(&501) && !ends.contains(&502));

        // However long, a few; and as many kinds as there is room for.
        let long: Vec<String> = (0..50_000).map(|i| format!("k{i}")).collect();
        let ends = where_to_end(&long);
        assert_eq!((ends.len(), ends[0], ends[9]), (10, 1, 50_000));
    }

    /// What an attempt says again after the end of its process is said once;
    /// what the next run says is its own.
    #[test]
    fn what_is_said_again_is_known() {
        let e = |kind: &str, data: Value| json!({"kind": kind, "addr": "1.1", "data": data});
        let all = [
            e("run.started", json!({})),
            e("task.started", json!({"n": 1})),
            e("tool.called", json!({"id": "a"})),
            e("task.attempt_interrupted", json!({})),
            e("task.started", json!({"n": 2})),
            e("tool.called", json!({"id": "a"})),
            e("tool.called", json!({"id": "a"})),
            e("agent.turn", json!({"replayed": true})),
            e("run.started", json!({})),
            e("task.started", json!({"n": 1})),
            e("tool.called", json!({"id": "a"})),
        ];
        let again = repeats(all.iter());
        let which = all.iter().enumerate();
        let which = which.filter(|(_, e)| again.contains(&(*e as *const Value)));
        let which: Vec<usize> = which.map(|(i, _)| i).collect();
        assert_eq!(which, [3, 4, 5, 7]);
    }
}
