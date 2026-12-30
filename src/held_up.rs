//! The runs a server had to leave where they were because the machine failed
//! them: their record, or a file they share with others, could not be written
//! (a full disk, a folder that went away). Nothing is wrong with the runs.
//! They are gone on with once the folder takes files again, less and less
//! often where that does not help: a run that calls a model and cannot write
//! down what it said would call it again, and pay for it, at every look.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Never longer than this between two looks at one run.
const AT_MOST: Duration = Duration::from_secs(600);
/// What a folder has to take before its runs are gone on with.
const SOME_ROOM: usize = 1 << 20;

#[derive(Default)]
pub(crate) struct HeldUp(Mutex<HashMap<String, One>>);

struct One {
    why: String,
    times: u32,
    next: Instant,
}

impl HeldUp {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<String, One>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This run was left where it is; whether that is news.
    pub fn left(&self, run: &str, why: &str, looks_every: Duration) -> bool {
        let mut all = self.all();
        let times = all.get(run).map_or(0, |o| o.times);
        let wait = looks_every.saturating_mul(1 << times.min(16)).min(AT_MOST);
        let one = One {
            why: why.to_string(),
            times: times + 1,
            // At the look before that one, where the two are as good as one.
            next: Instant::now() + wait - looks_every.min(wait) / 2,
        };
        all.insert(run.to_string(), one).is_none()
    }

    /// It was played, and nothing held it; whether something had.
    pub fn went_on(&self, run: &str) -> bool {
        self.all().remove(run).is_some()
    }

    pub fn why(&self, run: &str) -> Option<String> {
        self.all().get(run).map(|o| o.why.clone())
    }

    /// Those to go on with now, where the folder of the runs takes files.
    pub fn due(&self, runs: &Path) -> Vec<String> {
        let now = Instant::now();
        let mut due: Vec<String> = (self.all().iter())
            .filter(|(_, o)| o.next <= now)
            .map(|(run, _)| run.clone())
            .collect();
        if due.is_empty() || takes_files(runs).is_err() {
            return vec![];
        }
        due.sort();
        due
    }
}

/// Whether what failed is the machine's to put right: no room on the disk, no
/// more files to open, a folder that cannot be written. Read from the words
/// the system gives such a failure, which end every message about a file.
pub(crate) fn by_the_machine(m: &str) -> bool {
    const THEIRS: &[u32] = match cfg!(windows) {
        true => &[4, 5, 19, 39, 112, 223, 1450],
        // EIO, ENOMEM, EACCES, ENFILE, EMFILE, EFBIG, ENOSPC, EROFS, and
        // EDQUOT (Linux, macOS).
        false => &[5, 12, 13, 23, 24, 27, 28, 30, 69, 122],
    };
    let mut said = m.split("(os error ").skip(1);
    said.any(|t| {
        t.split(')')
            .next()
            .and_then(|n| n.parse().ok())
            .is_some_and(|n| THEIRS.contains(&n))
    })
}

/// Whether the system said no to what the engine did with a file of its own,
/// for whatever reason.
pub(crate) fn of_a_file(m: &str) -> bool {
    m.contains("(os error ")
}

/// What somebody who asks is told of it: the names of files are not theirs.
pub(crate) const LATER: &str = "the server cannot write or open its files at the moment (its disk may be full): nothing was done, send this again later";

/// Says on the server's own output what kept it from answering, and not for
/// each of a thousand requests.
pub(crate) fn told(m: &str) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
        *last = Some(Instant::now());
        eprintln!("leash: a request could not be served: {m}");
    }
}

/// Whether a file of some size can be written in this folder and is on its
/// disk: what a disk that is full, or cannot be written, says no to.
fn takes_files(dir: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let path = dir.join(format!(".some-room-{}", std::process::id()));
    let written = std::fs::File::create(&path).and_then(|mut f| {
        f.write_all(&vec![0; SOME_ROOM])?;
        f.sync_all()
    });
    let _ = std::fs::remove_file(&path);
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_looked_at_less_and_less_often() {
        let held = HeldUp::default();
        let every = Duration::from_millis(40);
        assert!(held.left("a", "the disk is full", every), "news");
        assert!(!held.left("a", "the disk is full", every), "said already");
        assert_eq!(held.why("a").as_deref(), Some("the disk is full"));
        let dir = std::env::temp_dir().join(format!("leash-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(held.due(&dir).is_empty(), "its moment has not come");
        std::thread::sleep(every * 2);
        assert_eq!(held.due(&dir), ["a"]);
        assert!(
            held.due(&dir.join("gone")).is_empty(),
            "nothing is written there"
        );
        assert!(held.went_on("a") && !held.went_on("a"));
        assert!(held.due(&dir).is_empty());
        let left = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(left, 0, "nothing is left in the folder");
        for _ in 0..40 {
            held.left("b", "", Duration::from_secs(30));
        }
        let next = held.all()["b"].next - Instant::now();
        assert!(next <= AT_MOST, "{next:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
