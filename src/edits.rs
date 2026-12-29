//! The tools an agent works on a project's files with, beside those of
//! `files.rs`: `read_lines`, `edit_file`, `append_file`, `make_dir`,
//! `move_file`, `delete_file`, `diff_files`, `diff_text` and `file_info`.
//!
//! The same rules hold as for the others: a path is given from the
//! program's directory and stays inside it, no link is followed, the files
//! an agent never writes (`kept`) are not changed, moved or deleted, and
//! what is read is of a size a file tool reads. In a test, those that change
//! a file change nothing (`files::call` refuses before they are reached).

use crate::changing;
use crate::files::{
    changed, inside, kept, lines_of, number, put, read_text, relative, MOST_BYTES, MOST_TEXT,
};
use crate::real::Real as _;
use serde_json::{json, Value};
use std::path::Path;

/// The lines `read_lines` gives at most in one read.
const MOST_READ: usize = 2_000;
/// A line `read_lines` shows is cut past this many characters.
const LONGEST_LINE: usize = 2_000;
/// The entries a folder may hold to be moved: each is checked first.
const MOST_MOVED: usize = 20_000;

/// The answer of one of these tools. The caller has found the program's
/// directory, and refused a tool that writes in a test.
pub fn call(name: &str, args: &Value, root: &Path) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    match name {
        "read_lines" => {
            let given = text("path");
            let t = read_text(root, &given)?;
            let (from, count) = (number(args, "from_line"), number(args, "lines"));
            let shown = lines_of(&given, &t, from, count, MOST_READ, true, |n, line| {
                let line = if line.chars().count() > LONGEST_LINE {
                    let cut: String = line.chars().take(LONGEST_LINE).collect();
                    format!("{cut} … (line cut)")
                } else {
                    line.to_string()
                };
                format!("{n:>6}\t{line}")
            })?;
            Ok(json!(shown))
        }
        "edit_file" => edit(root, args),
        "append_file" => {
            let given = text("path");
            let p = changed(root, &given)?;
            if p.is_dir() || p == root.real().unwrap_or_default() {
                return Err(format!("`{given}` is a folder: give a file's path"));
            }
            let body = text("text");
            let added = |was: &Value| changing::added(&p, was, &body);
            let added = |was: &Value| added(was).map_err(|e| format!("`{given}`: {e}"));
            if let Some(answer) = changing::made(added) {
                return answer;
            }
            let had = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if had + body.len() as u64 > MOST_BYTES {
                return Err(format!(
                    "`{given}` would be more than {MOST_BYTES} bytes, more than a file tool reads: start another file"
                ));
            }
            if let Some(dir) = p.parent() {
                crate::durable::create_dir_all(dir).map_err(|e| format!("`{given}`: {e}"))?;
            }
            let many = body.chars().count();
            let answer = json!(format!("appended {many} characters to {given}"));
            changing::begins(name, &given, json!(had), &answer);
            use std::io::Write;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
                .and_then(|mut f| {
                    f.write_all(body.as_bytes())?;
                    crate::durable::appended(&f, &p)
                })
                .map_err(|e| format!("`{given}`: {e}"))?;
            Ok(answer)
        }
        "make_dir" => {
            let given = text("path");
            let p = changed(root, &given)?;
            if p.is_dir() {
                return Ok(json!(format!("{given} is already a folder")));
            }
            if p.exists() {
                return Err(format!(
                    "`{given}` is a file: a folder cannot take its place"
                ));
            }
            crate::durable::create_dir_all(&p).map_err(|e| format!("`{given}`: {e}"))?;
            Ok(json!(format!("made the folder {given}")))
        }
        "move_file" => move_file(root, &text("from"), &text("to")),
        "delete_file" => {
            let given = text("path");
            let p = changed(root, &given)?;
            if p == root.real().unwrap_or_default() {
                return Err("the program's directory itself is not deleted".into());
            }
            if let Some(answer) = changing::made(|was| Ok(changing::stamp(&p) != *was)) {
                return answer;
            }
            let meta = std::fs::symlink_metadata(&p).map_err(|e| format!("`{given}`: {e}"))?;
            if meta.is_dir() {
                let held = std::fs::read_dir(&p)
                    .map_err(|e| format!("`{given}`: {e}"))?
                    .count();
                if held > 0 {
                    return Err(format!(
                        "`{given}` is a folder that holds {held} entries: a folder is deleted only when empty; delete what it holds first, one file at a time"
                    ));
                }
                let answer = json!(format!("deleted the empty folder {given}"));
                changing::begins(name, &given, changing::stamp(&p), &answer);
                crate::durable::remove(&p).map_err(|e| format!("`{given}`: {e}"))?;
                return Ok(answer);
            }
            let answer = json!(format!("deleted {given}"));
            changing::begins(name, &given, changing::stamp(&p), &answer);
            crate::durable::remove(&p).map_err(|e| format!("`{given}`: {e}"))?;
            Ok(answer)
        }
        "diff_files" => {
            let (a, b) = (text("a"), text("b"));
            let old = read_text(root, &a)?;
            let new = read_text(root, &b)?;
            Ok(json!(unified(&old, &new, &a, &b)))
        }
        "file_info" => {
            let given = text("path");
            let p = inside(root, &given)?;
            let meta = std::fs::metadata(&p).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => format!("`{given}` does not exist"),
                _ => format!("`{given}`: {e}"),
            })?;
            let when = meta
                .modified()
                .ok()
                .map(|t| {
                    chrono::DateTime::<chrono::Utc>::from(t)
                        .format("%Y-%m-%d %H:%M:%S UTC")
                        .to_string()
                })
                .unwrap_or_else(|| "at a time this machine does not say".into());
            if meta.is_dir() {
                let held = std::fs::read_dir(&p).map(|r| r.count()).unwrap_or(0);
                return Ok(json!(format!(
                    "{given}: a folder, {held} entries, modified {when}"
                )));
            }
            let lines = if meta.len() <= MOST_BYTES {
                match std::fs::read(&p).map(String::from_utf8) {
                    Ok(Ok(t)) => format!("{} lines", t.lines().count()),
                    _ => "not text".to_string(),
                }
            } else {
                "too large to count its lines".to_string()
            };
            Ok(json!(format!(
                "{given}: a file, {} bytes, {lines}, modified {when}",
                meta.len()
            )))
        }
        _ => Err(format!("no file tool `{name}`")),
    }
}

