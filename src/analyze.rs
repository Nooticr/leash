//! `leash analyze`: everything there is to say about a program before it
//! runs. What the compiler refuses, from every pass that can still be made
//! once one has spoken; then, on a program it accepts, what is legal and
//! probably not meant. Each remark has a code, a severity and a place, as
//! text for a person or as JSON for a tool; the language server sends the
//! same remarks to an editor.

use crate::ast::{self, Ensure, Expr, Part, Step};
use crate::lexer::{join_paths, lex, Tok, Token};
use crate::real::Real as _;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
    /// The compiler refuses the program.
    Error,
    /// Accepted, and probably not what was meant.
    Warning,
    /// Accepted; something a reader would want to know.
    Hint,
}

impl Severity {
    pub fn word(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Hint => "hint",
        }
    }
}

/// One remark. Lines and columns count from 1; a column is a character,
/// and `end_column` is the first one past the remark.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub end_column: usize,
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
}

/// The codes, and what each is about. An error's code is the pass that
/// spoke; a warning's or a hint's is the thing it found.
pub const CODES: &[(&str, &str)] = &[
    ("syntax", "the file cannot be read as Leash"),
    ("load", "the files of the program do not fit together"),
    ("rules", "a rule of the language is broken"),
    ("types", "a value is not of the type its place wants"),
    ("flow", "an agent could fail with nobody told"),
    ("internal", "the analyzer itself failed on this program"),
    ("unused", "something is declared or named and never used"),
    ("constant", "a condition that is always the same"),
    (
        "unbounded",
        "a loop with no `up to` that spends, and no limit said",
    ),
    ("secret", "what looks like a key, written in the program"),
    ("open-door", "an endpoint anyone may call, with no limit"),
    ("clear-text", "a key sent over plain http"),
    (
        "idle-script",
        "a script in a page, which no browser runs there",
    ),
    (
        "open-input",
        "text anyone may send reaches a tool that acts",
    ),
    (
        "shown-whole",
        "a goal shows a part of a value, and the agent reads all of it",
    ),
    (
        "deprecated",
        "what says of itself that it is on its way out, still used",
    ),
    (
        "text-in-a-body",
        "words of a call put into XML or JSON as they are",
    ),
    ("undescribed", "an endpoint that does not say what it does"),
    ("untested", "a workflow no test plays"),
    (
        "late-undo",
        "a call that a time limit may give up before its `undo` is written down",
    ),
    (
        "run-undo",
        "a workflow with an `undo` of its own, played where it may come too late, and none after its `run`",
    ),
    (
        "incomplete-call",
        "a call in a test that lacks what its tool needs: it is refused, and not made",
    ),
];

pub struct Report {
    /// What was asked for, as it was given.
    pub program: String,
    /// The files that were read, the entry first.
    pub files: Vec<String>,
    /// Their texts, in the same order.
    pub sources: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    /// The program put together, when its files could all be read: what
    /// an editor looks declarations up in. It may have been refused.
    pub file: Option<ast::File>,
    /// The passes that could not be made, because of an error an earlier
    /// one found: what the program may still hold that nobody looked for.
    pub not_made: Vec<&'static str>,
}

/// The longest line shown whole. Of a longer one (a table, a file written by
/// a program) a part is, around the place.
const SHOWN: usize = 240;

/// A line as it is shown, and what marks the place under it.
fn marked(text: &str, column: usize, end: usize) -> (String, String) {
    let line: Vec<char> = text
        .trim_end()
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect();
    let (at, long) = (column.saturating_sub(1), end.saturating_sub(column).max(1));
    if line.len() <= SHOWN {
        return (
            line.into_iter().collect(),
            " ".repeat(at) + &"^".repeat(long),
        );
    }
    let from = at.saturating_sub(SHOWN / 3).min(line.len() - SHOWN);
    let to = from + SHOWN;
    let (before, after) = (
        if from > 0 { "…" } else { "" },
        if to < line.len() { "…" } else { "" },
    );
    let shown: String = line[from..to].iter().collect();
    let room = to.saturating_sub(at).max(1);
    (
        format!("{before}{shown}{after}"),
        " ".repeat(at - from + before.chars().count()) + &"^".repeat(long.min(room)),
    )
}

impl Report {
    pub fn count(&self, s: Severity) -> usize {
        self.diagnostics.iter().filter(|d| d.severity == s).count()
    }

    pub fn json(&self) -> Value {
        json!({
            "program": self.program,
            "files": self.files,
            "summary": {
                "errors": self.count(Severity::Error),
                "warnings": self.count(Severity::Warning),
                "hints": self.count(Severity::Hint),
            },
            "diagnostics": self.diagnostics.iter().map(|d| json!({
                "file": d.file,
                "line": d.line,
                "column": d.column,
                "end_column": d.end_column,
                "severity": d.severity.word(),
                "code": d.code,
                "message": d.message,
            })).collect::<Vec<_>>(),
        })
    }

    /// Each remark with the line it is about under it, then the count.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for d in &self.diagnostics {
            out.push_str(&format!(
                "{}[{}]: {}\n",
                d.severity.word(),
                d.code,
                d.message
            ));
            if d.line == 0 {
                out.push_str(&format!("  --> {}\n\n", d.file));
                continue;
            }
            out.push_str(&format!("  --> {}:{}:{}\n", d.file, d.line, d.column));
            if let Some(text) = self.line_of(&d.file, d.line) {
                let (shown, under) = marked(&text, d.column, d.end_column);
                out.push_str(&format!("{:>6} | {shown}\n       | {under}\n", d.line));
            }
            out.push('\n');
        }
        let (e, w, h) = (
            self.count(Severity::Error),
            self.count(Severity::Warning),
            self.count(Severity::Hint),
        );
        if e + w + h == 0 {
            out.push_str(&format!(
                "ok: nothing to say about {} file(s)\n",
                self.files.len().max(1)
            ));
        } else {
            out.push_str(&format!("{e} error(s), {w} warning(s), {h} hint(s)\n"));
        }
        out
    }

    fn line_of(&self, file: &str, line: usize) -> Option<String> {
        let text = match self.files.iter().position(|f| f == file) {
            Some(i) => self.sources.get(i).cloned(),
            None => None,
        }
        .or_else(|| crate::read_source(std::path::Path::new(file)).ok())?;
        text.lines().nth(line.checked_sub(1)?).map(String::from)
    }
}

/// Where in its line a remark points: the first name the message quotes
/// that the line holds, or the line from its first word to its last.
fn span(text: &str, message: &str) -> (usize, usize) {
    quoted(text, message).unwrap_or_else(|| {
        let lead = text.len() - text.trim_start().len();
        let col = text[..lead].chars().count() + 1;
        (col, col + text.trim().chars().count().max(1))
    })
}

/// Where a remark about `message` belongs in a file, given the line the
/// compiler named. The compiler names the line of a statement; what is
/// wrong may sit lower down in the block the statement opens (an `ensure`
/// in the body of a `task`). When the line does not hold the name the
/// message quotes and that block does, the remark moves to it. What the
/// lexer or the parser stopped on is known to the character (`fault`).
fn place(all: &str, line: usize, message: &str) -> (usize, usize, usize) {
    if let Some(at) = crate::fault::place(all, line, message) {
        return at;
    }
    if let Some((c, e)) = all
        .lines()
        .nth(line.saturating_sub(1))
        .and_then(|l| open_wait(l, message))
    {
        return (line, c, e);
    }
    // Inside the expression it is about, where that is known.
    if let Some(at) = crate::about::stretch(all, line, message) {
        return in_stretch(all, at, message);
    }
    let lines: Vec<&str> = all.lines().collect();
    let Some(first) = line.checked_sub(1).and_then(|i| lines.get(i)) else {
        return (line, 1, 2);
    };
    if let Some((c, e)) = quoted(first, message) {
        return (line, c, e);
    }
    // The block opened on the line: its lines, until its braces close.
    // What is said of a test may be of any line under its `run`.
    let mut depth: i64 = i64::from(message.starts_with("test \"") && !first.contains('{'));
    let mut end = line;
    for (i, text) in lines.iter().enumerate().skip(line - 1).take(80) {
        end = i + 1;
        let mut in_text = false;
        let mut prev = ' ';
        for ch in text.chars() {
            match ch {
                '"' if prev != '\\' => in_text = !in_text,
                '{' if !in_text => depth += 1,
                '}' if !in_text => depth -= 1,
                '/' if !in_text && prev == '/' => break,
                _ => {}
            }
            prev = ch;
        }
        if depth <= 0 {
            break;
        }
    }
    // Each name the message quotes in turn, the first one first: the name
    // at fault comes before a suggestion (`did you mean ...`).
    // A text that happens to hold it is not where it is named, unless
    // nothing else is.
    for q in message.split('`').skip(1).step_by(2) {
        let one = alone(q, message);
        for in_texts in [false, true] {
            for (i, l) in lines.iter().enumerate().take(end).skip(line) {
                if let Some((c, e)) = quoted_where(l, &one, 0..l.len(), in_texts) {
                    return (i + 1, c, e);
                }
            }
        }
    }
    let (c, e) = span(first, message);
    (line, c, e)
}

