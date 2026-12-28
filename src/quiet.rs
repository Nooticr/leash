//! Waiting for an answer, and when to stop waiting for it.
//!
//! Four things end a wait before the answer is there: the `race` the request
//! is part of was won by another of its ways; the run was told to stop, and it
//! is a model that is writing; the time the step may take is
//! over (`within: 2m`); or nothing at all has come for as long as the program
//! allows (`quiet: 20s`). The last is no limit on how long the work takes:
//! every piece of an answer, a keep-alive, a line a program prints, begins
//! the count anew.

use crate::host::Halt;
use std::io::{BufRead, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// In every one of the sentences below.
pub(crate) const NO_LONGER: &str = "not waited for";

/// Said of a model or a tool whose answer nobody waits for any more.
pub(crate) const LOST: &str =
    "it was over without it (another way of a `race` came in first, or a step beside it failed): its answer was not waited for";

/// The same of a model that was writing when its run was told to stop.
const STOPPED: &str = "the run was told to stop: its answer was not waited for";

/// How often one who waits for a model looks whether its run was told to stop:
/// that is a file beside the journal.
const ASKED_EVERY: Duration = Duration::from_millis(250);

/// How often one who waits looks whether to go on.
const GLANCE: Duration = Duration::from_millis(50);

/// What ends the waits of this thread before their answer is there.
#[derive(Clone, Default)]
pub(crate) struct Watch {
    race: Option<Halt>,
    /// Who may tell the run to stop, where what is waited for is a model's
    /// words: nothing was done outside, and nobody will read them.
    stop: Option<Stop>,
    quiet: Option<Duration>,
    /// The silence the step under way allows, which stands before what its
    /// agent and its tools say.
    step: Option<Duration>,
    /// When the time is over, and how long it was.
    due: Option<(Instant, Duration)>,
    /// What the time was, for whoever reads that it is over, where the step
    /// had what was left of a longer one.
    said: Option<Duration>,
    /// The same of the one answer of a model under way (`timeout` of its agent).
    answer: Option<(Instant, Duration)>,
}

#[derive(Clone)]
struct Stop {
    halt: Halt,
    /// When it was last asked, in milliseconds since `from`.
    last: Arc<AtomicU64>,
    from: Instant,
}

impl Stop {
    fn asked(&self) -> bool {
        let now = self.from.elapsed().as_millis() as u64;
        if now < self.last.load(Ordering::Relaxed) + ASKED_EVERY.as_millis() as u64 {
            return false;
        }
        self.last.store(now, Ordering::Relaxed);
        self.halt.asked().is_some()
    }
}

thread_local! {
    static WATCH: std::cell::RefCell<Watch> = const {
        std::cell::RefCell::new(Watch { race: None, stop: None, quiet: None, step: None, due: None, said: None, answer: None })
    };
}

/// What ends the waits of this thread, for the threads that work for it.
pub(crate) fn carried() -> Carried {
    Carried(WATCH.with(|w| w.borrow().clone()))
}

#[derive(Clone)]
pub(crate) struct Carried(Watch);

impl Carried {
    pub(crate) fn here(self) {
        WATCH.with(|w| *w.borrow_mut() = self.0);
    }
}

/// While it stands, a request to a model, or one that only reads, may be
/// left behind once its race is over.
pub(crate) struct Racing;

impl Racing {
    pub(crate) fn with(halt: &Halt) -> Racing {
        let race = halt.races().then(|| halt.clone());
        WATCH.with(|w| w.borrow_mut().race = race);
        Racing
    }

    /// The same for the words of a model, which are left as well when the
    /// run is told to stop.
    pub(crate) fn words(halt: &Halt) -> Racing {
        let stop = halt.may_be_asked().then(|| Stop {
            halt: halt.clone(),
            last: Arc::default(),
            from: Instant::now(),
        });
        WATCH.with(|w| w.borrow_mut().stop = stop);
        Racing::with(halt)
    }
}

impl Drop for Racing {
    fn drop(&mut self) {
        WATCH.with(|w| {
            let mut w = w.borrow_mut();
            (w.race, w.stop) = (None, None);
        });
    }
}

/// While it stands, what is waited for is left as well when the run is told
/// to stop, by whoever then tells the other side.
pub(crate) struct Told(Option<Stop>);

impl Told {
    pub(crate) fn of(halt: &Halt) -> Told {
        let stop = halt.may_be_asked().then(|| Stop {
            halt: halt.clone(),
            last: Arc::default(),
            from: Instant::now(),
        });
        Told(WATCH.with(|w| std::mem::replace(&mut w.borrow_mut().stop, stop)))
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        let before = self.0.take();
        WATCH.with(|w| w.borrow_mut().stop = before);
    }
}

/// While it stands, what says nothing for this long is given up.
pub(crate) struct Quiet;

impl Quiet {
    /// `said`: the setting as the program writes it.
    pub(crate) fn of(said: Option<&str>) -> Quiet {
        let quiet = said
            .and_then(crate::expr::fine_ms)
            .map(|ms| Duration::from_millis(ms.max(0) as u64));
        WATCH.with(|w| {
            let mut w = w.borrow_mut();
            w.quiet = w.step.or(quiet);
        });
        Quiet
    }
}

/// While it stands, one answer of a model is not waited for any longer than
/// its agent says (`timeout: 2m`).
pub(crate) struct Answer;

impl Answer {
    pub(crate) fn of(said: Option<&str>) -> Answer {
        let due = said.and_then(crate::expr::fine_ms).map(|ms| {
            let long = Duration::from_millis(ms.max(0) as u64);
            (Instant::now() + long, long)
        });
        WATCH.with(|w| w.borrow_mut().answer = due);
        Answer
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        WATCH.with(|w| w.borrow_mut().answer = None);
    }
}

thread_local! {
    static TRIES: std::cell::Cell<u64> = const { std::cell::Cell::new(MODEL_TRIES) };
}

/// How many times a request to a model is sent at most while its service is
/// busy or briefly down, when its agent does not say.
const MODEL_TRIES: u64 = 4;

/// While it stands, this thread sends a request to a model at most as many
/// times as its agent says (`tries: 1`).
pub(crate) struct Tries(u64);

impl Tries {
    pub(crate) fn of(said: Option<u64>) -> Tries {
        Tries(TRIES.replace(said.unwrap_or(MODEL_TRIES)))
    }
}

impl Drop for Tries {
    fn drop(&mut self) {
        TRIES.set(self.0);
    }
}

pub(crate) fn tries() -> u64 {
    TRIES.get()
}

impl Drop for Quiet {
    fn drop(&mut self) {
        WATCH.with(|w| {
            let mut w = w.borrow_mut();
            w.quiet = w.step;
        });
    }
}

/// What a step says of the time it has, in milliseconds.
#[derive(Clone, Copy, Default)]
pub(crate) struct Limits {
    pub within: Option<u64>,
    pub quiet: Option<u64>,
    /// The time of the steps it is one of, where `within` is what is left of
    /// it (`try within 10m { ... }`).
    pub of: Option<u64>,
}

/// While it stands, no wait of this thread goes on past the time its step
/// has, nor past the silence it allows. A step within a step has its own, and
/// not those of the one around it.
pub(crate) struct Due(
    Option<(Instant, Duration)>,
    Option<Duration>,
    Option<Duration>,
);

impl Due {
    pub(crate) fn of(limits: Limits) -> Due {
        let due = limits.within.map(|ms| {
            let long = Duration::from_millis(ms);
            (Instant::now() + long, long)
        });
        let of = limits.of.map(Duration::from_millis);
        Due::set(due, limits.quiet.map(Duration::from_millis), of)
    }

    /// What stood before is given back.
    fn set(
        due: Option<(Instant, Duration)>,
        step: Option<Duration>,
        said: Option<Duration>,
    ) -> Due {
        WATCH.with(|w| {
            let mut w = w.borrow_mut();
            w.quiet = step;
            Due(
                std::mem::replace(&mut w.due, due),
                std::mem::replace(&mut w.step, step),
                std::mem::replace(&mut w.said, said),
            )
        })
    }
}

impl Drop for Due {
    fn drop(&mut self) {
        WATCH.with(|w| {
            let mut w = w.borrow_mut();
            (w.due, w.step, w.quiet, w.said) = (self.0, self.1, self.1, self.2);
        });
    }
}

/// How long the step under way may take, in milliseconds, if it says.
pub(crate) fn allowed() -> Option<u64> {
    WATCH.with(|w| w.borrow().due.map(|(_, long)| long.as_millis() as u64))
}

/// `limit`, or what is left of the time of the step under way when that is
/// less.
pub(crate) fn at_most(limit: Duration) -> Duration {
    let (due, answer) = WATCH.with(|w| (w.borrow().due, w.borrow().answer));
    [due, answer]
        .into_iter()
        .flatten()
        .fold(limit, |l, (at, _)| {
            l.min(at.saturating_duration_since(Instant::now()))
        })
}

/// Why the step under way is over, if the time it had is.
pub(crate) fn overdue() -> Option<String> {
    WATCH.with(|w| w.borrow().overdue())
}

/// The same, or that what only reads is waited for no more: another way of
/// its race has won.
pub(crate) fn ended() -> Option<String> {
    WATCH.with(|w| w.borrow().ended())
}

/// The same in a test, where nothing takes longer than it says.
pub(crate) fn late_of(ms: u64) -> String {
    let said = WATCH.with(|w| w.borrow().said);
    late(said.map_or(ms, |of| of.as_millis() as u64))
}

/// What a step that took longer than it may failed with.
fn late(ms: u64) -> String {
    let long = crate::runtime::spelled(ms);
    format!("it was not done within {long}, and it was not waited for any longer")
}

/// What a model whose answer took longer than its agent allows failed with.
fn late_answer(ms: u64) -> String {
    let long = crate::runtime::spelled(ms);
    format!(
        "its answer was not done within {long} (`timeout`), and it was not waited for any longer"
    )
}

/// How long the wait under way may hear nothing, if the program says.
pub(crate) fn limit() -> Option<Duration> {
    WATCH.with(|w| w.borrow().quiet)
}

/// How often an agent of another program is asked how its work stands before
/// it is said to have gone quiet: a question lost on the way is no reason to
/// have the work done again.
const LOOKS: usize = 3;

/// What `look` gives, which only asks and can be asked again: once more where
/// no answer came, unless the time for the whole is over.
pub(crate) fn looked<T>(
    until: Instant,
    mut look: impl FnMut() -> Result<T, String>,
    unheard: impl Fn(&str) -> bool,
) -> Result<T, String> {
    let mut nth = 1;
    loop {
        let why = match look() {
            Err(why) if nth < LOOKS && unheard(&why) => why,
            other => return other,
        };
        let watch = WATCH.with(|w| w.borrow().clone());
        if watch.ended().is_some() || Instant::now() >= until {
            return Err(why);
        }
        nth += 1;
    }
}

/// What a wait that heard nothing for so long failed with.
pub(crate) fn said(quiet: Duration) -> String {
    let long = crate::runtime::spelled(quiet.as_millis() as u64);
    format!("it went quiet: nothing came for {long}, and it was not waited for any longer")
}

/// The watch of this thread's wait, when there is anything to look out for.
pub(crate) fn watched() -> Option<Watch> {
    WATCH.with(|w| {
        let w = w.borrow();
        (w.stop.is_some() || w.quiet.is_some() || w.ends()).then(|| w.clone())
    })
}

impl Watch {
    /// Whether something else than a silence may end the wait: another way of
    /// its race, or the time its step has.
    pub(crate) fn ends(&self) -> bool {
        self.race.is_some() || self.due.is_some() || self.answer.is_some()
    }

    pub(crate) fn lost(&self) -> bool {
        self.race.as_ref().is_some_and(Halt::lost)
    }

    /// Why to stop waiting, when the last sign of life was so long ago.
    pub(crate) fn over(&self, silent: Duration) -> Option<String> {
        self.ended()
            .or_else(|| self.quiet.filter(|q| silent >= *q).map(said))
    }

    fn overdue(&self) -> Option<String> {
        let over = |due: Option<(Instant, Duration)>| {
            due.filter(|(at, _)| Instant::now() >= *at)
                .map(|(_, long)| long.as_millis() as u64)
        };
        let said = |ms| self.said.map_or(ms, |of| of.as_millis() as u64);
        over(self.due)
            .map(|ms| late(said(ms)))
            .or_else(|| over(self.answer).map(late_answer))
    }

    /// Why to stop asking again, whatever the last try gave.
    pub(crate) fn ended(&self) -> Option<String> {
        self.lost()
            .then(|| LOST.to_string())
            .or_else(|| self.stop.as_ref()?.asked().then(|| STOPPED.to_string()))
            .or_else(|| self.overdue())
    }

    /// The next look: soon, for a race; no later than the silence allows.
    pub(crate) fn glance(&self, silent: Duration) -> Duration {
        let soon = match (&self.race, &self.stop) {
            (Some(_), _) => GLANCE,
            (None, Some(_)) => ASKED_EVERY,
            _ => Duration::from_secs(1),
        };
        let quiet = self.quiet.map(|q| q.saturating_sub(silent));
        let left = |due: Option<(Instant, Duration)>| {
            due.map(|(at, _)| at.saturating_duration_since(Instant::now()))
        };
        let next = [quiet, left(self.due), left(self.answer)]
            .into_iter()
            .flatten()
            .fold(soon, Ord::min);
        next.max(Duration::from_millis(1))
    }
}

/// When whoever works on an answer last gave a sign of life.
#[derive(Clone)]
pub(crate) struct Pulse(Arc<(Instant, AtomicU64)>);

impl Pulse {
    pub(crate) fn new() -> Pulse {
        Pulse(Arc::new((Instant::now(), AtomicU64::new(0))))
    }

    pub(crate) fn beat(&self) {
        let now = self.0 .0.elapsed().as_millis() as u64;
        self.0 .1.store(now, Ordering::Relaxed);
    }

    pub(crate) fn silent(&self) -> Duration {
        let last = Duration::from_millis(self.0 .1.load(Ordering::Relaxed));
        self.0 .0.elapsed().saturating_sub(last)
    }
}

/// What `f` gives, unless there is a reason to stop waiting for it first.
/// `f` then goes on by itself until its answer comes, and drops it: a
/// request that left cannot be unmade.
pub(crate) fn attended<T: Send + 'static>(
    watch: &Watch,
    f: impl FnOnce(&Pulse) -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let pulse = Pulse::new();
    let beats = pulse.clone();
    std::thread::spawn(move || {
        let _ = tx.send(f(&beats));
    });
    loop {
        match rx.recv_timeout(watch.glance(pulse.silent())) {
            Ok(v) => return Ok(v),
            Err(RecvTimeoutError::Disconnected) => {
                return Err("the request ended without an answer".into())
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(why) = watch.over(pulse.silent()) {
                    return Err(why);
                }
            }
        }
    }
}

