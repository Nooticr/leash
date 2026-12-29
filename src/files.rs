//! The machine's files, as the engine's own tools: `use tools { read_file,
//! write_file, list_files, find_files, grep, file_exists }`, and the tools
//! that edit them, in `edits.rs`.
//!
//! Written here, in the engine, rather than handed to the programs of the
//! machine: they answer the same on every machine, need nothing installed,
//! and keep to the program's directory. A path is given from there; one that
//! is absolute, that climbs out with `..`, or that a link carries outside is
//! refused before anything is read or written.

use crate::changing;
use crate::real::Real as _;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

/// The engine's tools that touch the machine's files.
pub const NAMES: &[&str] = &[
    "read_file",
    "write_file",
    "list_files",
    "find_files",
    "grep",
    "file_exists",
    "read_lines",
    "edit_file",
    "append_file",
    "make_dir",
    "move_file",
    "delete_file",
    "diff_files",
    "file_info",
];

/// What a program reads files with and no agent is given (`sheet(path, name)`).
const PROGRAMS: &[&str] = &["read", "read_as", "sheet", "sheets"];

/// Those of them that change the machine's files: `acts` to the policy and
/// to the taint pass, and in a test they write nothing the test did not say.
pub const WRITERS: &[&str] = &[
    "write_file",
    "edit_file",
    "append_file",
    "make_dir",
    "move_file",
    "delete_file",
];

/// Whether a program asked for a tool that writes the machine's files.
pub fn writes_any(names: &[String]) -> bool {
    names.iter().any(|n| WRITERS.contains(&n.as_str()))
}

/// Files an agent does not write: the program itself, its lock, its keys,
/// its journals, and git's own folder (whose hooks and settings run commands).
pub(crate) fn kept(rel: &Path) -> bool {
    // Compared as a case-insensitive system that drops trailing dots and
    // spaces (macOS, Windows) would see them: `.Git`, `MAIN.LEASH.`.
    // On Windows `.env::$DATA` is `.env` too.
    let plain = |s: &str| {
        let s = s.split(':').next().filter(|_| cfg!(windows)).unwrap_or(s);
        s.trim_end_matches(['.', ' ']).to_lowercase()
    };
    let name = plain(rel.file_name().and_then(|n| n.to_str()).unwrap_or(""));
    let name = name.as_str();
    rel.components()
        .any(|c| matches!(c, Component::Normal(n) if plain(&n.to_string_lossy()) == ".git"))
        || matches!(name, "tools.lock" | ".env")
        || name.ends_with(".leash")
        || name.ends_with(".jsonl")
        || name.ends_with(".playing")
        || name.contains(".leash-part")
}

/// What a file may weigh to be read whole.
pub(crate) const MOST_BYTES: u64 = 10_000_000;

/// What is read or listed at most: an agent reads it all.
pub(crate) const MOST_TEXT: usize = 200_000;
pub(crate) const MOST_ITEMS: usize = 2_000;
const MOST_LINES: usize = 500;
/// The lines of context `grep` shows at most around a line it found.
const MOST_CONTEXT: i64 = 20;

/// The place a path names, inside `root`, or why it is refused.
pub(crate) fn inside(root: &Path, given: &str) -> Result<PathBuf, String> {
    // What the engine kept for the program (a picture that was drawn, a file
    // a run was sent) is known by its whole path: the same as the path from
    // the directory it is in.
    let whole = crate::real::path(root).unwrap_or_else(|_| root.to_path_buf());
    let path = Path::new(given);
    let rel = path
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(&whole));
    let rel = rel
        .ok()
        .filter(|p| path.is_absolute() && !p.as_os_str().is_empty());
    let rel = rel.unwrap_or(path);
    if given.is_empty() {
        return Err("give a path from the program's directory, like \"notes/today.md\"".into());
    }
    // `main.leash::$DATA` is `main.leash` by another name, on Windows.
    if cfg!(windows)
        && rel
            .components()
            .any(|c| c.as_os_str().to_string_lossy().contains(':'))
    {
        return Err(format!(
            "`{given}` holds a `:`, which no name of a file does on Windows"
        ));
    }
    if rel.is_absolute()
        || given.starts_with('~')
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::Prefix(_) | Component::RootDir
            )
        })
    {
        return Err(format!(
            "`{given}` is outside the program's directory: give a path from there, without `..`"
        ));
    }
    let root = root
        .real()
        .map_err(|e| format!("the program's directory: {e}"))?;
    // No link on the way, whether it leads out or not: a path is read the
    // way it is written, so what is checked is what is used.
    let mut at = root.clone();
    for part in rel.components() {
        if let Component::Normal(name) = part {
            at.push(name);
            if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!(
                    "`{given}` goes through a link: the file tools follow none"
                ));
            }
        }
    }
    let full = root.join(rel);
    // Through links: what exists must really be inside; what does not yet
    // exist is judged by the folder it would be in.
    let real = match full.real() {
        Ok(p) => p,
        Err(_) => match full.parent().map(Path::real) {
            Some(Ok(parent)) => parent.join(full.file_name().unwrap_or_default()),
            _ => full.clone(),
        },
    };
    if !real.starts_with(&root) {
        return Err(format!("`{given}` leads outside the program's directory"));
    }
    Ok(real)
}