/// A wait with no end, on a line that holds more: what is said of it quotes it
/// as it is written with one (`wait for signal go timeout 3d -> g`), and what
/// is wrong is as far as the time that is missing.
fn open_wait(text: &str, message: &str) -> Option<(usize, usize)> {
    let mut quoted = message.split('`').skip(1).step_by(2);
    let as_written = quoted.find_map(|q| Some(q.split_once(" timeout 3d")?.0))?;
    let words = words_of(text);
    let (at, _) = text
        .match_indices(as_written)
        .find(|(i, _)| !words.iter().any(|w| w.contains(i)))?;
    let column = text[..at].chars().count() + 1;
    Some((column, column + as_written.chars().count()))
}

/// What is said of a name that nobody declared.
const UNKNOWN: &str = " is not defined here";

/// The message as if it quoted this name alone.
fn alone(q: &str, message: &str) -> String {
    let of = if message.contains(UNKNOWN) {
        UNKNOWN
    } else {
        ""
    };
    format!("`{q}`{of}")
}

/// The first name the message quotes that stands between these bytes of
/// `all`, or what of it is on its first row.
fn in_stretch(all: &str, (from, to): (usize, usize), message: &str) -> (usize, usize, usize) {
    let mut rows = vec![];
    let mut at = all[..from].rfind('\n').map_or(0, |i| i + 1);
    let first = all[..at].matches('\n').count() + 1;
    for row in all[at..].split_inclusive('\n') {
        if at >= to {
            break;
        }
        rows.push((at, row.trim_end()));
        at += row.len();
    }
    for q in message.split('`').skip(1).step_by(2) {
        for (i, (at, row)) in rows.iter().enumerate() {
            let within = from.saturating_sub(*at)..(to - at).min(row.len());
            if let Some((c, e)) = quoted_within(row, &alone(q, message), within) {
                return (first + i, c, e);
            }
        }
    }
    let (at, row) = rows[0];
    let column = |byte: usize| row[..byte - at].chars().count() + 1;
    (first, column(from), column(to.min(at + row.len())))
}

/// The columns of the first name the message quotes that the line holds.
/// A message about a member of a workspace says which first (`member
/// `editor`: ...`): what it is about comes after, when the line holds it.
/// Where on a line the name a message quotes stands, when it is there.
pub(crate) fn quoted_columns(text: &str, message: &str) -> Option<(usize, usize)> {
    quoted(text, message)
}

fn quoted(text: &str, message: &str) -> Option<(usize, usize)> {
    let about = message
        .strip_prefix("member `")
        .and_then(|m| m.split_once("`: "))
        .map(|(_, rest)| rest);
    about
        .and_then(|rest| quoted_in(text, rest))
        .or_else(|| quoted_in(text, message))
}

fn quoted_in(text: &str, message: &str) -> Option<(usize, usize)> {
    quoted_within(text, message, 0..text.len())
}

fn quoted_within(
    text: &str,
    message: &str,
    within: std::ops::Range<usize>,
) -> Option<(usize, usize)> {
    let mut tries = [false, true].into_iter();
    tries.find_map(|in_texts| quoted_where(text, message, within.clone(), in_texts))
}

/// What of a line is the words of a text, or of a remark: not the values
/// that stand in a text (`"{name}"`).
fn words_of(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![];
    let (mut from, mut depth, mut prev) = (None, 0, ' ');
    for (i, c) in line.char_indices() {
        match (from, c) {
            (_, _) if prev == '\\' => {
                prev = ' ';
                continue;
            }
            (None, '"') if depth > 0 => {}
            (None, '"') => from = Some(i),
            (None, '/') if prev == '/' && depth == 0 => {
                out.push(i..line.len());
                return out;
            }
            (None, '}') if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    from = Some(i);
                }
            }
            (None, '{') if depth > 0 => depth += 1,
            (Some(at), '{') => {
                out.push(at..i);
                (from, depth) = (None, 1);
            }
            (Some(at), '"') => {
                out.push(at..i);
                from = None;
            }
            _ => {}
        }
        prev = c;
    }
    out.extend(from.map(|at| at..line.len()));
    out
}

