//! How a file of the program ends its lines.
//!
//! Git hands out the same program with `\n` on one machine and `\r\n` on
//! another (`core.autocrlf`, as Git for Windows is set up). It is one
//! program: it has one plan, and its agents read the same words. So a line
//! break in a text of the program is `\n`, whatever its file has; `\r` is
//! there where it is written (`"\r\n"`). What a run reads from a file
//! (`read("orders.csv")`) is given as it stands.

use std::cell::Cell;

thread_local! {
    static AS_IT_STANDS: Cell<bool> = const { Cell::new(false) };
}

/// A text of the program, its lines ended by `\n`.
pub(crate) fn plain(text: String) -> String {
    if !text.contains("\r\n") || kept() {
        return text;
    }
    text.replace("\r\n", "\n")
}

/// The same, of a file that may be no text at all: one with a zero byte is
/// left alone, as git leaves it.
pub(crate) fn plain_bytes(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.contains(&0) || kept() {
        return bytes;
    }
    match String::from_utf8(bytes) {
        Ok(text) => plain(text).into_bytes(),
        Err(e) => e.into_bytes(),
    }
}

/// Whether the `\r` of a line's end is read as part of a text.
pub(crate) fn kept() -> bool {
    AS_IT_STANDS.with(Cell::get)
}

/// Reads a program as Leash 2.8.0 did, which left the `\r` in its texts: a
/// version kept by it is known by the plan it had then.
pub(crate) fn as_it_stands<T>(read: impl FnOnce() -> T) -> T {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            AS_IT_STANDS.with(|k| k.set(self.0));
        }
    }
    let _back = Back(AS_IT_STANDS.with(|k| k.replace(true)));
    read()
}

/// A text laid out anew, with the lines ended as those of the one it is
/// made from.
pub(crate) fn like(from: &str, made: String) -> String {
    match from.split_once('\n') {
        Some((first, _)) if first.ends_with('\r') => made.replace('\n', "\r\n"),
        _ => made,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_end_is_read_one_way_unless_a_kept_version_is_read() {
        assert_eq!(plain("a\r\nb\rc\n".into()), "a\nb\rc\n");
        assert_eq!(plain_bytes(b"a\r\n\xff".to_vec()), b"a\r\n\xff");
        assert_eq!(plain_bytes(b"a\r\n\0".to_vec()), b"a\r\n\0");
        assert_eq!(plain_bytes(b"a\r\n".to_vec()), b"a\n");
        let then = as_it_stands(|| plain("a\r\n".into()));
        assert_eq!(then, "a\r\n");
        assert_eq!(plain("a\r\n".into()), "a\n");
        assert_eq!(like("x\r\ny", "1\n2\n".into()), "1\r\n2\r\n");
        assert_eq!(like("x\ny\r\n", "1\n2\n".into()), "1\n2\n");
    }
}