/// `diff_text`: what changes from one text to another, as a unified diff.
/// It reads no file, and so needs no program's directory.
pub fn diff_text(args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let (old, new) = (text("old"), text("new"));
    for (k, t) in [("old", &old), ("new", &new)] {
        if t.len() as u64 > MOST_BYTES {
            return Err(format!(
                "`{k}` is more than {MOST_BYTES} bytes: more than a diff is made of"
            ));
        }
    }
    Ok(json!(unified(&old, &new, "old", "new")))
}

/// The unified diff of two texts, three lines of context, or "" when they
/// are the same. A diff that takes too long is made rougher, never longer.
pub(crate) fn unified(old: &str, new: &str, a: &str, b: &str) -> String {
    if old == new {
        return String::new();
    }
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_secs(2))
        .diff_lines(old, new);
    let out = diff
        .unified_diff()
        .context_radius(3)
        .header(a, b)
        .to_string();
    if out.chars().count() > MOST_TEXT {
        let kept: String = out.chars().take(MOST_TEXT).collect();
        format!("{kept}\n… (cut: more than {MOST_TEXT} characters)")
    } else {
        out
    }
}

/// The finds of an `old_text` counted at most: past it, an edit only needs
/// to know there are many.
const MOST_PLACES: usize = 10_000;

/// Where a text is found in another, overlapping finds counted: "aa" is
/// twice in "aaa", and an edit of it would not know which one is meant.
fn places(body: &str, part: &str) -> Vec<usize> {
    let mut at = vec![];
    let mut from = 0;
    while let Some(i) = body[from..].find(part) {
        if at.len() >= MOST_PLACES {
            break;
        }
        at.push(from + i);
        // On to the next character, not past the find.
        from += i + body[from + i..].chars().next().map_or(1, char::len_utf8);
        if from > body.len() {
            break;
        }
    }
    at
}

