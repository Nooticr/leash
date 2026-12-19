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

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Puts `bytes` at `path` in place of what was there, durably (the file's
/// own mode for its owner alone, as `private` makes them).
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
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
    let written = (|| {
        let mut f = crate::private::options()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    sync_dir(dir)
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