/// The folder the program keeps a tool to (`folder: "work/{id}"`), made if it
/// is not there: inside the program's directory and not the directory itself,
/// reached through no link, and none that holds what an agent never writes.
pub(crate) fn folder(root: Option<&Path>, given: &str, makes: bool) -> Result<PathBuf, String> {
    let root = root.ok_or("a `folder` is one of a program's directory, and there is none here")?;
    let said = |why: &str| format!("`folder: \"{given}\"` {why}");
    let parts = Path::new(given).components();
    if !parts.clone().any(|c| matches!(c, Component::Normal(_))) {
        return Err(said(
            "is not a folder inside the program's directory: `\"work/{id}\"`",
        ));
    }
    if parts.clone().any(|c| kept(Path::new(c.as_os_str()))) {
        return Err(said("is not one an agent works in"));
    }
    let dir = inside(root, given).map_err(|why| said(&format!("is refused: {why}")))?;
    if dir.is_file() {
        return Err(said("is a file"));
    }
    if !dir.exists() && !makes {
        return Err(said("is not there, and a test makes none"));
    }
    crate::durable::create_dir_all(&dir).map_err(|e| said(&format!("cannot be made: {e}")))?;
    // Made or not, what it is now is what was asked for.
    let dir = inside(root, given).map_err(|why| said(&format!("is refused: {why}")))?;
    if !dir.is_dir() {
        return Err(said("is a file"));
    }
    Ok(dir)
}

/// A file read as text: a text file as it is, a PDF by the text it shows,
/// an office file by its paragraphs, its slides or its sheets.
pub fn text_of(path: &str, bytes: Vec<u8>) -> Result<String, String> {
    if bytes.starts_with(b"%PDF") {
        return pdf_text(path, &bytes);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::seen::office_text(path, &bytes);
    }
    // The mark of UTF-16 says how the rest is written.
    if let Some((letters, _)) = encoding_rs::Encoding::for_bom(&bytes) {
        return Ok(letters.decode(&bytes).0.into_owned());
    }
    String::from_utf8(bytes).map_err(|e| {
        // A picture, a program: letters of no kind.
        if e.as_bytes().iter().any(|b| *b < 9) {
            return format!("`{path}` is not a text file (text, PDF and office files are read)");
        }
        format!(
            "`{path}` is a text that is not written in UTF-8: `read_as(\"{path}\", \"windows-1252\")` reads one that a program for Western Europe saved (Excel, on Windows)"
        )
    })
}

/// A text file in the letters it is said to be in, by the names browsers know
/// them (`windows-1252`, `shift_jis`). One that is good UTF-8, or that begins
/// with the mark of UTF-16, is read as that: a text in other letters is
/// hardly ever either.
fn text_as(path: &str, bytes: Vec<u8>, letters: &str) -> Result<String, String> {
    let Some(known) = encoding_rs::Encoding::for_label(letters.trim().as_bytes()) else {
        return Err(format!(
            "`{letters}` names no letters a text is written in: \"windows-1252\", \"iso-8859-2\", \"windows-1251\", \"shift_jis\", \"gbk\" are some"
        ));
    };
    if let Ok(text) = text_of(path, bytes.clone()) {
        return Ok(text);
    }
    let (text, wrong) = known.decode_without_bom_handling(&bytes);
    if wrong || text.contains('\0') {
        return Err(format!("`{path}` is not a text in {}", known.name()));
    }
    Ok(text.into_owned())
}