/// The lines of an answer that comes in pieces, until there is a reason to
/// stop: the connection is then closed, and the model stops writing.
pub(crate) fn lines(
    watch: Watch,
    reader: impl BufRead + Send + 'static,
) -> impl Iterator<Item = std::io::Result<String>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    std::thread::spawn(move || {
        for line in reader.lines() {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let mut last = Instant::now();
    std::iter::from_fn(move || loop {
        if let Some(why) = watch.ended() {
            return Some(Err(std::io::Error::other(why)));
        }
        match rx.recv_timeout(watch.glance(last.elapsed())) {
            Ok(line) => {
                last = Instant::now();
                return Some(line);
            }
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {
                if let Some(why) = watch.over(last.elapsed()) {
                    return Some(Err(std::io::Error::other(why)));
                }
            }
        }
    })
}

/// What is said of an answer that is not read to its end.
pub(crate) const TOO_LONG: &str = "the answer is more than 10 MB, the most a step is given: a tool declared `-> File` keeps it as a file, up to 512 MB";

/// The same with nobody watching.
pub(crate) fn body_of(resp: ureq::Response) -> std::io::Result<String> {
    let ctype = resp.header("content-type").unwrap_or("").to_string();
    let mut all = vec![];
    resp.into_reader()
        .take(crate::amount::STEP as u64 + 1)
        .read_to_end(&mut all)?;
    match all.len() > crate::amount::STEP {
        true => Err(std::io::Error::other(TOO_LONG)),
        false => Ok(crate::web::decoded(all, &ctype)),
    }
}

/// A body read to its end, every piece of it a sign of life. The same bound
/// as `ureq::Response::into_string`: ten megabytes.
pub(crate) fn body(resp: ureq::Response, pulse: &Pulse) -> std::io::Result<String> {
    let ctype = resp.header("content-type").unwrap_or("").to_string();
    let mut from = resp.into_reader();
    let mut all = vec![];
    let mut piece = [0u8; 16 * 1024];
    loop {
        pulse.beat();
        match from.read(&mut piece)? {
            0 => return Ok(crate::web::decoded(all, &ctype)),
            n => all.extend_from_slice(&piece[..n]),
        }
        if all.len() > crate::amount::STEP {
            return Err(std::io::Error::other(TOO_LONG));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_says_nothing_is_given_up_and_what_goes_on_is_not() {
        let watch = Watch {
            quiet: Some(Duration::from_millis(200)),
            ..Watch::default()
        };
        let slow = attended(&watch, |_| std::thread::sleep(Duration::from_secs(5)));
        assert!(slow.unwrap_err().contains("went quiet"));
        // Three times as long as the silence allowed, and never silent.
        let busy = attended(&watch, |pulse| {
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(50));
                pulse.beat();
            }
            7
        });
        assert_eq!(busy, Ok(7));
    }

    #[test]
    fn the_silence_is_said_as_it_was_written() {
        assert!(said(Duration::from_secs(20)).contains("nothing came for 20s"));
        assert!(said(Duration::from_millis(1500)).contains("nothing came for 1s500ms"));
    }

    #[test]
    fn a_guard_that_ends_leaves_the_other_standing() {
        let _race = Racing::with(&Halt::default());
        {
            let _quiet = Quiet::of(Some("20s"));
            assert_eq!(limit(), Some(Duration::from_secs(20)));
        }
        assert_eq!(limit(), None);
        assert!(watched().is_none());
    }
}
