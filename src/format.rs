//! `spina fmt`: one layout for every program, so people read each other's
//! files without effort. It only moves the start of lines and removes spare
//! blank ones; it never touches what a line says, and it refuses to write
//! anything that would change the program.

use crate::lexer::{lex, text_close};

/// Words that continue the step above them, in a test's script.
const CONTINUES: [&str; 3] = ["calls", "returns", "then"];

pub fn format(src: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut blank = true; // swallows blank lines at the top
    let mut hanging = false; // the line above ended on `returns`
    let mut lines: Vec<&str> = src.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    for raw in lines {
        if in_string {
            // Inside a string that spans lines: every character is content,
            // the spaces at the end and a carriage return included.
            out.push_str(raw);
            out.push('\n');
            in_string = scan(raw, &mut depth, true);
            continue;
        }
        if raw.trim().is_empty() {
            if !blank {
                out.push('\n');
            }
            blank = true;
            continue;
        }
        blank = false;
        // Only the start of the line is ours to move. Its end is too, unless
        // a string is still open there: then the end belongs to the string.
        let from_start = raw.trim_start();
        let mut probe = depth;
        let line = if scan(from_start, &mut probe, false) {
            from_start
        } else {
            from_start.trim_end()
        };
        let closers = line
            .chars()
            .take_while(|c| matches!(c, '}' | ']' | ')'))
            .count();
        let first = line
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or("");
        let mut indent = depth.saturating_sub(closers);
        if CONTINUES.contains(&first) {
            indent += 1;
        } else if hanging {
            indent += 2;
        }
        out.push_str(&"  ".repeat(indent));
        out.push_str(line);
        out.push('\n');
        in_string = scan(line, &mut depth, false);
        hanging = !in_string && code_part(line).trim_end().ends_with("returns");
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    // The proof it is only layout: the same words, in the same order.
    let words = |s: &str| lex(s).map(|t| t.into_iter().map(|t| t.tok).collect::<Vec<_>>());
    match (words(src), words(&out)) {
        (Ok(a), Ok(b)) if a == b => Ok(out),
        (Err(e), _) => Err(e),
        _ => Err("formatting would change the program: nothing was written".into()),
    }
}

/// The line without its trailing comment.
fn code_part(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => match text_close(b, i + 1) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None => return line,
            },
            b'/' if b.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// Follows braces and strings along a line. Returns whether the line ends
/// inside a string.
fn scan(line: &str, depth: &mut usize, in_str: bool) -> bool {
    let b = line.as_bytes();
    let mut i = 0;
    if in_str {
        match text_close(b, 0) {
            Some(end) => i = end,
            None => return true,
        }
    }
    while i < b.len() {
        match b[i] {
            b'"' => match text_close(b, i + 1) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None => return true,
            },
            b'/' if b.get(i + 1) == Some(&b'/') => break,
            b'{' | b'[' | b'(' => *depth += 1,
            b'}' | b']' | b')' => *depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    false
}
