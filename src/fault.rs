//! Where a text stopped reading as Leash: the very characters, kept beside
//! the error that says so.
//!
//! An error of the compiler is a text (`line 12: ...`) that goes through many
//! hands before it is shown. It names a line and no column, and who shows it
//! looks on that line for the first name it quotes. That serves an error
//! about a name of the program. An error of the reader quotes what it
//! *expected*, which the line may hold elsewhere: the mark then lands on a
//! word that is right.
//!
//! So the lexer and the parser say here where they stopped, as they make the
//! error, and [`place`] gives it back to who shows that same error. The last
//! one is kept, and those the reader goes on after ([`keep`]).

use std::cell::RefCell;

#[derive(Clone)]
struct Fault {
    /// The error, without its `line N: `.
    message: String,
    /// The line it names, in its file.
    line: usize,
    /// From where to where it is about, in bytes of the text being read.
    span: (usize, usize),
    seen: Seen,
}

/// A stretch of a text as it is shown: the row, and columns from 1.
#[derive(Clone)]
struct Seen {
    line: usize,
    column: usize,
    end_column: usize,
    /// The whole row, to know it again.
    row: String,
}

thread_local! {
    static LAST: RefCell<Option<Fault>> = const { RefCell::new(None) };
    static KEPT: RefCell<Vec<Fault>> = const { RefCell::new(vec![]) };
}

/// `line N: message`, about the bytes `span` of `src`. `line` is the line as
/// the compiler numbers it: the n-th file's from n million.
pub(crate) fn at(src: &str, span: (usize, usize), line: usize, message: &str) -> String {
    LAST.with(|l| {
        *l.borrow_mut() = Some(Fault {
            message: message.to_string(),
            line: line % crate::FILE_SPAN,
            span,
            seen: see(src, span),
        })
    });
    format!("line {line}: {message}")
}

/// The last error was about a value written inside a text of `src`, whose
/// first byte is at `from`: its place is one of `src` from now on.
pub(crate) fn inside(src: &str, from: usize) {
    LAST.with(|l| {
        if let Some(f) = l.borrow_mut().as_mut() {
            f.span = (f.span.0 + from, f.span.1 + from);
            f.seen = see(src, f.span);
        }
    });
}

/// The last error is worded so, and said of `line`: it is about the same
/// characters.
pub(crate) fn said_of(line: usize, message: &str) -> String {
    LAST.with(|l| {
        if let Some(f) = l.borrow_mut().as_mut() {
            f.line = line % crate::FILE_SPAN;
            f.message = message.to_string();
        }
    });
    format!("line {line}: {message}")
}

/// The reader says the last error and goes on: its place is kept, with those
/// of the errors before it.
pub(crate) fn keep() {
    let Some(f) = LAST.with(|l| l.borrow().clone()) else {
        return;
    };
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        if k.len() >= 1000 {
            k.drain(..500);
        }
        k.push(f);
    });
}

/// The error `line N: message`, kept, is worded otherwise from now on.
pub(crate) fn reworded(error: &str, better: &str) -> String {
    let message = |e: &str| e.split_once(": ").map(|(_, m)| m.to_string());
    if let (Some(old), Some(new)) = (message(error), message(better)) {
        KEPT.with(|k| {
            if let Some(f) = k.borrow_mut().iter_mut().rev().find(|f| f.message == old) {
                f.message = new;
            }
        });
    }
    better.to_string()
}

/// The bytes the error `line N: message` is about, when it is the last one
/// made with its place.
pub(crate) fn span_of(error: &str) -> Option<(usize, usize)> {
    let (line, message) = error.strip_prefix("line ")?.split_once(": ")?;
    let line = line.parse::<usize>().ok()? % crate::FILE_SPAN;
    LAST.with(|l| {
        let l = l.borrow();
        let f = l.as_ref()?;
        (f.message == message && f.line == line).then_some(f.span)
    })
}