fn quoted_where(
    text: &str,
    message: &str,
    within: std::ops::Range<usize>,
    in_texts: bool,
) -> Option<(usize, usize)> {
    let texts = match in_texts {
        true => vec![],
        false => words_of(text),
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    // `Cell { x: x }`: the name that nobody declared is the second.
    let read = message.contains(UNKNOWN);
    let mut quoted = message.split('`').skip(1).step_by(2);
    let found = quoted.find_map(|q| {
        // `.push(...)` stands for a call the line writes with its values.
        let q = q.strip_suffix("(...)").unwrap_or(q);
        let tries = [q, q.rsplit("::").next().unwrap_or(q)];
        tries.into_iter().filter(|t| !t.is_empty()).find_map(|t| {
            text.match_indices(t).find_map(|(at, _)| {
                let before = text[..at].chars().next_back();
                let after = text[at + t.len()..].chars().next();
                let field = text[at + t.len()..].starts_with(':');
                let whole = !(read && field)
                    && within.start <= at
                    && at + t.len() <= within.end
                    && !texts.iter().any(|r| r.contains(&at))
                    && !(t.starts_with(word) && before.is_some_and(word))
                    && !(t.ends_with(word) && after.is_some_and(word));
                whole.then(|| {
                    let col = text[..at].chars().count() + 1;
                    (col, col + t.chars().count())
                })
            })
        })
    });
    found
}

/// `path:12: message`, as the loader writes its errors.
pub(crate) fn located(err: &str) -> (String, usize, String) {
    let mut from = 0;
    while let Some(i) = err[from..].find(':') {
        let at = from + i;
        let rest = &err[at + 1..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with(':') {
            return (
                err[..at].to_string(),
                rest[..digits].parse().unwrap_or(0),
                rest[digits + 1..].trim_start().to_string(),
            );
        }
        from = at + 1;
    }
    match err.split_once(".leash: ") {
        Some((file, msg)) => (format!("{file}.leash"), 0, msg.to_string()),
        None => (String::new(), 0, err.to_string()),
    }
}

/// The passes `not_made` names.
const RULES: &str = "the rules of the language";
const TYPES: &str = "the types";
const FLOW: &str = "where each agent's failure goes";
const UNTRUSTED: &str = "where text from outside goes";

/// An error that names no file of the program is about the path asked
/// for: `desk: no main.leash here` is said of `desk`, once.
fn unprefixed(path: &str, file: String, message: String) -> (String, String) {
    if !file.is_empty() {
        return (file, message);
    }
    match message.strip_prefix(&format!("{path}: ")) {
        Some(m) => (path.to_string(), m.to_string()),
        None => (path.to_string(), message),
    }
}

/// A pass of the compiler, made even on a program an earlier pass refused:
/// it may then meet what it never expects, and that is not the program's
/// fault.
fn pass<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

/// Everything there is to say about the program at `path`: a file, or a
/// directory holding a `main.leash`.
pub fn analyze(path: &str) -> Report {
    // Whatever the program holds, the analyzer answers: an editor asks at
    // every keystroke, of texts that are half written.
    pass(|| read(path)).unwrap_or_else(|| Report {
        program: path.to_string(),
        files: vec![path.to_string()],
        sources: vec![],
        diagnostics: vec![Diagnostic {
            file: path.to_string(),
            line: 0,
            column: 1,
            end_column: 2,
            severity: Severity::Error,
            code: "internal",
            message: "the analyzer stopped on this program without a reason to give: `leash check` has the compiler's own word".into(),
        }],
        file: None,
        not_made: vec![],
    })
}

/// What `leash check` says of a program the compiler refuses. The compiler
/// stops at the first pass that finds something; the analyzer makes every
/// pass it still can. Its errors are said, each where it is written, with
/// the compiler's own (`compiler`, as the loader words them) among them
/// whatever the analyzer made of the program.
pub fn refusal(path: &str, compiler: &[String]) -> Report {
    let mut report = analyze(path);
    report.diagnostics.retain(|d| d.severity == Severity::Error);
    if !compiler.is_empty() {
        report.diagnostics.retain(|d| d.code != "internal");
    }
    let same = |a: &str, b: &str| {
        let canon = |p: &str| std::path::Path::new(p).real().ok();
        a == b || (canon(a).is_some() && canon(a) == canon(b))
    };
    for e in compiler {
        let (file, line, message) = located(e);
        let (file, message) = unprefixed(path, file, message);
        let said = report
            .diagnostics
            .iter()
            .any(|d| d.message == message && (d.line == 0 || line == 0 || same(&d.file, &file)));
        if said {
            continue;
        }
        let all = match report.files.iter().position(|f| same(f, &file)) {
            Some(i) => report.sources.get(i).cloned().unwrap_or_default(),
            None => crate::read_source(std::path::Path::new(&file)).unwrap_or_default(),
        };
        let (line, column, end_column) = place(&all, line, &message);
        report.diagnostics.push(Diagnostic {
            file,
            line,
            column,
            end_column,
            severity: Severity::Error,
            code: "load",
            message,
        });
    }
    // An error a later pass finds on a line an earlier pass already
    // refused is most often that refusal again, seen from further on (a
    // call of an `fn` that is not there has no type): it waits.
    let pass_of = |code: &str| match code {
        "types" => 1,
        "flow" | "untrusted" => 2,
        _ => 0,
    };
    let earlier: Vec<(String, usize, u8)> = report
        .diagnostics
        .iter()
        .map(|d| (d.file.clone(), d.line, pass_of(d.code)))
        .collect();
    // Nor is anything said of the values of a type that is not declared:
    // what they can do is not known before it is.
    let unknown: Vec<String> = report
        .diagnostics
        .iter()
        .filter(|d| pass_of(d.code) == 0)
        .filter_map(|d| d.message.split("type `").nth(1))
        .filter_map(|rest| rest.split_once("` is not declared"))
        .map(|(name, _)| name.to_string())
        .collect();
    let of_an_unknown = |d: &Diagnostic| {
        d.message
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|w| unknown.iter().any(|u| u == w))
    };
    report.diagnostics.retain(|d| {
        let mine = pass_of(d.code);
        if mine == 1 && of_an_unknown(d) {
            return false;
        }
        d.line == 0
            || !earlier
                .iter()
                .any(|(f, l, p)| *f == d.file && *l == d.line && *p < mine)
    });
    let order: Vec<String> = report.files.clone();
    let rank = |f: &str| order.iter().position(|o| o == f).unwrap_or(usize::MAX);
    report
        .diagnostics
        .sort_by_key(|d| (rank(&d.file), d.file.clone(), d.line, d.column));
    report
}

impl Report {
    /// The errors as `leash check` prints them: `path:line:column: message`,
    /// the line under it with the place marked, what could not be checked
    /// because of them, and the count.
    pub fn refusal_text(&self) -> String {
        let mut out = String::new();
        for d in &self.diagnostics {
            if d.line == 0 {
                out.push_str(&format!("{}: {}\n", d.file, d.message));
                continue;
            }
            out.push_str(&format!(
                "{}:{}:{}: {}\n",
                d.file, d.line, d.column, d.message
            ));
            if let Some(text) = self
                .line_of(&d.file, d.line)
                .filter(|t| !t.trim().is_empty())
            {
                let (shown, under) = marked(&text, d.column, d.end_column);
                out.push_str(&format!("{:>8} | {shown}\n         | {under}\n", d.line));
            }
        }
        if !self.not_made.is_empty() && self.diagnostics.iter().any(|d| d.line > 0) {
            out.push_str(&format!(
                "not checked until these are fixed: {}\n",
                self.not_made.join(", ")
            ));
        }
        out.push_str(&format!(
            "{} error(s): nothing was run",
            self.diagnostics.len()
        ));
        out
    }
}

/// A workspace: each member as a program, and then what the members say of
/// each other.
fn read_workspace(path: &str) -> Report {
    use crate::workspace;
    let mut report = Report {
        program: path.to_string(),
        files: vec![],
        sources: vec![],
        diagnostics: vec![],
        file: None,
        not_made: vec![],
    };
    // The words of each file, in the order of `report.files`, for an editor
    // that asks what a place names: each member is read in turn, and what
    // is traced is the last program read, so each member's is kept as it is
    // read.
    let mut traced = crate::trace_take().map(|_| vec![]);
    let remark = |report: &mut Report, traced: &mut Option<Vec<_>>, e: &str| {
        let (file, line, message) = located(e);
        let file = if file.is_empty() {
            path.to_string()
        } else {
            file
        };
        let all = crate::read_source(std::path::Path::new(&file)).unwrap_or_default();
        let (line, column, end_column) = place(&all, line, &message);
        if !report.files.contains(&file) {
            report.files.push(file.clone());
            report
                .sources
                .push(crate::read_source(std::path::Path::new(&file)).unwrap_or_default());
            if let Some(t) = traced.as_mut() {
                t.push(vec![]);
            }
        }
        report.diagnostics.push(Diagnostic {
            file,
            line,
            column,
            end_column,
            severity: Severity::Error,
            code: "load",
            message,
        });
    };
    let Some(file) = workspace::root_file(path) else {
        return report;
    };
    let layout = match workspace::read_layout(&file) {
        Ok(l) => l,
        Err(errs) => {
            for e in errs {
                remark(&mut report, &mut traced, &e);
            }
            if let Some(t) = traced {
                crate::trace_put(t);
            }
            return report;
        }
    };
    for e in &layout.problems {
        remark(&mut report, &mut traced, e);
    }
    let mut clean = layout.problems.is_empty();
    // Each member is read once for all the members that take from it.
    let _sitting = crate::workspace::Sitting::new();
    for m in &layout.members {
        if !m.dir.join("main.leash").is_file() {
            continue;
        }
        let sub = analyze(&m.dir.to_string_lossy());
        let mut words = crate::trace_take().unwrap_or_default().into_iter();
        clean &= sub.count(Severity::Error) == 0;
        for (f, t) in sub.files.into_iter().zip(sub.sources) {
            let w = words.next().unwrap_or_default();
            if !report.files.contains(&f) {
                report.files.push(f);
                report.sources.push(t);
                if let Some(all) = traced.as_mut() {
                    all.push(w);
                }
            }
        }
        report.diagnostics.extend(sub.diagnostics);
        for n in sub.not_made {
            if !report.not_made.contains(&n) {
                report.not_made.push(n);
            }
        }
    }
    if clean {
        if let Err(errs) = crate::untraced(|| workspace::load(path)) {
            for e in errs {
                remark(&mut report, &mut traced, &e);
            }
        }
    }
    if let Some(t) = traced {
        crate::trace_put(t);
    }
    report
}

fn read(path: &str) -> Report {
    if crate::workspace::is_workspace(path)
        && !std::path::Path::new(path).join("main.leash").is_file()
    {
        return read_workspace(path);
    }
    let mut report = Report {
        program: path.to_string(),
        files: vec![],
        sources: vec![],
        diagnostics: vec![],
        file: None,
        not_made: vec![],
    };
    let merged = match crate::merge(path, false) {
        Ok(m) => m,
        Err(errs) => {
            let code = if crate::stopped_on_syntax() {
                "syntax"
            } else {
                "load"
            };
            for e in errs {
                let (file, line, message) = located(&e);
                let (file, message) = unprefixed(path, file, message);
                let all = crate::read_source(std::path::Path::new(&file)).unwrap_or_default();
                let (line, column, end_column) = place(&all, line, &message);
                if !report.files.contains(&file) {
                    report.files.push(file.clone());
                }
                report.diagnostics.push(Diagnostic {
                    file,
                    line,
                    column,
                    end_column,
                    severity: Severity::Error,
                    code,
                    message,
                });
            }
            report.not_made = vec![RULES, TYPES, FLOW, UNTRUSTED];
            return report;
        }
    };
    let crate::Merged {
        mut file,
        files,
        sources,
        ..
    } = merged;
    report.files = files;
    report.sources = sources;

    // Each pass on its own, so that one remark does not hide the others.
    // What a value is given to is settled first: past a refusal there,
    // nothing else can be read.
    let mut found: Vec<(&'static str, String)> = vec![];
    let mut aside = vec![];
    let linked = crate::prepared(&mut file, &mut aside);
    found.extend(aside.into_iter().map(|e| ("rules", e)));
    let mut broke = false;
    if linked.is_empty() {
        crate::about::begin();
        let rules = crate::check::check(&file);
        let sound = rules.is_empty();
        found.extend(rules.into_iter().map(|e| ("rules", e)));
        // The types pass reads method calls as it numbers them: on a copy,
        // so that what follows reads the program as it was written.
        let mut numbered = file.clone();
        let next = crate::generic::number(&mut numbered);
        match pass(|| crate::types::settle(&numbered, next).0) {
            Some(errs) => found.extend(errs.into_iter().map(|e| ("types", e))),
            None => broke = true,
        }
        // Where agents go is followed only among names that all resolve.
        if sound {
            match pass(|| crate::flow::analyze(&file).errs) {
                Some(errs) => found.extend(errs.into_iter().map(|e| ("flow", e))),
                None => broke = true,
            }
            match pass(|| crate::taint::analyze(&file)) {
                Some(errs) => found.extend(errs.into_iter().map(|e| ("untrusted", e))),
                None => broke = true,
            }
        } else {
            report.not_made = vec![FLOW, UNTRUSTED];
        }
    } else {
        found.extend(linked.into_iter().map(|e| ("rules", e)));
        report.not_made = vec![RULES, TYPES, FLOW, UNTRUSTED];
    }
    if broke && found.is_empty() {
        found.push((
            "internal",
            "the analyzer stopped on this program without a reason to give: `leash check` has the compiler's own word".into(),
        ));
    }
    let mut seen = HashSet::new();
    for (code, err) in found {
        let (n, message) = err
            .strip_prefix("line ")
            .and_then(|r| r.split_once(':'))
            .and_then(|(n, m)| {
                n.parse::<usize>()
                    .ok()
                    .map(|n| (n, m.trim_start().to_string()))
            })
            .unwrap_or((0, err.clone()));
        if !seen.insert((n, message.clone())) {
            continue;
        }
        report.push(n, None, Severity::Error, code, message);
    }

    if report.count(Severity::Error) == 0 {
        lints(&file, &mut report);
    }
    report.file = Some(file);
    let order: HashMap<&str, usize> = report
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.as_str(), i))
        .collect();
    let mut all = std::mem::take(&mut report.diagnostics);
    all.sort_by_key(|d| {
        (
            order.get(d.file.as_str()).copied().unwrap_or(usize::MAX),
            d.line,
            d.severity,
            d.column,
        )
    });
    report.diagnostics = all;
    report
}

impl Report {
    /// A remark at a line numbered as the compiler numbers them (the n-th
    /// file's lines from n million). `at`: the very characters, when known.
    fn push(
        &mut self,
        n: usize,
        at: Option<(usize, usize)>,
        severity: Severity,
        code: &'static str,
        message: String,
    ) {
        let idx = n / crate::FILE_SPAN;
        let line = n % crate::FILE_SPAN;
        let all = self.sources.get(idx).map(String::as_str).unwrap_or("");
        let (line, column, end_column) = match at {
            Some((c, e)) => (line, c, e),
            None => place(all, line, &message),
        };
        self.diagnostics.push(Diagnostic {
            file: self
                .files
                .get(idx)
                .or(self.files.first())
                .cloned()
                .unwrap_or_default(),
            line,
            column,
            end_column,
            severity,
            code,
            message,
        });
    }
}

