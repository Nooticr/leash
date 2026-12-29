//! Files that hold what a run held: customers' words, tool answers, keys'
//! shadows. A journal is read by the people who follow the run, not by every
//! account of the machine: on a system that has permissions, what the engine
//! creates for itself is created for its owner alone (`0600` for a file,
//! `0700` for a folder). A file that already exists keeps the mode its owner
//! gave it, and a folder is not changed after the fact: people may share
//! `runs/` on purpose.

use std::fs::OpenOptions;
use std::path::Path;

/// Options for a file made for its owner alone, if it is made.
pub fn options() -> OpenOptions {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut o = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o
}

/// A file opened for appending, made private if it is made.
pub fn append(path: impl AsRef<Path>) -> std::io::Result<std::fs::File> {
    options().create(true).append(true).open(path)
}

/// A file that must not exist yet, made private.
pub fn create_new(path: impl AsRef<Path>) -> std::io::Result<std::fs::File> {
    options().write(true).create_new(true).open(path)
}

/// A file written whole and flushed to the disk, made private if it is made.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    written(path.as_ref(), bytes.as_ref())?.sync_all()
}

/// The same, for what may be lost with the power: nothing goes by it.
pub fn note(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    written(path.as_ref(), bytes.as_ref()).map(|_| ())
}

fn written(path: &Path, bytes: &[u8]) -> std::io::Result<std::fs::File> {
    use std::io::Write;
    let mut f = options()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    f.write_all(bytes)?;
    Ok(f)
}

/// A folder and the ones above it that are missing, those made private.
pub fn create_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    crate::durable::make_dirs(path.as_ref(), |p| b.create(p))
}

/// Whether anyone but the owner can read the file, on a system that says.
pub fn readable_by_others(path: impl AsRef<Path>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o044 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &std::path::Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn what_the_engine_creates_is_the_owners_alone() {
        let dir = std::env::temp_dir().join(format!("leash-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runs = dir.join("a").join("runs");
        super::create_dir_all(&runs).unwrap();
        assert_eq!(mode(&runs), 0o700);
        let journal = runs.join("r.jsonl");
        {
            use std::io::Write;
            writeln!(super::append(&journal).unwrap(), "{{}}").unwrap();
        }
        assert_eq!(mode(&journal), 0o600);
        // A file somebody made, and shared on purpose, keeps its mode.
        std::fs::set_permissions(&journal, std::fs::Permissions::from_mode(0o640)).unwrap();
        let _ = super::append(&journal).unwrap();
        assert_eq!(mode(&journal), 0o640);
        assert!(super::readable_by_others(&journal));
        assert!(super::create_new(&journal).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