/// The text a PDF shows, page after page. One that holds only pictures of
/// pages (a scan) shows none: that is said, rather than an empty text.
pub(crate) fn pdf_text(path: &str, bytes: &[u8]) -> Result<String, String> {
    // A PDF the reader cannot follow ends in an error, not in a stopped run.
    let read = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    let t = match read {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => return Err(format!("`{path}`: the PDF could not be read: {e}")),
        Err(_) => return Err(format!("`{path}`: the PDF could not be read")),
    };
    // Lines as the pages set them, without the blank runs between.
    let mut out = String::new();
    let mut blank = 0;
    for line in t.lines().map(str::trim_end) {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    if out.trim().is_empty() {
        return Err(format!(
            "`{path}` is a PDF with no text in it (pictures of pages, perhaps a scan): give it to an agent that reads images"
        ));
    }
    Ok(out)
}

/// The paragraphs of a Word file, one a line; None when it is another zip.
pub(crate) fn docx_text(bytes: &[u8]) -> Option<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .ok()?
        .read_to_string(&mut xml)
        .ok()?;
    let mut out = String::new();
    let mut rest = xml.as_str();
    while let Some(i) = rest.find('<') {
        let Some(j) = rest[i..].find('>') else { break };
        let tag = &rest[i + 1..i + j];
        let after = &rest[i + j + 1..];
        let name = tag.split([' ', '/']).next().unwrap_or("");
        match name {
            "w:t" if !tag.ends_with('/') => {
                let end = after.find("</w:t>").unwrap_or(after.len());
                out.push_str(&crate::seen::unescape(&after[..end]));
                rest = &after[end..];
                continue;
            }
            "w:tab" => out.push('\t'),
            "w:br" | "w:cr" => out.push('\n'),
            "" if tag == "/w:p" => out.push('\n'),
            _ => {}
        }
        rest = after;
    }
    Some(out.trim_end().to_string())
}

pub(crate) fn relative(root: &Path, p: &Path) -> String {
    let root = root.real().unwrap_or_else(|_| root.to_path_buf());
    p.strip_prefix(&root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every file under a folder, in order, without the folders tools keep for
/// themselves: git's, a build's, and the engine's own (`.leash`, where runs
/// and evals are kept, and `.versions`, the copies of the program each
/// version of it was, beside the journals).
pub(crate) fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= MOST_ITEMS * 10 {
            return;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(
            name,
            ".git" | "target" | "node_modules" | ".leash" | ".versions"
        ) {
            continue;
        }
        // A link is not followed: it could lead anywhere.
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            walk(&p, out);
        } else if meta.is_file() {
            out.push(p);
        }
    }
}

/// A file written whole or not at all: beside it, under a name of its own,
/// then put in its place. A file that was there keeps what it may do (an
/// executable script stays one).
pub fn put(p: &Path, given: &str, body: impl AsRef<[u8]>) -> Result<(), String> {
    if let Some(dir) = p.parent() {
        crate::durable::create_dir_all(dir).map_err(|e| format!("`{given}`: {e}"))?;
    }
    let mut part = p.to_path_buf().into_os_string();
    part.push(format!(
        ".leash-part-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let part = PathBuf::from(part);
    std::fs::write(&part, body.as_ref()).map_err(|e| format!("`{given}`: {e}"))?;
    if let Ok(was) = std::fs::metadata(p) {
        let _ = std::fs::set_permissions(&part, was.permissions());
    }
    crate::durable::place(&part, p).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("`{given}`: {e}")
    })
}

/// Which of what is kept it is, and why no tool that writes files writes it.
fn kept_said(given: &str) -> String {
    let name = given.trim_end_matches(['.', ' ']).to_lowercase();
    let what = if name.ends_with(".jsonl") {
        "a file whose name ends in `.jsonl` may be the journal of a run: name it otherwise (`.json`, `.txt`)"
    } else if name.ends_with(".leash") {
        "it is a program"
    } else {
        "the program, its lock, its keys, its journals and `.git` are kept"
    };
    format!("`{given}` is written by no tool, for an agent or for a step: {what}")
}

/// The place of what an agent writes, moves or deletes, inside `root`, or why
/// it may not: judged by the path it gives, and by the one that is really
/// meant (`MAIN~1.LEA` is `main.leash`, on Windows).
pub(crate) fn changed(root: &Path, given: &str) -> Result<PathBuf, String> {
    let real = match kept(Path::new(given)) {
        true => return Err(kept_said(given)),
        false => inside(root, given)?,
    };
    let top = root.real().unwrap_or_default();
    match real.strip_prefix(&top).is_ok_and(kept) {
        true => Err(kept_said(given)),
        false => Ok(real),
    }
}