// ------------------------------------------------------------------ lints

/// One file as its words, with what the lints ask of them.
struct Src {
    toks: Vec<Token>,
    /// How many braces are open before each word.
    depth: Vec<usize>,
    items: Vec<Item>,
    /// Where each line begins, in bytes.
    starts: Vec<usize>,
    text: String,
}

/// A declaration at the level of the file, from its first word to its last.
struct Item {
    kind: String,
    name: String,
    from: usize,
    to: usize,
}

const ITEMS: [&str; 19] = [
    "workflow", "agent", "type", "enum", "rule", "fn", "tools", "api", "db", "signal", "handlers",
    "task", "test", "eval", "policy", "team", "use", "import", "trial",
];

fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// The names a text could be reading: every word in it.
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

impl Src {
    fn read(text: &str) -> Option<Src> {
        let toks = join_paths(lex(text).ok()?);
        fn ident(t: Option<&Token>) -> Option<&str> {
            match t.map(|t| &t.tok) {
                Some(Tok::Ident(n)) => Some(n.as_str()),
                _ => None,
            }
        }
        let sym =
            |t: Option<&Token>, s: &str| matches!(t.map(|t| &t.tok), Some(Tok::Sym(x)) if *x == s);
        let mut depth = vec![0usize; toks.len()];
        let mut items: Vec<Item> = vec![];
        let (mut d, mut parens) = (0usize, 0usize);
        for i in 0..toks.len() {
            depth[i] = d;
            match &toks[i].tok {
                Tok::Sym("{") => d += 1,
                Tok::Sym("}") => d = d.saturating_sub(1),
                Tok::Sym("(") | Tok::Sym("[") => parens += 1,
                Tok::Sym(")") | Tok::Sym("]") => parens = parens.saturating_sub(1),
                _ => {}
            }
            let Some(word) = ident(toks.get(i)) else {
                continue;
            };
            if depth[i] != 0 || parens != 0 {
                continue;
            }
            let after_value =
                i > 0 && matches!(&toks[i - 1].tok, Tok::Sym(s) if !matches!(*s, "}" | ")" | "]"));
            let opened = matches!(
                ident(toks.get(i.wrapping_sub(1))),
                Some("public" | "private")
            );
            // `match team {`, `for task in`: a value named like a
            // declaration begins none.
            let read_here = matches!(
                ident(toks.get(i.wrapping_sub(1))),
                Some("match" | "if" | "in" | "return" | "yield" | "else" | "for" | "let")
            );
            let (kind, name) = if word == "main"
                && (sym(toks.get(i + 1), "(") || sym(toks.get(i + 1), "{"))
                && !matches!(ident(toks.get(i.wrapping_sub(1))), Some("workflow"))
            {
                ("workflow", "main".to_string())
            } else if ITEMS.contains(&word) && !after_value && !read_here {
                let name = match toks.get(i + 1).map(|t| &t.tok) {
                    Some(Tok::Ident(n)) => n.clone(),
                    Some(Tok::Str(s)) => s.clone(),
                    Some(Tok::Sym("{")) => String::new(),
                    _ => continue,
                };
                (word, name)
            } else {
                continue;
            };
            let from = if opened && i > 0 { i - 1 } else { i };
            if let Some(prev) = items.last_mut() {
                prev.to = from;
            }
            items.push(Item {
                kind: kind.to_string(),
                name,
                from,
                to: toks.len(),
            });
        }
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        Some(Src {
            toks,
            depth,
            items,
            starts,
            text: text.to_string(),
        })
    }

    /// How often a name is written between two words, in the open or
    /// inside a text.
    fn uses(&self, name: &str, from: usize, to: usize) -> usize {
        self.toks[from..to.min(self.toks.len())]
            .iter()
            .map(|t| match &t.tok {
                Tok::Ident(n) => usize::from(last(n) == name),
                Tok::Str(s) => words(s).filter(|w| *w == name).count(),
                _ => 0,
            })
            .sum()
    }

    /// The characters of a word, in its line.
    fn columns(&self, t: &Token) -> (usize, usize) {
        let start = self
            .starts
            .get(t.line.saturating_sub(1))
            .copied()
            .unwrap_or(0);
        let col = self
            .text
            .get(start..t.start)
            .map_or(0, |s| s.chars().count())
            + 1;
        let len = self
            .text
            .get(t.start..t.end)
            .map_or(1, |s| s.chars().count());
        (col, col + len)
    }

    fn item(&self, kinds: &[&str], name: &str) -> Option<&Item> {
        self.items
            .iter()
            .find(|i| kinds.contains(&i.kind.as_str()) && i.name == last(name))
    }
}

/// A declaration of one file, for an editor's outline.
pub struct Symbol {
    /// `workflow`, `task`, `agent`, `type`, `enum`, `rule`, `fn`, `test`, ...
    pub kind: String,
    pub name: String,
    /// The lines it runs from and to, from 1.
    pub line: usize,
    pub end_line: usize,
}

/// What a file declares, from its words alone: it need not compile.
pub fn outline(text: &str) -> Vec<Symbol> {
    let Some(s) = Src::read(text) else {
        return vec![];
    };
    s.items
        .iter()
        .filter(|i| !i.name.is_empty() && !matches!(i.kind.as_str(), "use" | "import"))
        .map(|i| {
            let named = s.toks[i.from..i.to.min(s.toks.len())]
                .iter()
                .find(|t| matches!(&t.tok, Tok::Ident(n) | Tok::Str(n) if n == &i.name));
            let line = named.or(s.toks.get(i.from)).map_or(1, |t| t.line);
            let end_line =
                i.to.checked_sub(1)
                    .and_then(|k| s.toks.get(k))
                    .map_or(line, |t| t.line)
                    .max(line);
            Symbol {
                kind: i.kind.clone(),
                name: i.name.clone(),
                line,
                end_line,
            }
        })
        .collect()
}

/// Where a remark about `message` points in a line: its columns, from 1.
pub fn columns(text: &str, message: &str) -> (usize, usize) {
    span(text, message)
}

/// `c.card`: a value and its fields, as they are written.
fn path_of(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(v) => Some(v.clone()),
        Expr::Field(of, name) => Some(format!("{}.{name}", path_of(of)?)),
        _ => None,
    }
}

/// `c.card.last_chars(4)`: what a part is taken of, and by what: the methods
/// that are there to show less of a text than all of it.
fn cut_from(e: &Expr) -> Option<(String, String)> {
    match e {
        Expr::Call(of, name, _) => match name.as_str() {
            "last_chars" | "first_chars" | "sha256" | "sha384" | "sha512" | "sha1" | "md5" => {
                Some((path_of(of)?, name.clone()))
            }
            _ => cut_from(of),
        },
        Expr::Field(of, _) => cut_from(of),
        _ => None,
    }
}

fn constant(e: &Expr) -> bool {
    match e {
        Expr::Lit(_) => true,
        Expr::Str(parts) => parts.iter().all(|p| matches!(p, Part::Lit(_))),
        Expr::Binary(l, _, r) => constant(l) && constant(r),
        Expr::Not(x) | Expr::Neg(x) => constant(x),
        _ => false,
    }
}

/// A script a page holds. One that is data, not a program, is read by who
/// looks for it.
fn idle_script(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.match_indices("<script").any(|(i, _)| {
        let tag = low[i..].split('>').next().unwrap_or("");
        !tag.contains("json")
    })
}

