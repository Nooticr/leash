//! Replacing a file so that what was acknowledged outlives a crash.
//!
//! A rename alone is atomic for whoever reads the folder now, not for the
//! disk: after a power cut the new name can point at a file whose bytes never
//! reached it (an empty board, a token store with no tokens), and the rename
//! itself can be lost with the folder's entry. So the bytes are written to a
//! file of their own, flushed, renamed over the old one, and the folder
//! flushed too. A reader sees the old file or the new one, whole, before and
//! after a crash; a writer that dies before the rename leaves only its
//! temporary file, which the next write of the same file does not read.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The files whose leftovers this process has looked for already.
static SWEPT: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// How old a temporary file must be to be taken for a dead writer's: a live
/// one renames its own within the time of one write.
const LEFTOVER: Duration = Duration::from_secs(600);

/// Puts `bytes` at `path` in place of what was there, durably (the file's
/// own mode for its owner alone, as `private` makes them).
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    put(path, bytes, crate::private::options(), None)
}

/// The same for a file of a program (its source, its locks), which people
/// share: read by whom it was, and where a link leads.
pub fn rewrite(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let whole = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let as_it_was = std::fs::metadata(&whole).ok().map(|m| m.permissions());
    put(&whole, bytes, std::fs::OpenOptions::new(), as_it_was)
}

fn put(
    path: &Path,
    bytes: &[u8],
    mut options: std::fs::OpenOptions,
    may: Option<std::fs::Permissions>,
) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    // A name of its own for each writer: two writers of one file never
    // write into one temporary file.
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    sweep(dir, &name);
    let written = (|| {
        let mut f = options.write(true).create(true).truncate(true).open(&tmp)?;
        f.write_all(bytes)?;
        if let Some(may) = &may {
            f.set_permissions(may.clone())?;
        }
        f.sync_all()?;
        drop(f);
        rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // Once renamed, the new bytes are what every reader sees: an error now
    // would have a caller try again a write that is done (a second item where
    // one was added). The folder not flushed is said, not returned.
    if let Err(e) = sync_dir(dir) {
        eprintln!(
            "leash: {} was written, but its folder could not be flushed ({e}): a power cut now could lose the change",
            path.display()
        );
    }
    Ok(())
}

/// Removes a folder with all that is in it. Windows does not everywhere let
/// go of a file marked as read only, and git marks its own so: the mark is
/// taken away first.
pub fn remove_dir_all(dir: &Path) -> std::io::Result<()> {
    let done = std::fs::remove_dir_all(dir);
    if cfg!(unix) || done.is_ok() || !dir.exists() {
        return done;
    }
    let mut folders = vec![dir.to_path_buf()];
    while let Some(d) = folders.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let Ok(m) = e.path().symlink_metadata() else {
                continue;
            };
            if m.is_dir() {
                folders.push(e.path());
            } else if m.permissions().readonly() {
                let mut may = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)] // Windows alone comes here.
                may.set_readonly(false);
                let _ = std::fs::set_permissions(e.path(), may);
            }
        }
    }
    std::fs::remove_dir_all(dir)
}

/// `from` moved to `to`, in place of what was there.
///
/// Windows refuses it while another program (a reader of an older kind, a
/// scanner, a backup) has either of them open, which lasts for a moment: it is
/// asked again for up to two seconds.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<()> {
    let began = Instant::now();
    loop {
        let e = match std::fs::rename(&from, &to) {
            Err(e) if cfg!(windows) => e,
            done => return done,
        };
        // Access denied, or in use by another.
        let held = matches!(e.raw_os_error(), Some(5 | 32 | 33));
        if !held || began.elapsed() > Duration::from_secs(2) || !from.as_ref().exists() {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The temporary files of `name` that writers which died before their rename
/// left in `dir`, removed: looked for once a process, at its first write of
/// that file, and only those old enough not to be a live writer's.
fn sweep(dir: &Path, name: &str) {
    let key = dir.join(name);
    {
        let mut swept = SWEPT.lock().unwrap_or_else(|e| e.into_inner());
        if !swept.get_or_insert_with(HashSet::new).insert(key) {
            return;
        }
    }
    let prefix = format!(".{name}.");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().to_string();
        if !(file.starts_with(&prefix) && file.ends_with(".tmp")) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > LEFTOVER);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `f` run while this process holds the system's lock on `lock` (`flock`,
/// `LockFileEx`), waiting for it at most `wait`. The lock is held by the
/// open file, so a holder that dies lets go with its process, and no waiter
/// ever takes a lock that is still held. The file is never removed: a waiter
/// that opened it would then hold a lock on a file nobody else sees.
pub fn locked<T>(
    lock: &Path,
    wait: Duration,
    what: &str,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let held = hold(lock, wait, what)?;
    let out = f();
    let _ = held.unlock();
    out
}

/// Whether what `hold` said is that the lock stayed busy: nothing was done,
/// and the same thing asked again a moment later may well be.
pub fn busy(m: &str) -> bool {
    m.contains(BUSY)
}

const BUSY: &str = "is locked by another writer";

/// The same lock, held until the file is let go of.
pub fn hold(lock: &Path, wait: Duration, what: &str) -> Result<std::fs::File, String> {
    if let Some(dir) = lock.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = crate::private::create_dir_all(dir);
    }
    let file = crate::private::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
        .map_err(|e| format!("{}: {e}", lock.display()))?;
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) => {
                if began.elapsed() > wait {
                    return Err(format!("{what} {BUSY} (for more than {}s)", wait.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(format!("{}: {e}", lock.display())),
        }
    }
    Ok(file)
}

/// Flushes a folder's entries: a file renamed or made in it stays there
/// after a crash. A system that cannot open a folder for this (Windows) has
/// nothing to flush that way.
pub fn sync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

#[cfg(test)]
mod busy_tests {
    use super::*;

    #[test]
    fn a_lock_that_stays_busy_is_told_from_what_is_wrong() {
        let dir = std::env::temp_dir().join(format!("leash-busy-{}", std::process::id()));
        let lock = dir.join("a.lock");
        let held = hold(&lock, Duration::from_millis(1), "the runs of one").unwrap();
        let m = hold(&lock, Duration::from_millis(40), "the runs of one").unwrap_err();
        assert!(busy(&m), "{m}");
        drop(held);
        assert!(hold(&lock, Duration::from_millis(40), "it").is_ok());
        let m = hold(&dir, Duration::from_millis(1), "it").unwrap_err();
        assert!(!busy(&m), "{m}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program's file is read by whom it was, and stays where its link
    /// leads; nothing else is left beside it.
    #[test]
    #[cfg(unix)]
    fn a_file_of_a_program_is_replaced_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("leash-rewrite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shared")).unwrap();
        let (real, link) = (dir.join("shared/main.leash"), dir.join("main.leash"));
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o664)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        rewrite(&link, b"new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o664);
        assert_eq!(std::fs::read_dir(dir.join("shared")).unwrap().count(), 1);
        // One that was not there is made.
        rewrite(&dir.join("packages.lock"), b"{}").unwrap();
        assert_eq!(std::fs::read(dir.join("packages.lock")).unwrap(), b"{}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