/// Where the error `message`, said of `line` of the file `text`, points: its
/// line and its columns, from 1. None when the reader made no such error, or
/// when the file does not hold that row as it was read (a text imported with
/// inputs is read as the `fn` it stands for).
pub(crate) fn place(text: &str, line: usize, message: &str) -> Option<(usize, usize, usize)> {
    let at = |f: &Fault| {
        let same = f.message == message
            && f.line == line
            && text.lines().nth(f.seen.line - 1) == Some(f.seen.row.as_str());
        same.then_some((f.seen.line, f.seen.column, f.seen.end_column))
    };
    LAST.with(|l| l.borrow().as_ref().and_then(at))
        .or_else(|| KEPT.with(|k| k.borrow().iter().rev().find_map(at)))
}

/// The columns of the error `message` in `part`, a stretch of the row it is
/// about: what a person typed, read inside a line written around it.
pub(crate) fn within(part: &str, message: &str) -> Option<(usize, usize)> {
    LAST.with(|l| {
        let l = l.borrow();
        let f = l.as_ref().filter(|f| f.message == message)?;
        let before = f.seen.row[..f.seen.row.find(part)?].chars().count();
        let from = f.seen.column.checked_sub(before).filter(|c| *c > 0)?;
        // Just past the end of what was typed: something is missing there.
        let end = part.chars().count() + 1;
        (from <= end).then_some((from, (f.seen.end_column - before).min(end).max(from + 1)))
    })
}

fn see(src: &str, (start, end): (usize, usize)) -> Seen {
    // The end of the text is said just after its last word, not on the
    // empty line below it.
    let start = if start >= src.len() {
        src.trim_end().len()
    } else {
        start
    };
    let row_start = src[..start].rfind('\n').map_or(0, |i| i + 1);
    let row_end = src[start..].find('\n').map_or(src.len(), |i| start + i);
    let row = src[row_start..row_end].trim_end_matches('\r');
    let column = src[row_start..start].chars().count() + 1;
    // What runs over several lines is marked to the end of its first.
    let end = end.clamp(start, (row_start + row.len()).max(start));
    Seen {
        line: src[..start].matches('\n').count() + 1,
        column,
        end_column: column + src[start..end].chars().count().max(1),
        row: row.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_known_again_by_its_words_and_its_line() {
        let src = "main {\n  let é = 1;\n}\n";
        let at_semi = src.find(';').unwrap();
        let said = at(src, (at_semi, at_semi + 1), 2_000_002, "odd");
        assert_eq!(said, "line 2000002: odd");
        // Columns are counted in characters, not in bytes.
        assert_eq!(place(src, 2, "odd"), Some((2, 12, 13)));
        assert_eq!(place(src, 3, "odd"), None);
        assert_eq!(place(src, 2, "other"), None);
        assert_eq!(place("main {\n  another()\n}\n", 2, "odd"), None);
    }

    #[test]
    fn the_end_of_a_text_is_after_its_last_word() {
        let src = "main {\n  say \"x\"\n\n\n";
        at(src, (src.len(), src.len()), 5, "end");
        assert_eq!(place(src, 5, "end"), Some((2, 10, 11)));
        at("", (0, 0), 1, "end");
        assert_eq!(place("\n", 1, "end"), Some((1, 1, 2)));
    }

    #[test]
    fn what_a_person_typed_is_found_in_the_line_written_around_it() {
        let src = "  let it = 1 + ;\n";
        let semi = src.find(';').unwrap();
        at(src, (semi, semi + 1), 1, "odd");
        assert_eq!(within("1 + ;", "odd"), Some((5, 6)));
        assert_eq!(within("2 + ;", "odd"), None);
    }

    #[test]
    fn a_row_that_ends_as_windows_ends_it_is_the_same_row() {
        let src = "main {\r\n  let x = ;\r\n}\r\n";
        let semi = src.find(';').unwrap();
        at(src, (semi, semi + 1), 2, "odd");
        assert_eq!(place(src, 2, "odd"), Some((2, 11, 12)));
    }
}