/// `edit_file`: a text that is in the file once put in place of another.
fn edit(root: &Path, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let given = text("path");
    let p = changed(root, &given)?;
    if let Some(answer) = changing::made(|was| Ok(changing::stamp(&p) != *was)) {
        return answer;
    }
    let (mut old, mut new) = (text("old_text"), text("new_text"));
    let all = args["all"].as_bool().unwrap_or(false);
    if old.is_empty() {
        return Err(
            "give `old_text`, the text to replace as the file holds it; to write a new file use write_file".into(),
        );
    }
    if old == new {
        return Err("`old_text` and `new_text` are the same: nothing would change".into());
    }
    let meta = std::fs::metadata(&p).map_err(|e| format!("`{given}`: {e}"))?;
    if !meta.is_file() {
        return Err(format!("`{given}` is not a file"));
    }
    if meta.len() > MOST_BYTES {
        return Err(format!(
            "`{given}` is {} bytes: more than a file tool reads ({MOST_BYTES})",
            meta.len()
        ));
    }
    let body = String::from_utf8(std::fs::read(&p).map_err(|e| format!("`{given}`: {e}"))?)
        .map_err(|_| format!("`{given}` is not a text file: only a text file is edited"))?;
    let mut at = places(&body, &old);
    // A file whose lines end in `\r\n` (written on Windows) holds a text of
    // several lines as it is written there.
    if at.is_empty() && body.contains("\r\n") && old.contains('\n') && !old.contains("\r\n") {
        let crlf = |t: &str| t.replace('\n', "\r\n");
        let (o, n) = (crlf(&old), crlf(&new));
        at = places(&body, &o);
        if !at.is_empty() {
            (old, new) = (o, n);
        }
    }
    let line_of = |i: usize| body[..i].matches('\n').count() + 1;
    let changed = match at.len() {
        0 => {
            return Err(format!(
                "`old_text` is not in `{given}`: give it exactly as the file holds it, spaces and line breaks included (read_lines shows the file; leave out the line numbers)"
            ))
        }
        1 => body.replacen(&old, &new, 1),
        n if !all => {
            let n = if n >= MOST_PLACES {
                format!("{MOST_PLACES} times or more")
            } else {
                format!("{n} times")
            };
            let lines: Vec<String> = at.iter().take(10).map(|&i| line_of(i).to_string()).collect();
            return Err(format!(
                "`old_text` is in `{given}` {n} (at lines {}): give more of the text around the one to change, so that it is there once, or say `all: true` to replace every one",
                lines.join(", ")
            ));
        }
        _ => body.replace(&old, &new),
    };
    if changed.len() as u64 > MOST_BYTES {
        return Err(format!(
            "`{given}` would be more than {MOST_BYTES} bytes: more than a file tool reads"
        ));
    }
    let count = if all { body.matches(&old).count() } else { 1 };
    let answer = json!(if count == 1 {
        format!("edited {given}: 1 replacement, at line {}", line_of(at[0]))
    } else {
        format!("edited {given}: {count} replacements")
    });
    changing::begins("edit_file", &given, changing::stamp(&p), &answer);
    put(&p, &given, &changed)?;
    Ok(answer)
}

/// `move_file`: a file, or a folder with nothing kept in it, to a place
/// where nothing is.
fn move_file(root: &Path, from: &str, to: &str) -> Result<Value, String> {
    let a = changed(root, from)?;
    let b = changed(root, to)?;
    let top = root.real().unwrap_or_default();
    if a == top || b == top {
        return Err("the program's directory itself is not moved, nor replaced".into());
    }
    if let Some(answer) = changing::made(|_| Ok(changing::gone(&a, &b))) {
        return answer;
    }
    let meta = std::fs::symlink_metadata(&a).map_err(|e| format!("`{from}`: {e}"))?;
    // The same file under another case of its name, on a system that does
    // not tell them apart, is a rename; any other is refused.
    let same = b.real().is_ok_and(|c| c == a) && from != to;
    if std::fs::symlink_metadata(&b).is_ok() && !same {
        return Err(format!(
            "`{to}` already exists: a move replaces nothing; delete it first, or choose another name"
        ));
    }
    if meta.is_dir() {
        if b.starts_with(&a) {
            return Err(format!("`{from}` cannot be moved into itself"));
        }
        // What is kept stays where it is: a folder that holds any of it
        // (a `.git`, a program, a journal) is not moved.
        let mut seen = 0;
        if let Some(k) = kept_inside(root, &a, &mut seen)? {
            return Err(format!(
                "`{from}` holds `{k}`, which an agent never moves: move the other files one by one"
            ));
        }
    }
    if let Some(dir) = b.parent() {
        crate::durable::create_dir_all(dir).map_err(|e| format!("`{to}`: {e}"))?;
    }
    let answer = json!(format!("moved {from} to {to}"));
    changing::begins("move_file", from, changing::stamp(&a), &answer);
    crate::durable::carry(&a, &b).map_err(|e| format!("`{from}` to `{to}`: {e}"))?;
    Ok(answer)
}

/// The first kept entry under a folder, every entry looked at (`.git`
/// included, links not followed).
fn kept_inside(root: &Path, dir: &Path, seen: &mut usize) -> Result<Option<String>, String> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("`{}`: {e}", relative(root, dir)))?;
    for e in read.flatten() {
        *seen += 1;
        if *seen > MOST_MOVED {
            return Err(format!(
                "`{}` holds more than {MOST_MOVED} entries: too many to move at once",
                relative(root, dir)
            ));
        }
        let p = e.path();
        let rel = relative(root, &p);
        if kept(Path::new(&rel)) {
            return Ok(Some(rel));
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if let Some(k) = kept_inside(root, &p, seen)? {
                return Ok(Some(k));
            }
        }
    }
    Ok(None)
}