/// What a test says when a tool that writes was not scripted.
pub(crate) fn in_a_test(tool: &str) -> String {
    format!("a test writes no file: say what `{tool}` answers (`tool {tool} returns \"...\"`)")
}

/// A whole number a call may give, or None when it was left out.
pub(crate) fn number(args: &Value, k: &str) -> Option<i64> {
    args.get(k).and_then(Value::as_i64)
}

/// A text file read whole, of a size a file tool reads.
pub(crate) fn read_text(root: &Path, given: &str) -> Result<String, String> {
    text_of(given, read_bytes(root, given)?)
}

/// The bytes of a file of the program's directory, of a size that is read.
fn read_bytes(root: &Path, given: &str) -> Result<Vec<u8>, String> {
    let p = inside(root, given)?;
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
    std::fs::read(&p).map_err(|e| format!("`{given}`: {e}"))
}

/// The lines a step asked for, all of them.
fn part_of(given: &str, t: &str, from: Option<i64>, count: Option<i64>) -> Result<String, String> {
    let (start, want) = lines_asked(given, t.lines().count(), from, count)?;
    let part: Vec<&str> = t.lines().skip(start).take(want).collect();
    Ok(part.join("\n"))
}

/// How many lines come before the first one asked for, and how many are.
fn lines_asked(
    given: &str,
    total: usize,
    from: Option<i64>,
    count: Option<i64>,
) -> Result<(usize, usize), String> {
    let from = from.unwrap_or(1);
    if from < 1 {
        return Err("`from_line` counts from 1, the first line".into());
    }
    if count.is_some_and(|n| n < 1) {
        return Err("`lines` is how many lines to read: 1 or more".into());
    }
    let start = (from - 1) as usize;
    if start > 0 && start >= total {
        return Err(format!(
            "`{given}` has {total} lines: from_line {from} is past its end"
        ));
    }
    let left = total - start;
    Ok((start, count.map_or(left, |n| (n as usize).min(left))))
}

/// The part of a text asked for, by its lines: from `from` (the first is
/// 1), `count` of them (all to the end when None). Each line as `show`
/// writes it, and the whole cut at `MOST_TEXT` characters on a line's end.
/// What is left out of what was asked is said, with the line to read on
/// from; with `tell_rest`, so is the rest of the file past it.
pub(crate) fn lines_of(
    given: &str,
    t: &str,
    from: Option<i64>,
    count: Option<i64>,
    most_lines: usize,
    tell_rest: bool,
    show: impl Fn(usize, &str) -> String,
) -> Result<String, String> {
    let all: Vec<&str> = t.lines().collect();
    let total = all.len();
    let (start, want) = lines_asked(given, total, from, count)?;
    let mut out = String::new();
    let mut size = 0;
    let mut shown = 0;
    for (i, line) in all[start..start + want].iter().enumerate() {
        if shown >= most_lines {
            break;
        }
        let mut one = show(start + i + 1, line);
        let mut n = one.chars().count();
        if shown > 0 && size + n + 1 > MOST_TEXT {
            break;
        }
        // One line longer than all a read gives (a minified file): its
        // beginning.
        if n > MOST_TEXT {
            one = one.chars().take(MOST_TEXT).collect();
            one.push_str(&format!(" … (line cut: more than {MOST_TEXT} characters)"));
            n = MOST_TEXT;
        }
        if shown > 0 {
            out.push('\n');
            size += 1;
        }
        out.push_str(&one);
        size += n;
        shown += 1;
    }
    let last = start + shown;
    if shown < want || (tell_rest && last < total) {
        out.push_str(&format!(
            "\n… (lines {}-{last} of {total}: read on with from_line: {})",
            start + 1,
            last + 1
        ));
    }
    Ok(out)
}

/// A path pattern, as `find_files` and `grep` read it: `*` for any
/// characters, a folder's `/` included (as it always was), `**` for any
/// folders, `?` for one character, `{a,b}` for either, `[abc]` for one of
/// them. A pattern with no folder in it names files in any folder; a pattern
/// with no wildcard names a path, or a path's end.
pub(crate) struct Pattern {
    plain: String,
    glob: Option<globset::GlobMatcher>,
}

