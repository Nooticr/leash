//! `leash fmt`: one layout for every program, so people read each other's
//! files without effort. It only moves the start of lines and removes spare
//! blank ones; it never touches what a line says, and it refuses to write
//! anything that would change the program.

use crate::lexer::{block_close, lex, text_close, BLOCK};

/// Where a line ends: in code, inside a string, or inside a text opened
/// with three quotes.
#[derive(Clone, Copy, PartialEq)]
enum In {
    Code,
    Text,
    Block,
}

/// Words that continue the step above them, in a test's script.
const CONTINUES: [&str; 4] = ["calls", "returns", "fails", "then"];

/// Words that go on with the line above them where its writer set them deeper
/// than it: a tool's `require`, an `ensure`'s `else`. At its own depth, such a
/// word is a line like another.
const GOES_ON: [&str; 9] = [
    "else", "require", "once", "by", "when", "where", "timeout", "within", "or",
];

/// Under a `tool` that says what it takes on a line of its own: how it is done.
const DONE_BY: [&str; 16] = [
    "sql",
    "get",
    "post",
    "put",
    "patch",
    "delete",
    "request",
    "rpc",
    "operation",
    "reads",
    "acts",
    "untrusted",
    "method",
    "body",
    "headers",
    "as",
];

/// Whether a line begins as no step and no setting does.
fn goes_on(line: &str, first: &str, under: &str) -> bool {
    GOES_ON.contains(&first)
        // A webhook's `on "issues" e: IssueEvent`, and what it emits.
        || (under, first) == ("on", "emit")
        || under == "tool" && DONE_BY.contains(&first)
        || line.starts_with(['"', '.', '+', '|', '&', '?', '='])
        || line.starts_with("->")
}

/// How much deeper the next line stands, because this one is not ended: it
/// stops on what asks for more.
fn unended(line: &str) -> usize {
    let asks = |w: &&str| line.ends_with(*w);
    if ["returns", "fails"].iter().any(&asks) {
        2
    } else if ["=", "&&", "||", "??", " +", "->", "=>"].iter().any(&asks) {
        1
    } else {
        0
    }
}

/// How far in a line was written.
fn width(raw: &str) -> usize {
    raw.len() - raw.trim_start().len()
}

pub fn format(src: &str) -> Result<String, String> {
    // A file whose lines end as Windows ends them keeps them so.
    if src.contains("\r\n") {
        let out = laid_out(&crate::endings::plain(src.to_string()))?;
        return Ok(crate::endings::like(src, out));
    }
    laid_out(src)
}

fn laid_out(src: &str) -> Result<String, String> {
    let mut out = String::new();
    // One for each bracket open: how much deeper than the brackets say the
    // line that opened it stands. What it holds stands as much deeper.
    let mut open: Vec<usize> = vec![];
    let mut inside = In::Code;
    let mut blank = true; // swallows blank lines at the top
    let mut hanging = 0; // the line above is not ended: `returns`, `=`, `&&`
                         // The lines that began something, the last of each depth: its depth, how
                         // far in it was written, its first word.
    let mut heads: Vec<(usize, usize, &str)> = vec![];
    let mut last = (0, 0); // the line above: its depth, and how much deeper it stands
    let mut more = 0; // how much deeper the line a text was opened on stands
    let mut lines: Vec<&str> = src.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    for raw in lines {
        if inside != In::Code {
            // Inside a string that spans lines: every character is content,
            // the spaces at the end included.
            out.push_str(raw);
            out.push('\n');
            inside = scan(raw, &mut open, more, inside);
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
        let line = if scan(from_start, &mut vec![], 0, In::Code) != In::Code {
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
        let depth = open.len().saturating_sub(closers);
        // A line that closes a bracket stands as the line that opened it.
        more = open
            .get(if closers > 0 {
                depth
            } else {
                depth.wrapping_sub(1)
            })
            .copied()
            .unwrap_or(0);
        if CONTINUES.contains(&first) {
            more += 1;
        } else if closers > 0 || line.starts_with("//") {
        } else if hanging > 0 {
            more += hanging;
        } else if first == "else" && last.0 == depth && last.1 > more {
            // Under an `if` that itself goes on: `fn f(n: Int) -> Text =`,
            // the `if` on the next line, and each `else` below it.
            more = last.1;
        } else if (heads.iter().rev().find(|h| h.0 == depth))
            .is_some_and(|h| width(raw) > h.1 && goes_on(line, first, h.2))
        {
            more += 1;
        } else {
            heads.retain(|h| h.0 < depth);
            heads.push((depth, width(raw), first));
        }
        last = (depth, more);
        out.push_str(&"  ".repeat(depth + more));
        out.push_str(line);
        out.push('\n');
        inside = scan(line, &mut open, more, In::Code);
        if inside != In::Code {
            hanging = 0;
        } else if !line.starts_with("//") {
            // What a bracket left open holds stands deeper already.
            hanging = match unended(code_part(line).trim_end()) {
                1 if open.len() > depth => 0,
                n => n,
            };
        }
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
            b'"' => match close(b, i) {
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

/// Where the text opened by the quote at `i` is closed, on this line.
fn close(b: &[u8], i: usize) -> Option<usize> {
    if b[i..].starts_with(BLOCK) {
        block_close(b, i + 3)
    } else {
        text_close(b, i + 1)
    }
}

/// Follows brackets and strings along a line that stands `more` deeper than
/// its brackets say. Returns where the line ends:
/// in code, or inside a text.
fn scan(line: &str, open: &mut Vec<usize>, more: usize, from: In) -> In {
    let b = line.as_bytes();
    let mut i = 0;
    match from {
        In::Code => {}
        In::Text => match text_close(b, 0) {
            Some(end) => i = end,
            None => return In::Text,
        },
        In::Block => match block_close(b, 0) {
            Some(end) => i = end,
            None => return In::Block,
        },
    }
    while i < b.len() {
        match b[i] {
            b'"' => match close(b, i) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None if b[i..].starts_with(BLOCK) => return In::Block,
                None => return In::Text,
            },
            b'/' if b.get(i + 1) == Some(&b'/') => break,
            b'{' | b'[' | b'(' => open.push(more),
            b'}' | b']' | b')' => {
                open.pop();
            }
            _ => {}
        }
        i += 1;
    }
    In::Code
}