/// What looks like a key someone pasted: the marks the well-known ones
/// begin with, followed by enough of what a key is made of.
fn secret(s: &str) -> bool {
    const MARKS: [(&str, usize); 10] = [
        ("sk-ant-", 20),
        ("sk-", 24),
        ("ghp_", 30),
        ("github_pat_", 30),
        ("xoxb-", 20),
        ("xoxp-", 20),
        ("hf_", 28),
        ("AKIA", 16),
        ("AIza", 30),
        ("glpat-", 18),
    ];
    if s.contains("-----BEGIN") && s.contains("PRIVATE KEY") {
        return true;
    }
    MARKS.iter().any(|(mark, least)| {
        s.match_indices(mark).any(|(at, _)| {
            let fresh = !s[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
            let body = s[at + mark.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .count();
            fresh && body >= *least
        })
    })
}

/// Whether a key sent to this address stays on this machine or its own
/// network.
fn near(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost"
        || host == "::1"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || (host.starts_with("172.")
            && host
                .split('.')
                .nth(1)
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (16..32).contains(&n)))
        || [
            ".localhost",
            ".local",
            ".internal",
            ".invalid",
            ".test",
            ".example",
        ]
        .iter()
        .any(|end| host.ends_with(end))
        || !host.contains('.')
}

/// A remark before it is placed: the line as the compiler numbers it, the
/// characters when they are known, and what is said.
type Found = (
    usize,
    Option<(usize, usize)>,
    Severity,
    &'static str,
    String,
);

/// What says of itself `Deprecated: ...`, wherever the program still names
/// it: not where it is declared, nor in a test, which plays it as long as it
/// is there.
fn going(f: &ast::File, srcs: &[Option<Src>], files: &[String], out: &mut Vec<Found>) {
    struct Going<'a> {
        kind: &'a str,
        name: &'a str,
        /// The set of a tool.
        set: Option<&'a str>,
        /// The file and the words of its declaration.
        idx: usize,
        own: (usize, usize),
        says: String,
    }
    let mut all: Vec<Going> = vec![];
    for (idx, s) in srcs.iter().enumerate() {
        let Some(s) = s else { continue };
        let lines: Vec<String> = s.text.lines().map(String::from).collect();
        for i in &s.items {
            if i.name.is_empty() || ["test", "use", "import", "policy"].contains(&&*i.kind) {
                continue;
            }
            let doc = crate::doc::doc_above(&lines, s.toks[i.from].line);
            if let Some(says) = doc.and_then(|d| crate::doc::going(&d)) {
                all.push(Going {
                    kind: &i.kind,
                    name: &i.name,
                    set: None,
                    idx,
                    own: (i.from, i.to),
                    says,
                });
            }
        }
    }
    for e in &f.tools {
        let idx = e.line / crate::FILE_SPAN;
        let Some(Some(s)) = srcs.get(idx) else {
            continue;
        };
        let own = s.item(&["tools", "api", "db"], &e.name);
        let own = own.map_or((0, 0), |i| (i.from, i.to));
        for t in e.apis.iter().chain(&e.contracts) {
            if let Some(says) = crate::doc::going(&t.describe) {
                all.push(Going {
                    kind: "tool",
                    name: last(&t.name),
                    set: Some(last(&e.name)),
                    idx,
                    own,
                    says,
                });
            }
        }
    }
    // The name of a file as a module: `tasks` for `tasks.leash`, and for
    // `tasks/main.leash`.
    let module = |idx: usize| {
        let path = std::path::Path::new(files.get(idx).map_or("", String::as_str));
        let of = |p: Option<&std::ffi::OsStr>| p.and_then(|n| n.to_str()).map(String::from);
        match of(path.file_stem()).as_deref() {
            Some("main") => of(path.parent().and_then(|p| p.file_name())),
            other => other.map(String::from),
        }
    };
    for g in &all {
        let home = module(g.idx);
        for (idx, s) in srcs.iter().enumerate() {
            let Some(s) = s else { continue };
            // Its short name says it in its own file; a tool's does in all.
            let here = idx == g.idx || g.set.is_some();
            let mut n = 0;
            for (k, t) in s.toks.iter().enumerate() {
                let Tok::Ident(word) = &t.tok else { continue };
                if last(word) != g.name || idx == g.idx && (g.own.0..g.own.1).contains(&k) {
                    continue;
                }
                let before = k.checked_sub(1).map(|b| &s.toks[b].tok);
                let after = s.toks.get(k + 1).map(|t| &t.tok);
                let named = match before {
                    Some(Tok::Sym("." | "?.")) => {
                        let of = k.checked_sub(2).map(|b| &s.toks[b].tok);
                        matches!((of, g.set), (Some(Tok::Ident(of)), Some(set)) if last(of) == set)
                    }
                    Some(Tok::Ident(w)) => w != "let",
                    _ => true,
                };
                // A type is no field, input or `let`.
                let value = g.name.starts_with(char::is_lowercase);
                let named = named && !(value && matches!(after, Some(Tok::Sym(":" | "="))));
                let mut path = word.rsplit("::").skip(1);
                let its = match path.next() {
                    Some(of) => home.as_deref() == Some(of),
                    None => here,
                };
                let within = |i: &&Item| (i.from..i.to).contains(&k);
                let around = s.items.iter().find(within);
                let played = around.is_some_and(|i| ["test", "eval", "use"].contains(&&*i.kind));
                // A value of the same name, there: `let length = 3`.
                let called = matches!(after, Some(Tok::Sym("(")))
                    || matches!(before, Some(Tok::Ident(w)) if ["run", "call", "by"].contains(&&**w));
                let own = |i: &Item| {
                    value
                        && (i.from..i.to.min(s.toks.len())).any(|j| {
                            let is = |t: Option<&Token>, all: &[&str]| match t.map(|t| &t.tok) {
                                Some(Tok::Sym(x)) => all.contains(x),
                                Some(Tok::Ident(x)) => all.contains(&&**x),
                                _ => false,
                            };
                            matches!(&s.toks[j].tok, Tok::Ident(n) if n == g.name)
                                && (is(s.toks.get(j + 1), &[":"])
                                    || is(s.toks.get(j.wrapping_sub(1)), &["let", "for", "->"]))
                        })
                };
                if !named || !its || played || !called && around.is_some_and(own) {
                    continue;
                }
                let more = match g.says.as_str() {
                    "" => String::new(),
                    says => format!(": {says}"),
                };
                n += 1;
                out.push((
                    idx * crate::FILE_SPAN + t.line,
                    Some(s.columns(t)),
                    Severity::Warning,
                    "deprecated",
                    format!("{} `{}` is on its way out{more}", g.kind, g.name),
                ));
                // One name in hundreds of places is told often enough.
                if n == 50 {
                    break;
                }
            }
        }
    }
}