impl Pattern {
    pub(crate) fn new(pattern: &str) -> Result<Pattern, String> {
        let plain = pattern.trim_start_matches("./").to_string();
        let glob = if plain.contains(['*', '?', '[', '{']) {
            let g = globset::GlobBuilder::new(&plain)
                .literal_separator(false)
                .backslash_escape(true)
                .empty_alternates(true)
                .build()
                .map_err(|e| format!("the pattern `{pattern}`: {}", e.kind()))?;
            Some(g.compile_matcher())
        } else {
            None
        };
        Ok(Pattern { plain, glob })
    }

    pub(crate) fn matches(&self, path: &str) -> bool {
        match &self.glob {
            None => path == self.plain || path.ends_with(&format!("/{}", self.plain)),
            Some(g) if self.plain.contains('/') => g.is_match(path),
            Some(g) => g.is_match(path.rsplit('/').next().unwrap_or(path)),
        }
    }
}

/// The answer of a file tool, or None for a tool that is not one.
pub fn call(
    name: &str,
    args: &Value,
    root: Option<&Path>,
    writes: bool,
) -> Option<Result<Value, String>> {
    if name == "diff_text" {
        return Some(crate::edits::diff_text(args));
    }
    if !NAMES.contains(&name) && !PROGRAMS.contains(&name) {
        return None;
    }
    let Some(root) = root else {
        return Some(Err(
            "files are read in a program's directory, and there is none here".into(),
        ));
    };
    if WRITERS.contains(&name) && !writes {
        return Some(Err(in_a_test(name)));
    }
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    Some((|| match name {
        // A program's `read(path)`. A workbook is the rows of its only sheet,
        // for `Type.from_csv`: which one of several is not guessed.
        "read" => {
            let given = text("path");
            let bytes = read_bytes(root, &given)?;
            match crate::sheets::is_book(&bytes) {
                true => crate::sheets::csv(&given, &bytes, None).map(Value::String),
                false => text_of(&given, bytes).map(Value::String),
            }
        }
        "read_as" => {
            let given = text("path");
            let bytes = read_bytes(root, &given)?;
            text_as(&given, bytes, &text("letters")).map(Value::String)
        }
        "sheet" => {
            let given = text("path");
            let bytes = read_bytes(root, &given)?;
            crate::sheets::csv(&given, &bytes, Some(&text("sheet"))).map(Value::String)
        }
        "sheets" => {
            let given = text("path");
            let bytes = read_bytes(root, &given)?;
            crate::sheets::names(&given, &bytes).map(|n| json!(n))
        }
        "read_file" => {
            let given = text("path");
            let t = read_text(root, &given)?;
            let (from, count) = (number(args, "from_line"), number(args, "lines"));
            let whole = crate::amount::whole();
            if from.is_none() && count.is_none() && (whole || t.chars().count() <= MOST_TEXT) {
                return Ok(json!(t));
            }
            // A program that follows a file asks for what came after the last
            // line it read: nothing yet is no fault. A model has miscounted.
            if whole && from == Some(t.lines().count() as i64 + 1) {
                return Ok(json!(""));
            }
            if whole {
                return part_of(&given, &t, from, count).map(Value::String);
            }
            lines_of(&given, &t, from, count, usize::MAX, false, |_, l| {
                l.to_string()
            })
            .map(Value::String)
        }
        "write_file" => {
            let given = text("path");
            let p = changed(root, &given)?;
            if p.is_dir() || p == root.real().unwrap_or_default() {
                return Err(format!("`{given}` is a folder: give a file's path"));
            }
            if let Some(answer) = changing::made(|was| Ok(changing::stamp(&p) != *was)) {
                return answer;
            }
            if let Some(dir) = p.parent() {
                crate::durable::create_dir_all(dir).map_err(|e| format!("`{given}`: {e}"))?;
            }
            let body = text("text");
            let answer = json!(format!(
                "wrote {given} ({} characters)",
                body.chars().count()
            ));
            changing::begins(name, &given, changing::stamp(&p), &answer);
            put(&p, &given, &body)?;
            Ok(answer)
        }
        "list_files" => {
            let p = inside(root, &text("path"))?;
            let mut names: Vec<String> = std::fs::read_dir(&p)
                .map_err(|e| format!("`{}`: {e}", text("path")))?
                .flatten()
                .map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        format!("{n}/")
                    } else {
                        n
                    }
                })
                .collect();
            names.sort();
            names.truncate(MOST_ITEMS);
            Ok(json!(names))
        }
        "find_files" => {
            let pattern = Pattern::new(&text("pattern"))?;
            let mut all = vec![];
            walk(&root.real().map_err(|e| e.to_string())?, &mut all);
            let found: Vec<String> = all
                .iter()
                .map(|p| relative(root, p))
                .filter(|r| pattern.matches(r))
                .take(MOST_ITEMS)
                .collect();
            Ok(json!(found))
        }
        "grep" => grep(root, args),
        "file_exists" => {
            let p = inside(root, &text("path"));
            Ok(json!(p.is_ok_and(|p| p.exists())))
        }
        _ => crate::edits::call(name, args, root),
    })())
}

