//! The whole path of what is there: absolute, with every link followed, and
//! as people and other programs write it.
//!
//! Windows gives such a path in a form of its own (`\\?\C:\work\main.leash`).
//! An editor cannot open an address made of it, `cmd` refuses it as the
//! folder to begin in, and nobody has typed it. So the plain form is given
//! wherever it names the same file. All of the engine asks here, so that two
//! paths compared (is this file inside that folder?) are written alike.

use std::path::{Path, PathBuf};

pub fn path(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(plain)
}

/// The same, asked of the path.
pub trait Real {
    fn real(&self) -> std::io::Result<PathBuf>;
}

impl Real for Path {
    fn real(&self) -> std::io::Result<PathBuf> {
        path(self)
    }
}

/// A file as it is shown: in what is said of a program, and in the reports
/// that other tools read. A name from where one stands is written with `/` on
/// every system, so what is said there is the same; Windows reads it too.
pub fn shown(p: impl AsRef<Path>) -> String {
    let p = p.as_ref();
    let name = p.to_string_lossy();
    if cfg!(windows) && (p.is_relative() || name.contains('/')) {
        return name.replace('\\', "/");
    }
    name.to_string()
}

#[cfg(not(windows))]
fn plain(p: PathBuf) -> PathBuf {
    p
}

#[cfg(windows)]
fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(without_prefix) {
        Some(s) => PathBuf::from(s),
        None => p,
    }
}

/// `\\?\C:\work` as `C:\work`, and `\\?\UNC\host\share` as `\\host\share`;
/// `None` where the plain form would name something else: Windows drops the
/// dots and spaces a name ends in, and takes some names for devices.
#[cfg(any(windows, test))]
fn without_prefix(p: &str) -> Option<String> {
    let rest = p.strip_prefix(r"\\?\")?;
    let (head, names) = match rest.strip_prefix(r"UNC\") {
        Some(shared) => (r"\\", shared),
        None => {
            let b = rest.as_bytes();
            let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && &b[1..3] == br":\";
            ("", rest.get(3..).filter(|_| drive)?)
        }
    };
    let odd = |name: &str| {
        let device = name.split('.').next().unwrap_or("").trim_end();
        let device = device.to_ascii_uppercase();
        let numbered = |of: &str| {
            let n = device
                .strip_prefix(of)
                .map(|n| n.chars().collect::<Vec<_>>());
            n.is_some_and(|n| matches!(n[..], ['0'..='9' | '¹' | '²' | '³']))
        };
        name.ends_with(['.', ' '])
            || name.contains('/')
            || matches!(
                &*device,
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || numbered("COM")
            || numbered("LPT")
    };
    let odd = names.split('\\').any(odd);
    (!odd).then(|| match head {
        "" => rest.to_string(),
        head => format!("{head}{names}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_path_is_written_as_people_write_it() {
        let plain = |p: &str| without_prefix(p);
        let some = |p: &str| Some(p.to_string());
        assert_eq!(
            plain(r"\\?\C:\work\main.leash"),
            some(r"C:\work\main.leash")
        );
        assert_eq!(plain(r"\\?\C:\"), some(r"C:\"));
        assert_eq!(plain(r"\\?\UNC\files\team\a"), some(r"\\files\team\a"));
        // What the plain form would lose, or take for something else.
        for p in [
            r"\\?\C:\work\nul",
            r"\\?\C:\work\Con.txt",
            r"\\?\C:\com1\a",
            r"\\?\C:\work\LPT9.log",
            r"\\?\C:\work\ends.",
            r"\\?\C:\work \a",
            r"\\?\Volume{b75e2c83-0000-0000-0000-602f00000000}\a",
            r"C:\work",
            "/work/main.leash",
        ] {
            assert_eq!(plain(p), None, "{p}");
        }
        assert_eq!(
            plain(r"\\?\C:\computer\console"),
            some(r"C:\computer\console")
        );
    }

    #[test]
    fn links_are_followed_and_what_is_not_there_is_an_error() {
        let here = Path::new(".").real().unwrap();
        assert!(here.is_absolute());
        assert_eq!(here, path(&here).unwrap());
        assert!(Path::new("no/such/thing").real().is_err());
    }
}