fn lints(f: &ast::File, report: &mut Report) {
    let srcs: Vec<Option<Src>> = report.sources.iter().map(|s| Src::read(s)).collect();
    let at = |n: usize| (n / crate::FILE_SPAN, n % crate::FILE_SPAN);
    let mut out: Vec<Found> = vec![];
    // A remark at a word of a file.
    let word_at =
        |idx: usize, s: &Src, t: &Token| (idx * crate::FILE_SPAN + t.line, Some(s.columns(t)));

    // Declared, and written nowhere else in the program.
    let everywhere = |name: &str| -> usize {
        srcs.iter()
            .flatten()
            .map(|s| s.uses(last(name), 0, s.toks.len()))
            .sum()
    };
    for (line, why) in &f.looser {
        out.push((
            *line,
            None,
            Severity::Warning,
            "looser-than-schema",
            why.clone(),
        ));
    }
    // A text that is XML or JSON, with the words of a call in it.
    for (t, m) in f.made().filter(|(_, m)| m.header.is_none()) {
        let media = t.media.as_deref().unwrap_or("").to_ascii_lowercase();
        let Some(ast::Expr::Str(parts)) = f.rule(&m.rule).map(|r| &r.body) else {
            continue;
        };
        let begins = match parts.first() {
            Some(ast::Part::Lit(s)) => s.trim_start(),
            _ => "",
        };
        let (what, sign, way, xml) = if media.contains("xml") || begins.starts_with('<') {
            ("XML", "<", ".escape_html", " as xml \"note\"")
        } else if media.contains("json") || begins.starts_with('{') {
            ("JSON", "\"", ".to_json", "")
        } else {
            continue;
        };
        for p in parts {
            let ast::Part::Expr(ast::Expr::Var(n)) = p else {
                continue;
            };
            if (t.inputs.iter()).any(|(i, ty)| i == n && matches!(f.solid(ty), ast::Type::Text)) {
                out.push((
                    m.line,
                    None,
                    Severity::Warning,
                    "text-in-a-body",
                    format!("tool `{}`: `{{{n}}}` goes into {what} as it is, and one that holds `{sign}` changes what is said: `{{{n}{way}}}`, or a body that is a record (`body {{ {n}: {n} }}{xml}`), which writes each value as it must be", t.name),
                ));
            }
        }
    }
    // What a test has an agent call, without an input that the tool needs. The
    // call is refused, as in a run, and the agent of a test goes on with what
    // it was to say next: the test passes, and the tool was never there.
    for t in &f.tests {
        for (n, tool, args) in t.steps.iter().flat_map(|s| match s {
            ast::TestStep::Task(n, attempts, _) => (attempts.iter().flat_map(|a| &a.calls))
                .map(|(tool, args)| (n, tool, args))
                .collect::<Vec<_>>(),
            _ => vec![],
        }) {
            let Some(task) = (crate::memory::tasks(f).into_iter()).find(|t| t.name == *n) else {
                continue;
            };
            let needs: Vec<&String> = match (f.offered_workflow(tool), f.contract(tool)) {
                (Some(w), _) => (w.params.iter())
                    .filter(|p| p.default.is_none() && !matches!(p.ty, ast::Type::Optional(_)))
                    .map(|p| &p.name)
                    .collect(),
                (_, Some(c)) => (c.inputs.iter())
                    .filter(|(_, ty)| !matches!(ty, ast::Type::Optional(_)))
                    .filter(|(i, _)| !c.optional.contains(i) && !c.own.contains(i))
                    .map(|(i, _)| i)
                    .collect(),
                _ => continue,
            };
            // Given by the program, or with the question of a remote agent.
            let given = |i: &String| {
                (task.fixed.iter().filter(|x| x.tool == *tool))
                    .any(|x| x.args.iter().any(|(k, _)| k == i))
                    || crate::questions::asked(f, task)
                        .and_then(Result::ok)
                        .is_some_and(|a| a.tool == *tool && a.choices.as_ref() == Some(i))
            };
            let lacks: Vec<String> = (needs.into_iter())
                .filter(|i| !args.iter().any(|(k, _)| k == *i) && !given(i))
                .map(|i| format!("`{i}`"))
                .collect();
            if !lacks.is_empty() {
                out.push((
                    t.line,
                    None,
                    Severity::Warning,
                    "incomplete-call",
                    format!(
                        "test \"{}\": `{n}` calls `{tool}` without {}: the call is refused, and the test goes on as if it had been made",
                        t.name,
                        lacks.join(" and ")
                    ),
                ));
            }
        }
    }
    let mut declared: Vec<(usize, &str, String)> = vec![];
    for d in &f.fns {
        match &d.method {
            // A method a trait asks for is called through the trait.
            Some(m) if m.by_trait.is_some() => {}
            Some(m) => declared.push((
                d.line,
                &m.name,
                format!("method `{}` of `{}` is never called", m.name, last(&m.of)),
            )),
            None => declared.push((
                d.line,
                &d.name,
                format!("fn `{}` is never called", last(&d.name)),
            )),
        }
    }
    // The rule a `require` is made into is asked by its tool, or its type.
    let required = f.inner_rules();
    for d in f
        .rules
        .iter()
        .filter(|d| !required.contains(d.name.as_str()))
    {
        declared.push((
            d.line,
            &d.name,
            format!("rule `{}` is never asked", last(&d.name)),
        ));
    }
    // A turn of a `session` has a type that the engine writes.
    let made = |d: &crate::ast::TypeDecl| f.sessions.iter().any(|s| s.line == d.line);
    // One that came with another out of a schema is named by that schema.
    let brought = |d: &crate::ast::TypeDecl| {
        d.from.is_some()
            && f.types.iter().any(|t| {
                t.line == d.line && t.name != d.name && last(&d.name).starts_with(last(&t.name))
            })
    };
    for d in (f.types.iter()).filter(|d| d.origin.is_none() && !made(d) && !brought(d)) {
        let what = if d.variants.is_empty() {
            "type"
        } else {
            "enum"
        };
        declared.push((
            d.line,
            &d.name,
            format!("{what} `{}` is never used", last(&d.name)),
        ));
    }
    for d in &f.agents {
        // One a trial tries takes the place of another.
        if f.trials
            .iter()
            .any(|t| t.tries.iter().any(|(n, _)| n == &d.name))
        {
            continue;
        }
        // A program's one agent does the tasks no agent is named for: it
        // is written once and works all the same.
        fn works_in(steps: &[ast::Step], name: &str) -> bool {
            steps.iter().any(|s| match s {
                ast::Step::Workflow(w) => {
                    w.body.agents.iter().any(|r| r.name == name) || works_in(&w.body.steps, name)
                }
                _ => s.blocks().iter().any(|b| works_in(b, name)),
            })
        }
        if f.workflows.iter().any(|w| {
            w.body.agents.iter().any(|r| r.name == d.name) || works_in(&w.body.steps, &d.name)
        }) {
            continue;
        }
        declared.push((
            d.line,
            &d.name,
            format!(
                "agent `{}` is given no task and handed to nobody",
                last(&d.name)
            ),
        ));
    }
    for d in f.workflows.iter().filter(|w| w.from_task) {
        declared.push((
            d.line,
            &d.name,
            format!("task `{}` is never run", last(&d.name)),
        ));
    }
    for (line, name, message) in declared {
        // What the language declares itself (the type of a signal it
        // says, the item of a queue) is not the program's to use: it has
        // no line, or no name written where it would be declared.
        let (idx, row) = at(line);
        if row == 0 || name.contains('.') {
            continue;
        }
        // An enum is used through its shapes as much as by its name.
        let shapes = f
            .type_decl(name)
            .map(|t| {
                t.variants
                    .iter()
                    .filter(|v| everywhere(&v.name) > 1)
                    .count()
            })
            .unwrap_or(0);
        if everywhere(name) <= 1 && shapes == 0 && !last(name).starts_with('_') {
            // The name where it is declared, when the line holds it.
            let cols = srcs.get(idx).and_then(Option::as_ref).and_then(|s| {
                s.toks
                    .iter()
                    .find(|t| {
                        t.line == row && matches!(&t.tok, Tok::Ident(n) if last(n) == last(name))
                    })
                    .map(|t| s.columns(t))
            });
            out.push((line, cols, Severity::Warning, "unused", message));
        }
    }

    going(f, &srcs, &report.files, &mut out);

    let paged = crate::endpoint::routes(f)
        .iter()
        .any(|(_, r)| r.reply == ast::Reply::Html);

    // An input nothing reads, and a `let` nothing reads.
    let in_texts = |name: &str| f.texts.iter().any(|t| words(&t.content).any(|w| w == name));
    let mut inputs = |line: usize,
                      kinds: &[&str],
                      name: &str,
                      what: String,
                      params: &[ast::Param],
                      skip: usize| {
        let (idx, _) = at(line);
        let Some(Some(s)) = srcs.get(idx) else { return };
        let Some(item) = s.item(kinds, name) else {
            return;
        };
        for p in params.iter().skip(skip) {
            if p.name.starts_with('_') || s.uses(&p.name, item.from, item.to) > 1 {
                continue;
            }
            if kinds.contains(&"agent") && in_texts(&p.name) {
                continue;
            }
            let Some(t) = s.toks[item.from..item.to]
                .iter()
                .find(|t| matches!(&t.tok, Tok::Ident(n) if n == &p.name))
            else {
                continue;
            };
            let (n, cols) = word_at(idx, s, t);
            out.push((
                n,
                cols,
                Severity::Warning,
                "unused",
                format!("`{}`, an input of {what}, is never read", p.name),
            ));
        }
    };
    for w in &f.workflows {
        let (kinds, what): (&[&str], _) = if w.from_task {
            (&["task"], format!("task `{}`", last(&w.name)))
        } else {
            (&["workflow"], format!("workflow `{}`", last(&w.name)))
        };
        // A workflow that hears a signal takes it as its first input,
        // read or not.
        let skip = usize::from(!w.body.listens.is_empty());
        // A page for a conversation names it, also to one that answers each
        // message on its own.
        let page = w.body.exposes.iter().any(|e| e.chat || e.ag_ui);
        let read = w.params.iter().skip(skip);
        let read: Vec<ast::Param> = read
            .filter(|p| !page || p.name != "thread")
            .cloned()
            .collect();
        inputs(w.line, kinds, &w.name, what, &read, 0);
    }
    for d in &f.fns {
        inputs(
            d.line,
            &["fn"],
            &d.name,
            format!("fn `{}`", last(&d.name)),
            &d.params,
            0,
        );
    }
    for d in &f.rules {
        inputs(
            d.line,
            &["rule"],
            &d.name,
            format!("rule `{}`", last(&d.name)),
            &d.params,
            0,
        );
    }
    for d in &f.agents {
        inputs(
            d.line,
            &["agent"],
            &d.name,
            format!("agent `{}`", last(&d.name)),
            &d.params,
            d.inherited,
        );
    }
    for (idx, s) in srcs.iter().enumerate() {
        let Some(s) = s else { continue };
        for item in &s.items {
            // `isolated as lost`: the items a loop set aside, and nothing
            // reads them: failures that nobody is shown.
            for i in item.from..item.to.min(s.toks.len()).saturating_sub(2) {
                if let (Tok::Ident(a), Tok::Ident(b), Tok::Ident(name)) =
                    (&s.toks[i].tok, &s.toks[i + 1].tok, &s.toks[i + 2].tok)
                {
                    if a == "isolated"
                        && b == "as"
                        && !name.starts_with('_')
                        && s.uses(name, item.from, item.to) == 1
                    {
                        let (n, cols) = word_at(idx, s, &s.toks[i + 2]);
                        out.push((
                            n,
                            cols,
                            Severity::Warning,
                            "unused",
                            format!("`{name}` lists the items this loop set aside, and nothing reads it: a failure nobody is shown"),
                        ));
                    }
                }
            }
            for i in item.from..item.to.min(s.toks.len()).saturating_sub(2) {
                let (Tok::Ident(kw), Tok::Ident(name)) = (&s.toks[i].tok, &s.toks[i + 1].tok)
                else {
                    continue;
                };
                let binds = matches!(&s.toks[i + 2].tok, Tok::Sym("=") | Tok::Sym(":"));
                if kw != "let" || !binds || s.depth[i] == 0 || name.starts_with('_') {
                    continue;
                }
                if s.uses(name, item.from, item.to) == 1 {
                    let (n, cols) = word_at(idx, s, &s.toks[i + 1]);
                    out.push((
                        n,
                        cols,
                        Severity::Warning,
                        "unused",
                        format!("`{name}` is given a value and never read"),
                    ));
                }
            }
        }
        // A script written in a page: its browser is told to run none but
        // those the route names.
        if paged {
            let idle = |d: &&ast::FnDecl| match &d.body.value {
                Expr::Str(parts) => parts
                    .iter()
                    .any(|p| matches!(p, ast::Part::Lit(t) if idle_script(t))),
                _ => false,
            };
            let brought = f.fns.iter().filter(idle).map(|d| at(d.line));
            let brought: Vec<usize> = brought.filter(|(i, _)| *i == idx).map(|l| l.1).collect();
            for t in &s.toks {
                let here = matches!(&t.tok, Tok::Str(text) if idle_script(text));
                let from =
                    matches!(&t.tok, Tok::Ident(w) if w == "import") && brought.contains(&t.line);
                if here || from {
                    let (n, cols) = word_at(idx, s, t);
                    out.push((
                        n,
                        cols,
                        Severity::Warning,
                        "idle-script",
                        "no script written in a page runs: keep it in a file of its own (`import \"page.js\" as page_js`) and name it in the route, `scripts: [page_js]`".to_string(),
                    ));
                }
            }
        }
        // What looks like a key, written out.
        for t in &s.toks {
            if matches!(&t.tok, Tok::Str(text) if secret(text)) {
                let (n, cols) = word_at(idx, s, t);
                out.push((
                    n,
                    cols,
                    Severity::Warning,
                    "secret",
                    "this looks like a key written in the program: name the variable that holds it (`key: NAME`) and keep the value in the environment or a `.env`".into(),
                ));
            }
        }
    }

    // A condition with no name in it is the same every time.
    fn walk(steps: &[Step], found: &mut Vec<(usize, String)>) {
        let said = |e: &Ensure, line: usize, found: &mut Vec<(usize, String)>| {
            if let Ensure::Expr(x, _, _) | Ensure::Should(x, _, _) = e {
                if constant(x) {
                    let src = match e {
                        Ensure::Expr(_, src, _) => format!("ensure {src}"),
                        other => other.src(),
                    };
                    found.push((
                        line,
                        format!("`{src}` is always the same: it checks nothing"),
                    ));
                }
            }
        };
        for s in steps {
            match s {
                Step::If(i) if !i.src.is_empty() && i.src != "match" && constant(&i.cond) => {
                    found.push((
                        i.line,
                        format!(
                            "`if {}` is always the same: one branch is never played",
                            i.src
                        ),
                    ));
                }
                Step::Repeat(r) if r.unbounded && r.src.trim() == "false" => {
                    found.push((
                        r.line,
                        "`until false` never holds: only a `return`, a `fail` or the policy's `limit rounds` ends this loop".to_string(),
                    ));
                }
                Step::Repeat(r) if constant(&r.until) => {
                    found.push((
                        r.line,
                        format!(
                            "`until {}` is always the same: the rounds change nothing",
                            r.src
                        ),
                    ));
                }
                Step::Ensure(e, line, ..) => said(e, *line, found),
                Step::Task(t) => {
                    for e in &t.ensures {
                        said(e, t.line, found);
                    }
                }
                Step::Workflow(w) => walk(&w.body.steps, found),
                _ => {}
            }
            for block in s.blocks() {
                walk(block, found);
            }
        }
    }
    let mut same = vec![];
    for w in &f.workflows {
        walk(&w.body.steps, &mut same);
    }
    for (line, message) in same {
        // Only what was written: the engine writes an `if` of its own for
        // a task that explores, and that one is not the program's.
        let (idx, row) = at(line);
        let written = message.split('`').nth(1).unwrap_or("");
        let there = report
            .sources
            .get(idx)
            .and_then(|t| t.lines().nth(row.saturating_sub(1)))
            .is_some_and(|text| text.contains(written));
        if there {
            out.push((line, None, Severity::Warning, "constant", message));
        }
    }

    // A task that writes no check at all: whatever text comes back is its
    // result. A run says which texts it took unread; this says it before
    // one is paid for. (What a model that hears, speaks or draws hands in
    // is not a text it could have got beside the point.)
    for w in f.workflows.iter().filter(|w| !w.from_task) {
        let mut all = vec![];
        crate::unchecked::tasks(&w.body.steps, &mut all);
        let around = w.body.agents.first().map(|a| a.name.as_str());
        for t in all {
            let by = t.by.as_ref().map(|r| r.name.as_str()).or(around);
            let draws = by
                .and_then(|n| f.agents.iter().find(|a| last(&a.name) == last(n)))
                .is_some_and(|a| a.does.is_some());
            if draws || !crate::unchecked::bare(t, f) {
                continue;
            }
            out.push((
                t.line,
                None,
                Severity::Warning,
                "unchecked",
                format!(
                    "task `{}` writes no check: whatever comes back as `{}` is its result, right or wrong, and the run goes on (it says so at its end); hold it with an `ensure`, or say `unchecked: ok`",
                    t.name, t.out_name
                ),
            ));
        }
    }

    // A task inside a `repeat` is told what the loop aims for and what the
    // rounds before handed in. Its goal can say so itself (`{rounds}`);
    // where it does not, a reader of the file alone takes round two for
    // round one asked again.
    fn loops<'a>(steps: &'a [ast::Step], out: &mut Vec<&'a ast::Repeat>) {
        for s in steps {
            match s {
                ast::Step::Repeat(r) => {
                    out.push(r);
                    loops(&r.steps, out);
                }
                ast::Step::Workflow(w) => loops(&w.body.steps, out),
                other => {
                    for b in other.blocks() {
                        loops(b, out);
                    }
                }
            }
        }
    }
    for w in f.workflows.iter().filter(|w| !w.from_task) {
        let mut all = vec![];
        loops(&w.body.steps, &mut all);
        for r in all {
            for t in crate::unsaid::told_unsaid(f, r) {
                out.push((
                    t.line,
                    None,
                    Severity::Hint,
                    "unsaid-rounds",
                    format!(
                        "task `{}` is told the rounds of its `repeat` (what the loop aims for, what the rounds before handed in), and no line of it says so: name `{{rounds}}` in its goal to say it there",
                        t.name
                    ),
                ));
            }
        }
    }

    // A call with a time limit, on it or around it, is given up when that is
    // over, done or not: an `undo` below it is not reached then.
    fn cut<'a>(steps: &'a [Step], limit: Option<&'a str>, out: &mut Vec<(usize, &'a str, String)>) {
        for (i, s) in steps.iter().enumerate() {
            if let (Step::Call(c), Some(Step::Undo(u))) = (s, steps.get(i + 1)) {
                // (One written ahead of it is played whatever became of it.)
                let ahead = i > 0 && matches!(steps[i - 1], Step::Undo(_));
                let own = c.within.as_ref().or(c.quiet.as_ref());
                let limit = match (own, limit) {
                    (Some(own), _) => Some(format!("after {}", own.time)),
                    (None, Some(of)) => Some(format!("when the `try within {of}` is over")),
                    (None, None) => None,
                };
                if let (Some(limit), false, false) = (limit, ahead, u.steps.is_empty()) {
                    out.push((c.line, last(&c.tool), limit));
                }
            }
            match s {
                Step::Workflow(w) => cut(&w.body.steps, None, out),
                // What is undone later has no such limit.
                Step::Undo(_) => {}
                Step::Race(r) if r.limit.is_some() => {
                    for b in &r.ways {
                        cut(b, r.limit.as_deref(), out);
                    }
                }
                s => s.blocks().into_iter().for_each(|b| cut(b, limit, out)),
            }
        }
    }
    let mut late = vec![];
    for w in &f.workflows {
        cut(&w.body.steps, None, &mut late);
    }
    for (line, tool, limit) in late {
        out.push((
            line,
            None,
            Severity::Hint,
            "late-undo",
            format!("`{tool}` is given up {limit}, and may have been done all the same: the `undo` below it is not reached then. Written ahead of the call, with a key the program chose (`uuid()`), it is played whatever became of it"),
        ));
    }

    // A call that another branch stops by its name, its `undo` ahead of it:
    // that belongs to the block around the two, and is not played.
    fn alone<'a>(steps: &'a [Step], out: &mut Vec<(usize, &'a str, &'a str)>) {
        // What an `undo` can stand behind: a value made is nothing to undo.
        let does = |s: &&Step| !matches!(s, Step::Let(..) | Step::Made(_) | Step::Say(_));
        for (i, s) in steps.iter().enumerate() {
            s.blocks().into_iter().for_each(|b| alone(b, out));
            let Step::Branches(b) = s else { continue };
            let [Step::Call(c)] = b.list[0].steps.as_slice() else {
                continue;
            };
            let mut above = steps[..i].iter().rev().filter(does);
            let ahead = matches!(above.next(), Some(Step::Undo(_)));
            // (Right after another step, it is that one's.)
            if b.lone && ahead && above.next().is_none() {
                out.push((c.line, last(&c.tool), &c.out_name));
            }
        }
    }
    let mut left = vec![];
    for w in &f.workflows {
        alone(&w.body.steps, &mut left);
    }
    for (line, tool, name) in left {
        out.push((
            line,
            None,
            Severity::Hint,
            "late-undo",
            format!("`stop {name}` ends this call alone, and the `undo` ahead of it belongs to what is around them: it is not played then, and what `{tool}` did stands. Give the two a name, and stop that: `parallel booking {{ undo {{ ... }} call {tool}(...) ... }}`"),
        ));
    }

    // A workflow that came to its end has nothing left to undo, though the
    // race it is in is lost a moment later: an `undo` after the `run` is
    // played in both cases.
    fn undoes(f: &ast::File, name: &str, seen: &mut Vec<String>) -> bool {
        if seen.iter().any(|s| s == name) {
            return false;
        }
        seen.push(name.to_string());
        fn within(f: &ast::File, steps: &[Step], seen: &mut Vec<String>) -> bool {
            steps.iter().any(|s| match s {
                Step::Undo(_) => true,
                Step::Run(r) => !r.background && undoes(f, &r.target, seen),
                s => s.blocks().into_iter().any(|b| within(f, b, seen)),
            })
        }
        let wf = f.workflows.iter().find(|w| w.name == name);
        wf.is_some_and(|w| within(f, &w.body.steps, seen))
    }
    fn given_up<'a>(
        f: &ast::File,
        steps: &'a [Step],
        late: Option<&'static str>,
        out: &mut Vec<(usize, &'a str, &'static str, usize)>,
    ) {
        for s in steps {
            match s {
                Step::Run(r) => {
                    if let (Some(late), false, false) = (late, r.undone, r.background) {
                        if undoes(f, &r.target, &mut vec![]) {
                            out.push((r.line, &r.target, late, r.num));
                        }
                    }
                }
                Step::Workflow(w) => given_up(f, &w.body.steps, None, out),
                Step::Undo(_) => {}
                Step::Race(r) if r.limit.is_none() => {
                    for way in &r.ways {
                        given_up(
                            f,
                            way,
                            Some("another way of the `race` comes in first"),
                            out,
                        );
                    }
                }
                Step::For(l) if l.first.is_some() => {
                    given_up(f, &l.steps, Some("the loop has enough"), out);
                }
                Step::Branches(b) => {
                    for one in &b.list {
                        if !one.stopped {
                            given_up(f, &one.steps, late, out);
                            continue;
                        }
                        // The end of a branch is that of its last step.
                        let ends = ast::ends_with(&one.steps);
                        let mut its = vec![];
                        given_up(f, &one.steps, Some("the branch is stopped"), &mut its);
                        out.extend(its.into_iter().filter(|(.., num)| !ends.contains(num)));
                    }
                }
                s => s
                    .blocks()
                    .into_iter()
                    .for_each(|b| given_up(f, b, late, out)),
            }
        }
    }
    let mut late = vec![];
    for w in &f.workflows {
        given_up(f, &w.body.steps, None, &mut late);
    }
    late.sort();
    late.dedup();
    for (line, name, when, _) in late {
        out.push((
            line,
            None,
            Severity::Hint,
            "run-undo",
            format!("where `{name}` has come to its end before {when}, what it did stands: its own `undo` is for what it had not finished. An `undo` right after this `run` is played in both cases, and its own is not played as well"),
        ));
    }

    // A loop with no `up to` that calls a model, a tool or a person is held
    // by the engine to a thousand rounds and a thousand model turns, unless
    // the program says more. Said once, where the program says nothing of it.
    let said_limit = f.policy.iter().any(|p| {
        matches!(
            p,
            ast::Policy::LimitTurns(..)
                | ast::Policy::LimitTokens(..)
                | ast::Policy::LimitMoney(..)
                | ast::Policy::LimitRun(ast::RunLimit::Rounds, ..)
        )
    });
    if !said_limit {
        // Which of the two it is, its line and its steps.
        type Open<'a> = (bool, usize, Vec<&'a [ast::Step]>);
        fn open<'a>(steps: &'a [ast::Step], out: &mut Vec<Open<'a>>) {
            for s in steps {
                match s {
                    ast::Step::Repeat(r) => {
                        if r.unbounded {
                            out.push((false, r.line, vec![r.steps.as_slice()]));
                        }
                        open(&r.steps, out);
                    }
                    ast::Step::Stages(g) => {
                        if g.most.is_none() && g.circles() {
                            out.push((true, g.line, s.blocks()));
                        }
                        for one in &g.list {
                            open(&one.steps, out);
                        }
                    }
                    ast::Step::Workflow(w) => open(&w.body.steps, out),
                    other => {
                        for b in other.blocks() {
                            open(b, out);
                        }
                    }
                }
            }
        }
        fn spends(steps: &[ast::Step]) -> bool {
            steps.iter().any(|s| match s {
                ast::Step::Task(_)
                | ast::Step::Workflow(_)
                | ast::Step::Run(_)
                | ast::Step::Ask(_)
                | ast::Step::Call(_) => true,
                other => other.blocks().iter().any(|b| spends(b)),
            })
        }
        for w in f.workflows.iter().filter(|w| !w.from_task) {
            let mut all = vec![];
            open(&w.body.steps, &mut all);
            for (stages, line, steps) in all {
                if steps.iter().any(|s| spends(s)) && w.body.budget.is_none() {
                    let (what, n) = match stages {
                        true => ("these `stages` can come back to one another with no `at most`, and call", "at most"),
                        false => ("this `repeat until` has no `up to` and calls", "up to"),
                    };
                    let rounds = if stages { "stages" } else { "rounds" };
                    out.push((
                        line,
                        None,
                        Severity::Hint,
                        "unbounded",
                        format!("{what} a model, a tool or a person: the engine stops it at 1000 {rounds} and 1000 model turns; say what you want with `limit rounds`, `limit turns` or `limit money` in the policy, or `{n}` here"),
                    ));
                }
            }
        }
    }

    // What comes in by a door that is open to anyone, and where it goes.
    for (line, said) in crate::taint::from_anyone(f) {
        out.push((
            line,
            None,
            Severity::Warning,
            "open-input",
            format!("{said}. Mark the input `untrusted`, and the compiler holds it as it holds a web page; or narrow it to a choice type, or say who may call"),
        ));
    }

    // `ends in {card.last_chars(4)}`: the goal says four digits, and the
    // agent reads the whole number beside it.
    for t in crate::memory::tasks(f).into_iter().filter(|t| !t.exact) {
        let said: Vec<&Expr> = (t.goal.iter())
            .filter_map(|p| match p {
                ast::Part::Expr(e) => Some(e),
                ast::Part::Lit(_) => None,
            })
            .collect();
        let whole = |of: &str| said.iter().any(|e| path_of(e).as_deref() == Some(of));
        for e in &said {
            let Some((of, cut)) = cut_from(e).filter(|(of, _)| !whole(of)) else {
                continue;
            };
            let (idx, row) = at(t.line);
            let Some(Some(s)) = srcs.get(idx) else {
                continue;
            };
            let call = format!(".{cut}(");
            let holds = |t: &&Token| {
                t.line >= row && matches!(&t.tok, Tok::Str(raw) if raw.contains(&call))
            };
            let Some(tok) = s.toks.iter().find(holds) else {
                continue;
            };
            let (line, cols) = word_at(idx, s, tok);
            let root = of.split('.').next().unwrap_or(&of);
            let nor = match root == of {
                true => String::new(),
                false => format!(" (and so for whatever else it says of `{root}`)"),
            };
            out.push((
                line,
                cols,
                Severity::Warning,
                "shown-whole",
                format!(
                    "the goal shows a part of `{of}`, and the agent reads all of `{root}` beside it: give the part a name before the task, `let part = {of}.{cut}(...)`, and write `{{part}}` in the goal{nor}"
                ),
            ));
        }
    }

    // A door to the outside: who may come in, and how often.
    for (w, e) in crate::endpoint::all(f) {
        if e.open && e.limit.is_none() {
            out.push((
                e.line,
                None,
                Severity::Warning,
                "open-door",
                format!(
                    "`{}` is open to anyone and has no `limit`: nothing bounds what a caller may have workflow `{}` begin",
                    e.path,
                    last(&w.name)
                ),
            ));
        }
        if crate::endpoint::described(w, e).is_none() {
            out.push((
                e.line,
                None,
                Severity::Hint,
                "undescribed",
                format!(
                    "`{}` does not say what it does: a caller reads `describe` on its card",
                    e.path
                ),
            ));
        }
    }
    for (w, r) in crate::endpoint::routes(f) {
        if r.door.open && r.door.limit.is_none() {
            out.push((
                r.door.line,
                None,
                Severity::Warning,
                "open-door",
                format!(
                    "`{}` is open to anyone and has no `limit`: nothing bounds what a caller may have workflow `{}` begin",
                    r.door.path,
                    last(&w.name)
                ),
            ));
        }
    }
    for a in &f.agents {
        let Some(host) = a
            .url
            .as_deref()
            .and_then(|u| u.strip_prefix("http://"))
            .map(|rest| rest.split(['/', ':']).next().unwrap_or(""))
        else {
            continue;
        };
        if (a.key.is_some() || a.door.is_some()) && !near(host) {
            out.push((
                a.line,
                None,
                Severity::Warning,
                "clear-text",
                format!(
                    "agent `{}` sends its key to `{host}` over plain http: anyone on the way reads it; use https",
                    last(&a.name)
                ),
            ));
        }
    }

    // What no test plays, alone or through a workflow that runs it.
    let roots: Vec<&ast::Workflow> = f.workflows.iter().filter(|w| !w.from_task).collect();
    if f.tests.is_empty() {
        if let Some(w) = roots
            .iter()
            .find(|w| last(&w.name) == "main")
            .or(roots.first())
        {
            out.push((
                w.line,
                None,
                Severity::Hint,
                "untested",
                "this program has no `test`: nothing plays it before a model is paid for".into(),
            ));
        }
    } else {
        // An agent that has a workflow sum up for it plays that, too.
        let sums = |a: &&ast::AgentDecl| crate::condense::of(a).next().is_some();
        let sums = f.agents.iter().filter(sums).map(|a| last(&a.name));
        let names = f.workflows.iter().map(|w| last(&w.name));
        let names: HashSet<&str> = names.chain(sums).collect();
        let mut played: Vec<String> = f
            .tests
            .iter()
            .flat_map(ast::TestDecl::plays)
            .map(|t| last(&t.workflow).to_string())
            .collect();
        let mut i = 0;
        while i < played.len() {
            let name = played[i].clone();
            for s in srcs.iter().flatten() {
                for item in s.items.iter().filter(|it| {
                    matches!(it.kind.as_str(), "workflow" | "task" | "agent") && it.name == name
                }) {
                    for t in &s.toks[item.from..item.to.min(s.toks.len())] {
                        if let Tok::Ident(n) = &t.tok {
                            if names.contains(last(n)) && !played.iter().any(|p| p == last(n)) {
                                played.push(last(n).to_string());
                            }
                        }
                    }
                }
            }
            i += 1;
        }
        for w in roots {
            if !played.iter().any(|p| p == last(&w.name)) {
                out.push((
                    w.line,
                    None,
                    Severity::Hint,
                    "untested",
                    format!("no test plays workflow `{}`", last(&w.name)),
                ));
            }
        }
    }

    for (n, cols, severity, code, message) in out {
        report.push(n, cols, severity, code, message);
    }
}