/// The place a file an agent writes goes, inside `root`, or why it may not:
/// a kept file, a folder, a path outside. For a tool that writes besides
/// `write_file` (`download_file`).
pub fn writable(root: &Path, given: &str) -> Result<PathBuf, String> {
    let p = changed(root, given)?;
    if p.is_dir() || p == root.real().unwrap_or_default() {
        return Err(format!("`{given}` is a folder: give a file's path"));
    }
    Ok(p)
}

/// The lines that hold a text, letter for letter, or that a regular
/// expression finds (`regex: true`), with lines around them if asked.
fn grep(root: &Path, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let needle = text("text");
    if needle.is_empty() {
        return Err("give the text to look for".into());
    }
    let regex = args["regex"].as_bool().unwrap_or(false);
    let no_case = args["ignore_case"].as_bool().unwrap_or(false);
    let context = number(args, "context").unwrap_or(0);
    if !(0..=MOST_CONTEXT).contains(&context) {
        return Err(format!(
            "`context` is the lines shown around each line found: 0 to {MOST_CONTEXT}"
        ));
    }
    let context = context as usize;
    // A regular expression of the `regex` crate: it runs in a time that
    // grows with the text, never more, whatever the pattern.
    let re = if regex || no_case {
        let source = if regex {
            needle.clone()
        } else {
            regex::escape(&needle)
        };
        Some(
            regex::RegexBuilder::new(&source)
                .case_insensitive(no_case)
                .size_limit(1 << 20)
                .dfa_size_limit(1 << 20)
                .build()
                .map_err(|e| format!("the regular expression `{needle}`: {e}"))?,
        )
    } else {
        None
    };
    let found = |line: &str| match &re {
        Some(re) => re.is_match(line),
        None => line.contains(&needle),
    };
    let only = match args["files"].as_str().filter(|s| !s.is_empty()) {
        Some(p) => Some(Pattern::new(p)?),
        None => None,
    };
    let p = inside(root, &text("path"))?;
    let mut files = vec![];
    if p.is_dir() {
        walk(&p, &mut files);
    } else {
        files.push(p);
    }
    let mut lines: Vec<String> = vec![];
    let mut hits = 0;
    'files: for f in &files {
        let rel = relative(root, f);
        if only.as_ref().is_some_and(|o| !o.matches(&rel)) {
            continue;
        }
        // Text files of a reasonable size; a model's weights are not
        // searched.
        if std::fs::metadata(f)
            .map(|m| !m.is_file() || m.len() > MOST_BYTES)
            .unwrap_or(true)
        {
            continue;
        }
        let Ok(body) = std::fs::read_to_string(f) else {
            continue;
        };
        let all: Vec<&str> = body.lines().collect();
        // The last line written of this file, so that lines shown around
        // two lines found are written once.
        let mut upto: Option<usize> = None;
        for (i, line) in all.iter().enumerate() {
            if !found(line) {
                continue;
            }
            let from = i.saturating_sub(context);
            let from = upto.map_or(from, |u| from.max(u + 1));
            if context > 0 && !lines.is_empty() && upto.is_none_or(|u| from > u + 1) {
                lines.push("--".into());
            }
            for (j, around) in all.iter().enumerate().take(i).skip(from) {
                lines.push(format!("{rel}-{}- {}", j + 1, around.trim_end()));
            }
            lines.push(format!("{rel}:{}: {}", i + 1, line.trim_end()));
            hits += 1;
            upto = Some(i);
            if hits >= MOST_LINES {
                lines.push(format!("… (more than {MOST_LINES} lines)"));
                break 'files;
            }
            // The lines after it, up to the next line found.
            let mut j = i + 1;
            while j < all.len() && j <= i + context && !found(all[j]) {
                lines.push(format!("{rel}-{}- {}", j + 1, all[j].trim_end()));
                upto = Some(j);
                j += 1;
            }
        }
    }
    Ok(json!(lines.join("\n")))
}
