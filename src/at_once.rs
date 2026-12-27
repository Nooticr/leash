//! `concurrent: 4` of an agent: the requests to its model that are under way
//! at once, over every run this process plays. One more waits its turn, the
//! first that came first.

use crate::ast::AgentDecl;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How soon one that waits looks whether it is still wanted.
const LOOK: Duration = Duration::from_millis(50);

/// The requests of one agent: how many are under way, and the numbers those
/// that wait were given as they came.
#[derive(Default)]
struct Queue {
    under_way: u64,
    next: u64,
    waiting: BTreeSet<u64>,
}

static QUEUES: Mutex<Option<HashMap<String, Queue>>> = Mutex::new(None);
static MOVED: Condvar = Condvar::new();

fn queues() -> MutexGuard<'static, Option<HashMap<String, Queue>>> {
    QUEUES.lock().unwrap_or_else(|e| e.into_inner())
}

/// A request that is under way: when it is dropped, the next one goes.
pub(crate) struct Place {
    of: Option<String>,
    /// How long it waited for its turn.
    pub waited: Duration,
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(of) = &self.of {
            left(of, |q| q.under_way -= 1);
        }
    }
}

fn left(of: &str, change: impl FnOnce(&mut Queue)) {
    let mut all = queues();
    if let Some(all) = all.as_mut() {
        if let Some(q) = all.get_mut(of) {
            change(q);
            if q.under_way == 0 && q.waiting.is_empty() {
                all.remove(of);
            }
        }
    }
    drop(all);
    MOVED.notify_all();
}

/// Waits until one of the agent's places is free, and takes it. `over` says
/// why it is waited for no longer.
pub(crate) fn place(
    agent: &AgentDecl,
    program: Option<&Path>,
    over: impl Fn() -> Option<String>,
) -> Result<Place, String> {
    let Some(most) = agent.concurrent else {
        let (of, waited) = (None, Duration::ZERO);
        return Ok(Place { of, waited });
    };
    let root = program.map(|p| p.to_string_lossy()).unwrap_or_default();
    let of = format!("{root}\n{}", agent.name);
    let began = Instant::now();
    let mut all = queues();
    let q = all
        .get_or_insert_with(HashMap::new)
        .entry(of.clone())
        .or_default();
    let mine = q.next;
    q.next += 1;
    q.waiting.insert(mine);
    loop {
        let q = all.get_or_insert_with(HashMap::new);
        let q = q.entry(of.clone()).or_default();
        if q.under_way < most && q.waiting.first() == Some(&mine) {
            q.waiting.remove(&mine);
            q.under_way += 1;
            // There may be room for the one behind it too.
            drop(all);
            MOVED.notify_all();
            let waited = began.elapsed();
            let of = Some(of);
            return Ok(Place { of, waited });
        }
        let woken = MOVED.wait_timeout(all, LOOK);
        all = woken.unwrap_or_else(|e| e.into_inner()).0;
        if let Some(why) = over() {
            drop(all);
            left(&of, |q| {
                q.waiting.remove(&mine);
            });
            return Err(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn agent(name: &str, most: u64) -> AgentDecl {
        let src = format!(
            "agent {name} {{ provider: anthropic  model: \"claude-haiku-5-5\"  concurrent: {most} }}\nmain() -> Text {{ return \"x\" }}"
        );
        let p = crate::Program::parse(&src).unwrap();
        p.file.agents[0].clone()
    }

    #[test]
    fn no_more_go_than_there_is_room_for_and_all_of_them_do() {
        let a = agent("narrow", 3);
        let (now, most, done) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
        std::thread::scope(|s| {
            for _ in 0..20 {
                s.spawn(|| {
                    let _held = place(&a, None, || None).unwrap();
                    let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(n, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(5));
                    now.fetch_sub(1, Ordering::SeqCst);
                    done.fetch_add(1, Ordering::SeqCst);
                });
            }
        });
        let said = (most.into_inner(), done.into_inner());
        assert_eq!(said, (3, 20));
    }

    #[test]
    fn one_that_is_not_waited_for_leaves_its_turn_to_the_next() {
        let a = agent("alone", 1);
        let first = place(&a, None, || None).unwrap();
        let gave_up = place(&a, None, || Some("over".into()));
        assert_eq!(gave_up.err().as_deref(), Some("over"));
        // Another program's agent of that name has places of its own.
        let elsewhere = place(&a, Some(Path::new("/elsewhere")), || None);
        assert!(elsewhere.is_ok());
        std::thread::scope(|s| {
            let next = s.spawn(|| place(&a, None, || None).unwrap().waited);
            std::thread::sleep(Duration::from_millis(30));
            drop(first);
            assert!(next.join().unwrap() >= Duration::from_millis(20));
        });
    }
}
