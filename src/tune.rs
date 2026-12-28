//! `leash tune`: the words a task is asked with (its `goal`), or those an
//! agent is always given (its `system`), searched against an `eval`.
//!
//! The cases of the eval are parted in two. On one half the text of today is
//! played, then others: the same text with examples taken from runs that were
//! right, and texts another agent writes once it has read what went wrong.
//! The best of them is then played beside the text of today on the half that
//! nobody has looked at. Only one that does better there is proposed, with
//! what was measured, in the log `leash learn` keeps: the owner reads the
//! change, approves it and applies it, as any other. The program is not
//! touched here, and the search stops within what it may spend.

use crate::ast::{AgentDecl, DataLine, DataTo, DataVerb, Door, EvalDecl};
use crate::evaluate::{micros_of, Played};
use crate::lexer::{lex, Tok, CLOSE, OPEN};
use crate::real::Real as _;
use crate::runtime::Outcome;
use crate::Program;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The agent that writes other texts. Without one, only examples are tried.
    pub by: Option<String>,
    /// The title of the eval, when the program has several.
    pub eval: Option<String>,
    /// The most it may spend, in millionths of a currency.
    pub limit: Option<(i64, String)>,
    /// The most runs it may play.
    pub plays: Option<usize>,
    /// How many texts are tried.
    pub tries: usize,
    /// Each case this many times, in place of what the eval says.
    pub times: Option<u32>,
    pub parallel: usize,
    /// Where the journals are: the proposal goes beside them.
    pub runs: PathBuf,
}

/// Fewer cases than this tell nothing once they are parted in two.
const FEWEST: usize = 8;
/// What chance alone would do more often than this is not proposed: a text that
/// did better on four cases and worse on none is (one time in eight), one that
/// did better on four and worse on two is not (two times in three).
const OFTEN: f64 = 0.2;

// ---- the text, where it is written -----------------------------------------

/// Where the text that is searched is written.
#[derive(Debug, Clone)]
struct Place {
    /// `task` or `agent`.
    what: &'static str,
    name: String,
    file: String,
    start: usize,
    end: usize,
    /// As the parser reads it: a value between braces, and stand-ins for the
    /// braces that are braces.
    read: String,
    /// As the program writes it, its quotes included.
    written: String,
}

impl Place {
    fn key(what: &str) -> &'static str {
        match what {
            "task" => "goal",
            _ => "system",
        }
    }
}

type Found = Result<(usize, usize, String), String>;

/// The text of a task or an agent of this name in one file, each time one is
/// declared: or why it is none that can be searched.
fn find_in(src: &str, what: &str, name: &str) -> Vec<Found> {
    let Ok(toks) = lex(src) else {
        return vec![];
    };
    let is =
        |i: usize, w: &str| matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Ident(x)) if x == w);
    let sym =
        |i: usize, w: &str| matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Sym(x)) if *x == w);
    let text = |i: usize| match toks.get(i).map(|t| &t.tok) {
        Some(Tok::Str(s)) => Some((toks[i].start, toks[i].end, s.clone())),
        _ => None,
    };
    let key = Place::key(what);
    let mut out = vec![];
    for i in 0..toks.len() {
        // `let note = task "A welcome note for {name}"`.
        if what == "task" && is(i, "let") && is(i + 1, name) {
            let eq = (i + 2..i + 12).find(|&k| sym(k, "="));
            if let Some(found) = eq.filter(|&k| is(k + 1, "task")).and_then(|k| text(k + 2)) {
                out.push(Ok(found));
            }
            continue;
        }
        if !(is(i, what) && is(i + 1, name)) {
            continue;
        }
        if let Some(found) = text(i + 2) {
            out.push(Ok(found));
            continue;
        }
        // What a test says of a task (`task draft returns ...`) declares none.
        let declares = match what {
            "task" => sym(i + 2, "->") || sym(i + 2, "(") || sym(i + 2, "{"),
            _ => sym(i + 2, "{") || sym(i + 2, "(") || is(i + 2, "from"),
        };
        if !declares {
            continue;
        }
        let (mut round, mut open) = (0i32, i + 2);
        while open < toks.len() && !(round == 0 && sym(open, "{")) {
            round += (sym(open, "(") as i32) - (sym(open, ")") as i32);
            open += 1;
        }
        let (mut depth, mut k, mut found) = (0i32, open, None);
        while k < toks.len() {
            let opens = ["{", "[", "("].iter().any(|s| sym(k, s));
            let closes = ["}", "]", ")"].iter().any(|s| sym(k, s));
            depth += opens as i32 - closes as i32;
            if depth == 0 {
                break;
            }
            if depth == 1 && is(k, key) && sym(k + 1, ":") {
                found = Some(text(k + 2).ok_or_else(|| {
                    format!("the `{key}` of {what} `{name}` is not a text written there: what is searched is the words of a text between quotes")
                }));
                break;
            }
            k += 1;
        }
        out.push(
            found.unwrap_or_else(|| Err(format!("{what} `{name}` writes no `{key}` of its own"))),
        );
    }
    out
}

fn source(file: &str) -> Option<String> {
    crate::overlaid(Path::new(file)).or_else(|| std::fs::read_to_string(file).ok())
}

/// The module a file is, from the root of its program: `care::desk`.
fn module_of(root: &Path, file: &str) -> String {
    let whole = |p: &Path| p.real().unwrap_or_else(|_| p.to_path_buf());
    let file = whole(Path::new(file)).with_extension("");
    let rel = file
        .strip_prefix(whole(root))
        .unwrap_or(&file)
        .to_path_buf();
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    parts.join("::")
}

/// The task, or the agent, of this name: `draft`, `care::desk::draft`.
fn place(program: &Program, said: &str) -> Result<Place, String> {
    let (module, name) = match said.rsplit_once("::") {
        Some((m, n)) => (Some(m), n),
        None => (None, said),
    };
    for what in ["task", "agent"] {
        let mut found = vec![];
        for file in &program.files {
            if module.is_some_and(|m| module_of(&program.root, file) != m) {
                continue;
            }
            let Some(src) = source(file) else { continue };
            for f in find_in(&src, what, name) {
                found.push(f.map(|(start, end, read)| Place {
                    what,
                    name: name.to_string(),
                    file: file.clone(),
                    start,
                    end,
                    read,
                    written: src[start..end].to_string(),
                }));
            }
        }
        match found.len() {
            0 => continue,
            1 => return found.remove(0),
            n => {
                return Err(format!(
                "the program has {n} {what}s named `{name}`: say which by its file (`{}::{name}`)",
                module_of(&program.root, &program.files[0])
            ))
            }
        }
    }
    let tasks = crate::memory::tasks(&program.file);
    let names = (program.file.agents.iter().map(|a| a.name.as_str()))
        .chain(tasks.iter().map(|t| t.name.as_str()));
    Err(format!(
        "no task and no agent `{said}` in this program{}",
        crate::check::near(said, names)
    ))
}

/// The change on one file, when the words are still those it was measured
/// against.
pub(crate) fn replaced(src: &str, what: &str, name: &str, was: &str, now: &str) -> Option<String> {
    let at: Vec<(usize, usize, String)> = find_in(src, what, name)
        .into_iter()
        .flatten()
        .filter(|(s, e, _)| &src[*s..*e] == was)
        .collect();
    let [(s, e, _)] = at.as_slice() else {
        return None;
    };
    Some(format!("{}{now}{}", &src[..*s], &src[*e..]))
}

/// A piece of a text: words, or a value with its braces.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Words(String),
    Value(String),
}

/// The text, piece by piece, as the parser parts it.
fn pieces(read: &str) -> Vec<Piece> {
    let plain = |s: &str| s.replace(OPEN, "{").replace(CLOSE, "}");
    let (mut out, mut words, mut rest) = (vec![], String::new(), read);
    while let Some(i) = rest.find('{') {
        words.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let key = after.trim_start().strip_prefix('"').is_some_and(|k| {
            k.find('"')
                .is_some_and(|e| k[e + 1..].trim_start().starts_with(':'))
        });
        let end = crate::parser::closing(&rest[i..]);
        let brace = after.is_empty() || after.trim_start().starts_with('}') || key;
        let Some(j) = end.filter(|_| !brace) else {
            words.push('{');
            rest = after;
            continue;
        };
        if !words.is_empty() {
            out.push(Piece::Words(plain(&std::mem::take(&mut words))));
        }
        out.push(Piece::Value(rest[i..i + j + 1].to_string()));
        rest = &rest[i + j + 1..];
    }
    words.push_str(rest);
    if !words.is_empty() {
        out.push(Piece::Words(plain(&words)));
    }
    out
}

/// Words that stand next to one another are one piece.
fn joined(pieces: &mut Vec<Piece>) {
    let mut out: Vec<Piece> = vec![];
    for p in pieces.drain(..) {
        match (out.last_mut(), p) {
            (Some(Piece::Words(a)), Piece::Words(b)) => a.push_str(&b),
            (_, p) => out.push(p),
        }
    }
    *pieces = out;
}

/// The text as a person reads it, its values between braces.
fn shown(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|p| match p {
            Piece::Words(w) | Piece::Value(w) => w.as_str(),
        })
        .collect()
}

fn values(pieces: &[Piece]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in pieces {
        if let Piece::Value(v) = p {
            if !out.contains(v) {
                out.push(v.clone());
            }
        }
    }
    out
}

/// What somebody wrote, with the values it must keep: each is there, and no
/// other is named.
fn read_back(text: &str, values: &[String]) -> Result<Vec<Piece>, String> {
    let mut longest: Vec<&String> = values.iter().collect();
    longest.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let text = text.replace("\r\n", "\n");
    let mut rest = text.trim();
    let (mut out, mut words) = (vec![], String::new());
    while let Some(c) = rest.chars().next() {
        if let Some(v) = longest.iter().find(|v| rest.starts_with(v.as_str())) {
            if !words.is_empty() {
                out.push(Piece::Words(std::mem::take(&mut words)));
            }
            out.push(Piece::Value(v.to_string()));
            rest = &rest[v.len()..];
            continue;
        }
        if c == '{' {
            let inside = rest[1..].split('}').next().unwrap_or("");
            let name = !inside.is_empty()
                && rest[1 + inside.len()..].starts_with('}')
                && inside.starts_with(|c: char| c.is_alphabetic() || c == '_')
                && inside
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
            if name {
                return Err(format!("`{{{inside}}}` is no value of the text there is"));
            }
        }
        words.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !words.is_empty() {
        out.push(Piece::Words(words));
    }
    let has = self::values(&out);
    match values.iter().find(|v| !has.contains(v)) {
        Some(v) => Err(format!("it leaves out `{v}`")),
        None => Ok(out),
    }
}

/// The text as a program writes it, between quotes: on one line, or between
/// three quotes with this margin. Read again, it is the same text.
fn literal(pieces: &[Piece], margin: &str) -> Result<String, String> {
    let block = shown(pieces).contains('\n');
    let (mut body, mut read) = (String::new(), String::new());
    for p in pieces {
        match p {
            Piece::Value(v) => {
                body.push_str(v);
                read.push_str(v);
            }
            Piece::Words(w) => {
                for c in w.chars() {
                    match c {
                        '\\' => body.push_str("\\\\"),
                        '"' if !block => body.push_str("\\\""),
                        '{' => body.push_str("\\{"),
                        '}' => body.push_str("\\}"),
                        '\t' => body.push_str("\\t"),
                        '\r' => body.push_str("\\r"),
                        c => body.push(c),
                    }
                    read.push(match c {
                        '{' => OPEN,
                        '}' => CLOSE,
                        c => c,
                    });
                }
            }
        }
    }
    let written = match block {
        false => format!("\"{body}\""),
        true => {
            let body = body.replace("\"\"\"", "\\\"\\\"\\\"");
            let lines: Vec<String> = body
                .split('\n')
                .map(|l| match l.trim().is_empty() {
                    true => String::new(),
                    false => format!("{margin}{}", l.trim_end()),
                })
                .collect();
            format!("\"\"\"\n{}\n{margin}\"\"\"", lines.join("\n"))
        }
    };
    let even = |s: &str| -> String {
        let lines: Vec<&str> = s.split('\n').map(|l| l.trim_end()).collect();
        lines.join("\n")
    };
    match lex(&written).as_deref() {
        Ok([t, ..]) if matches!(&t.tok, Tok::Str(s) if even(s) == even(&read)) => Ok(written),
        _ => Err("it cannot be written between quotes".into()),
    }
}

/// The program with this text in the place of the one it has.
fn with_text(path: &str, place: &Place, written: &str) -> Result<Program, String> {
    let src = source(&place.file).ok_or(format!("{}: it cannot be read", place.file))?;
    let new = format!("{}{written}{}", &src[..place.start], &src[place.end..]);
    let file = Path::new(&place.file);
    let held = crate::overlaid(file);
    crate::overlay(file, Some(new));
    let read = Program::load(path);
    crate::overlay(file, held);
    read.map_err(|e| e.join("; "))
}

// ---- what a run gave ---------------------------------------------------------

/// One time the task was done in a run.
#[derive(Debug, Clone, Default)]
struct Asked {
    goal: String,
    answer: Value,
    /// Why each attempt before the last was refused.
    refused: Vec<String>,
}

fn asked_in(journal: &str, place: &Place) -> Vec<Asked> {
    let text = std::fs::read_to_string(journal).unwrap_or_default();
    let mut out: Vec<(String, Asked)> = vec![];
    for e in text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        let addr = e["addr"].as_str().unwrap_or("").to_string();
        let d = &e["data"];
        let at = out.iter().rposition(|(a, _)| a == &addr);
        match (e["kind"].as_str().unwrap_or(""), at) {
            ("task.started", None) => {
                let step = crate::testing::step_name(e["path"].as_str().unwrap_or(""));
                let mine = match place.what {
                    "task" => step.rsplit("::").next() == Some(&place.name),
                    _ => {
                        let by = d["agent"].as_str().unwrap_or("");
                        by.rsplit("::").next() == Some(&place.name)
                    }
                };
                if mine {
                    let goal = d["goal"].as_str().unwrap_or("").to_string();
                    let new = Asked {
                        goal,
                        ..Default::default()
                    };
                    out.push((addr, new));
                }
            }
            ("task.attempt_failed", Some(i)) => {
                let why = d["reason"].as_str().or(d["error"].as_str()).unwrap_or("");
                out[i].1.refused.push(why.to_string());
            }
            ("task.done", Some(i)) => out[i].1.answer = d["output"].clone(),
            _ => {}
        }
    }
    out.into_iter().map(|(_, a)| a).collect()
}

/// A run, and what was seen of the task in it.
#[derive(Debug, Clone)]
struct Run {
    played: Played,
    asked: Vec<Asked>,
}

impl Run {
    fn share(&self) -> f64 {
        let held = self.played.scores.iter().filter(|m| m.held).count();
        held as f64 / self.played.scores.len().max(1) as f64
    }
    fn right(&self) -> bool {
        self.played.state == "done" && self.played.scores.iter().all(|m| m.held)
    }
    fn refused(&self) -> usize {
        self.asked.iter().map(|a| a.refused.len()).sum()
    }
    /// Which case, and which time.
    fn job(&self) -> (usize, u32) {
        (self.played.case, self.played.time)
    }
}

/// How good runs are, together: the scores that held, then how few answers
/// were refused on the way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Worth {
    scores: f64,
    refused: usize,
}

/// What two texts gave on the runs both were played on: a text is not played
/// on the cases it shows the answer of.
fn side_by(a: &[Run], b: &[Run]) -> (Worth, Worth) {
    let of = |runs: &[Run], also: &[Run]| {
        Worth::of(
            runs.iter()
                .filter(|r| also.iter().any(|o| o.job() == r.job())),
        )
    };
    (of(a, b), of(b, a))
}

impl Worth {
    fn and(self, more: Worth) -> Worth {
        Worth {
            scores: self.scores + more.scores,
            refused: self.refused + more.refused,
        }
    }
    fn of<'a>(runs: impl IntoIterator<Item = &'a Run>) -> Worth {
        let mut w = Worth {
            scores: 0.0,
            refused: 0,
        };
        for r in runs {
            w.scores += r.share();
            w.refused += r.refused();
        }
        w
    }
    fn beats(&self, other: &Worth) -> bool {
        let by = self.scores - other.scores;
        by > 1e-9 || (by.abs() <= 1e-9 && self.refused < other.refused)
    }
}

// ---- what it may spend --------------------------------------------------------

#[derive(Debug, Default)]
struct Purse {
    limit: Option<(i64, String)>,
    most: Option<usize>,
    /// Runs kept for the comparison at the end.
    held_back: usize,
    runs: usize,
    in_runs: i64,
    dearest: i64,
    spent: BTreeMap<String, i64>,
    turns: usize,
}

impl Purse {
    fn mean(&self) -> i64 {
        self.in_runs / self.runs.max(1) as i64
    }

    /// Whether so many more runs fit, with those kept for the end.
    fn fits(&self, n: usize) -> bool {
        if self
            .most
            .is_some_and(|m| self.runs + n + self.held_back > m)
        {
            return false;
        }
        let Some((limit, cur)) = &self.limit else {
            return true;
        };
        let spent = self.spent.get(cur).copied().unwrap_or(0);
        spent + self.dearest * n as i64 + self.mean() * self.held_back as i64 <= *limit
    }

    fn take(&mut self, cost: &Value, run: bool) -> Result<(), String> {
        let mut here = 0;
        for (cur, v) in cost["money"].as_object().into_iter().flatten() {
            let n = v.as_str().map_or(0, micros_of);
            *self.spent.entry(cur.clone()).or_default() += n;
            here += n;
            if let Some((_, c)) = self.limit.as_ref().filter(|(_, c)| c != cur && n > 0) {
                return Err(format!("the limit is in {c}, and an agent's `price` is in {cur}: say it in one currency, or hold the search with `--plays N`"));
            }
        }
        if run {
            self.runs += 1;
            self.in_runs += here;
            self.dearest = self.dearest.max(here);
            let read = cost["input_tokens"].as_u64().unwrap_or(0);
            if let Some((_, cur)) = self.limit.as_ref().filter(|_| here == 0 && read > 0) {
                return Err(format!("nothing a run costs is counted in {cur} (its agents say no `price`): hold the search with `--plays N` in place of `--limit`"));
            }
        } else {
            self.turns += 1;
        }
        Ok(())
    }

    fn json(&self) -> Value {
        let money: Map<String, Value> = self
            .spent
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(c, n)| (c.clone(), json!(amount(*n))))
            .collect();
        Value::Object(money)
    }
}

fn amount(micros: i64) -> String {
    format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000)
}

// ---- other texts ---------------------------------------------------------------

/// A text that was tried, and how it did on the cases it learned from.
struct Tried {
    by: String,
    why: String,
    pieces: Vec<Piece>,
    /// The text without the examples put before it.
    bare: Vec<Piece>,
    written: String,
    program: Option<Program>,
    runs: Vec<Run>,
    /// Why it was not played, or not to the end.
    left: String,
}

fn cut(s: &str, n: usize) -> String {
    crate::steps::cut(s, n)
}

/// What each value was in this goal, in the order they stand: read back from
/// between the words around them. None when the words do not tell.
fn values_in(goal: &str, pieces: &[Piece]) -> Option<Vec<(String, String)>> {
    let (mut out, mut rest) = (vec![], goal);
    let mut waiting: Option<&String> = None;
    for p in pieces {
        match p {
            Piece::Value(v) => {
                // Two values with nothing between them.
                if waiting.replace(v).is_some() {
                    return None;
                }
            }
            Piece::Words(w) => {
                let at = rest.find(w.as_str())?;
                match waiting.take() {
                    Some(v) => out.push((v.clone(), rest[..at].to_string())),
                    None if at != 0 => return None,
                    None => {}
                }
                rest = &rest[at + w.len()..];
            }
        }
    }
    if let Some(v) = waiting {
        out.push((v.clone(), rest.to_string()));
    }
    Some(out)
}

/// What a case asks of the task and what is right to answer, where that is
/// known: the values its text was given, the answer, and whether the runs so
/// far got it wrong.
struct Example {
    line: String,
    answer: String,
    missed: bool,
}

/// `result == case.kind`: the answer a case holds, when a score says so.
fn said_right<'v>(ev: &EvalDecl, case: &'v Value) -> Option<&'v Value> {
    ev.scores.iter().find_map(|s| {
        let (a, b) = s.src.split_once("==")?;
        let path = match (a.trim(), b.trim()) {
            ("result", p) | (p, "result") => p.strip_prefix("case.")?,
            _ => return None,
        };
        path.split('.').try_fold(case, |v, part| v.get(part))
    })
}

/// Does the text hold this case: something written that no other case has?
fn shows(text: &str, cases: &[Value], case: usize) -> bool {
    fn written<'v>(v: &'v Value, out: &mut Vec<&'v str>) {
        match v {
            Value::String(s) => out.push(s),
            Value::Array(l) => l.iter().for_each(|v| written(v, out)),
            Value::Object(m) => m.values().for_each(|v| written(v, out)),
            _ => {}
        }
    }
    let (mut its, mut others) = (vec![], vec![]);
    for (i, c) in cases.iter().enumerate() {
        written(c, if i == case { &mut its } else { &mut others });
    }
    its.iter().any(|v| {
        let quoted = json!(v).to_string();
        let bare = &quoted[1..quoted.len() - 1];
        !others.contains(v)
            && (text.contains(&quoted)
                || v.len() >= 12 && (text.contains(v) || text.contains(bare)))
    })
}

/// The values, as an example or a mistake shows them.
fn given(vals: &[(String, String)]) -> String {
    match vals {
        [(_, v)] => json!(v).to_string(),
        many => many
            .iter()
            .map(|(k, v)| format!("{}: {}", &k[1..k.len() - 1], json!(v)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The examples there are, from the runs with the text there is: what was
/// asked and answered where the run was right at the first try; and where the
/// result of the run is the answer of the task, as in every run, what the case
/// says is right, for those that were not.
fn examples_of(ev: &EvalDecl, cases: &[Value], runs: &[Run], base: &[Piece]) -> Vec<Example> {
    let same = runs
        .iter()
        .filter(|r| r.played.state == "done")
        .all(|r| matches!(r.asked.as_slice(), [a] if a.answer == r.played.result));
    let mut out: Vec<Example> = vec![];
    for r in runs {
        let known = said_right(ev, &cases[r.played.case]).filter(|_| same);
        for a in &r.asked {
            let answer = match known {
                Some(v) => v,
                None if r.right() && r.refused() == 0 => &a.answer,
                None => continue,
            };
            let vals = values_in(&a.goal, base).unwrap_or_default();
            let answer = answer.to_string();
            let long = |v: &String| v.len() > 600;
            if vals.is_empty()
                || answer == "null"
                || long(&answer)
                || vals.iter().any(|(_, v)| long(v))
            {
                continue;
            }
            let line = format!("- {} -> {answer}", given(&vals));
            if !out.iter().any(|e| e.line == line) {
                out.push(Example {
                    line,
                    answer,
                    missed: !r.right(),
                });
            }
        }
    }
    out
}

/// The text there is, with so many of these examples: of as many kinds of
/// answer as there are, those the runs got wrong first, then the shortest.
fn with_examples(now: &[Piece], all: &[Example], n: usize) -> Option<Vec<Piece>> {
    let mut kinds: BTreeMap<&str, Vec<&Example>> = BTreeMap::new();
    for e in all {
        kinds.entry(&e.answer).or_default().push(e);
    }
    // One answer alone, shown again and again, is all a small model then says.
    if kinds.len() < 2 {
        return None;
    }
    for of_kind in kinds.values_mut() {
        of_kind.sort_by_key(|e| (e.missed, std::cmp::Reverse(e.line.len())));
    }
    let mut lines: Vec<&str> = vec![];
    while lines.len() < n {
        let had = lines.len();
        for of_kind in kinds.values_mut() {
            if lines.len() < n {
                lines.extend(of_kind.pop().map(|e| e.line.as_str()));
            }
        }
        if lines.len() == had {
            return None;
        }
    }
    // Before the text, not after: what follows a value may be taken for a part
    // of it, and words that are the same in every run are read from the
    // provider's cache when nothing that changes stands before them.
    let mut out = vec![Piece::Words(format!(
        "Examples of this task, each with the right answer:\n{}\n\n",
        lines.join("\n")
    ))];
    out.extend(now.iter().cloned());
    joined(&mut out);
    Some(out)
}

/// The program that asks for another text: in Leash, so that what is handed in
/// is checked, asked for again and put on record as in any other.
const WRITER: &str = r#"
use roles { owner }
type Wording { mistake: Text, instructions: Text }
agent coach { provider: openai  model: "-"  url: "http://127.0.0.1:1/v1" }
workflow another(now: Text, kept: List<Text>, about: Text) -> Wording {
  agent: coach
  task write -> found: Wording {
    goal: """
      {about}

      Hand in two things. `mistake`: one sentence on what the model keeps getting wrong. `instructions`: the whole new text, several sentences long, unlike all of those tried.
      """
    ensure found.instructions.words >= 5 else "`instructions` is the whole text the model reads before each case: not an answer to one, nor a value alone"
    ensure kept.all(k => found.instructions.contains(k)) else "`instructions` keeps every value in its braces, written exactly so: {kept}"
    ensure found.instructions.trim != now.trim else "another text than the one there is"
    on fail { retry 3  notify owner "no other text was found" }
  }
  return found
}
"#;

/// That program, with the agent the owner named in the place of its own: its
/// model and its settings, held to what the policy keeps from it.
fn writer(program: &Program, agent: &AgentDecl) -> Result<Program, String> {
    let mut w = Program::parse(WRITER).map_err(|e| e.join("; "))?;
    let own_file = std::sync::Arc::make_mut(&mut w.file);
    let kinds = |ks: Vec<String>, verb| DataLine {
        verb,
        kinds: ks,
        to: DataTo::Model(Door::All),
        agent: None,
        line: 0,
    };
    let file = &program.file;
    let masked = crate::data_policy::masked(file, &agent.name);
    let denied = crate::data_policy::denied_to_model(file, agent);
    let masked: Vec<String> = masked.iter().map(|k| k.word().to_string()).collect();
    let denied: Vec<String> = denied.iter().map(|k| k.word().to_string()).collect();
    if !masked.is_empty() {
        own_file.data_lines.push(kinds(masked, DataVerb::Mask));
    }
    if !denied.is_empty() {
        own_file.data_lines.push(kinds(denied, DataVerb::Deny));
    }
    for e in &file.egress {
        if e.agent.is_none() || crate::policy_scope::covers(file, &e.agent, &agent.name) {
            own_file.egress.push(crate::ast::EgressLine {
                agent: None,
                ..e.clone()
            });
        }
    }
    let own = &mut own_file.agents[0];
    *own = AgentDecl {
        name: own.name.clone(),
        on_fail: None,
        own_house: Default::default(),
        house: Default::default(),
        rule_sets: vec![],
        skills: vec![],
        choices: None,
        ..agent.clone()
    };
    Ok(w)
}

/// What the owner's agent is told: the text there is, what went wrong with
/// the best so far, and how each text tried did.
fn about(
    program: &Program,
    place: &Place,
    ev: &EvalDecl,
    cases: &[Value],
    tried: &[Tried],
    best: usize,
) -> String {
    let mut s = String::from(match place.what {
        "task" => "A program asks a language model to do one task, many times, each time with other values. You write the text it is asked with.",
        _ => "A program gives a language model a standing instruction, the same for all it does. You write that instruction.",
    });
    let b = &tried[best];
    s.push_str(&format!(
        "\n\nThe best text so far, between the lines:\n---\n{}\n---\n",
        shown(&b.pieces)
    ));
    let kept = values(&b.pieces);
    if !kept.is_empty() {
        s.push_str(&format!(
            "The program puts a value in the place of each of {}: your text has every one of them, with its braces, written exactly so, and no other.\n",
            kept.join(", ")
        ));
    }
    let tasks = crate::memory::tasks(&program.file);
    let task = tasks
        .iter()
        .find(|t| place.what == "task" && t.name == place.name);
    let checks: Vec<String> = task
        .into_iter()
        .flat_map(|t| t.ensures.iter().map(|e| e.src()))
        .collect();
    if !checks.is_empty() {
        s.push_str("\nThe model is told these checks apart from the text, so the text does not repeat them:\n");
        for c in checks.iter().take(12) {
            s.push_str(&format!("- {}\n", cut(c, 200)));
        }
    }
    let wrong: Vec<&Run> = b
        .runs
        .iter()
        .filter(|r| !r.right() || r.refused() > 0)
        .collect();
    s.push_str(&format!(
        "\nWith it, {} of {} runs went wrong or needed another try:\n",
        wrong.len(),
        b.runs.len()
    ));
    for (i, r) in wrong.iter().take(6).enumerate() {
        let a = r.asked.last().cloned().unwrap_or_default();
        // The values alone: the text around them is above, and a small model
        // shown a question answers it.
        let asked = match values_in(&a.goal, &b.pieces).filter(|v| !v.is_empty()) {
            Some(vals) => format!("given {}", given(&vals)),
            None => format!("asked: {}", a.goal),
        };
        s.push_str(&format!("{}. {}\n", i + 1, cut(&asked, 1200)));
        if !a.answer.is_null() {
            s.push_str(&format!(
                "   answered: {}\n",
                cut(&a.answer.to_string(), 500)
            ));
        }
        for why in a.refused.iter().take(2) {
            s.push_str(&format!("   refused first: {}\n", cut(why, 300)));
        }
        for (score, mark) in ev.scores.iter().zip(&r.played.scores) {
            if !mark.held {
                let why = crate::evaluate::why(mark);
                let known = read_of_case(&score.src, &cases[r.played.case]);
                s.push_str(&format!(
                    "   not right: \"{}\" ({}{})",
                    score.name, score.src, known
                ));
                if !why.is_empty() {
                    s.push_str(&format!(": {}", cut(&why, 200)));
                }
                s.push('\n');
            }
        }
        if !r.played.reason.is_empty() {
            s.push_str(&format!("   it ended: {}\n", cut(&r.played.reason, 300)));
        }
    }
    s.push_str("\nTexts tried so far, and how many runs were right with each:\n");
    for t in tried {
        let how = match (t.runs.len(), t.left.is_empty()) {
            (0, _) => t.left.clone(),
            (n, whole) => format!(
                "{} of {n} right{}",
                t.runs.iter().filter(|r| r.right()).count(),
                if whole {
                    ""
                } else {
                    ", then let go: no better"
                }
            ),
        };
        s.push_str(&format!("- [{how}] {}\n", cut(&shown(&t.pieces), 700)));
    }
    s.push_str("\nNow write the next text. It is not an answer to one of the cases above: it is what the model will read before each of them");
    s.push_str(&match kept.is_empty() {
        true => String::new(),
        false => format!(", with {} where the values go", kept.join(" and ")),
    });
    s.push_str(". Tell the model what it keeps getting wrong and how to know the right answer: say what each answer is for. Be exact and brief, give rules that hold for values not seen here, and do not copy the ones above.");
    s
}

/// `, where case.kind is "refund"`: what a score read of its case.
fn read_of_case(src: &str, case: &Value) -> String {
    let mut out: Vec<String> = vec![];
    let word = |c: char| c.is_alphanumeric() || c == '_';
    for (i, _) in src.match_indices("case.") {
        if src[..i].ends_with(word) {
            continue;
        }
        let path: String = src[i + 5..]
            .chars()
            .take_while(|c| word(*c) || *c == '.')
            .collect();
        let (mut v, mut said) = (case, String::from("case"));
        for part in path.split('.') {
            let Some(next) = v.get(part) else { break };
            said.push_str(&format!(".{part}"));
            v = next;
        }
        let said = format!("{said} is {}", cut(&v.to_string(), 200));
        if !out.contains(&said) {
            out.push(said);
        }
    }
    match out.is_empty() {
        true => String::new(),
        false => format!(", where {}", out.join(" and ")),
    }
}

// ---- the search ------------------------------------------------------------------

struct Search<'a> {
    ev: &'a EvalDecl,
    cases: Vec<Value>,
    place: Place,
    dir: PathBuf,
    shared: crate::Shared,
    purse: Purse,
    parallel: usize,
}

impl Search<'_> {
    /// Plays these cases with this program, some at a time; stops when what
    /// is left could not make it beat `best`, or when nothing more may be
    /// spent. Says whether it got to the end.
    fn play(
        &mut self,
        p: &Program,
        to: &str,
        jobs: &[Job],
        best: Option<&[Run]>,
    ) -> Result<(Vec<Run>, &'static str), String> {
        let dir = self.dir.join(to);
        crate::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let opts = crate::evaluate::Options {
            parallel: self.parallel,
            ..Default::default()
        };
        let mut runs: Vec<Run> = vec![];
        for some in jobs.chunks(self.parallel) {
            if !self.purse.fits(some.len()) {
                return Ok((runs, "spent"));
            }
            let played = crate::evaluate::side_by_side(
                p,
                self.ev,
                None,
                &self.shared,
                &opts,
                &dir,
                &self.cases,
                some,
            );
            for one in played {
                self.purse.take(&one.spent(), true)?;
                let asked = asked_in(&one.journal, &self.place);
                runs.push(Run { played: one, asked });
            }
            let left = &jobs[runs.len()..];
            if let Some(best) = best.filter(|_| !left.is_empty()) {
                let both = left.iter().filter(|j| best.iter().any(|r| r.job() == **j));
                let (mut at_most, there) = side_by(&runs, best);
                at_most.scores += both.count() as f64;
                // Of the best, what these runs and those to come are held to.
                let to_come = best.iter().filter(|r| left.contains(&r.job()));
                if !at_most.beats(&there.and(Worth::of(to_come))) {
                    return Ok((runs, "no better"));
                }
            }
        }
        runs.sort_by_key(|r| (r.played.case, r.played.time));
        Ok((runs, ""))
    }
}

/// Which cases are learned from and which are held back, by what they hold:
/// the same ones each time, however the file is ordered. Every right answer
/// the cases name is in both by the same share: a half with more of the kind a
/// model says when it does not know would be the easier one.
fn parted(ev: &EvalDecl, cases: &[Value]) -> (Vec<usize>, Vec<usize>) {
    use sha2::{Digest, Sha256};
    let mut at: Vec<(String, Vec<u8>, usize)> = (cases.iter().enumerate())
        .map(|(i, c)| {
            let right = said_right(ev, c).map(Value::to_string).unwrap_or_default();
            let by = Sha256::digest(format!("{}\0{c}", ev.name)).to_vec();
            (right, by, i)
        })
        .collect();
    at.sort();
    let every_other = |from: usize| at.iter().skip(from).step_by(2).map(|(_, _, i)| *i);
    let mut learn: Vec<usize> = every_other(0).collect();
    let mut held: Vec<usize> = every_other(1).collect();
    learn.sort();
    held.sort();
    (learn, held)
}

/// A case of the eval, and which time it is played.
type Job = (usize, u32);

/// How often two that are the same would differ on as many cases this way or
/// more: the sign test, both ways.
fn chance(better: usize, worse: usize) -> f64 {
    let n = better + worse;
    let mut ways = 1.0f64;
    let mut sum = 0.0;
    for k in 0..=n {
        if k >= better.max(worse) {
            sum += ways;
        }
        ways = ways * (n - k) as f64 / (k + 1) as f64;
    }
    (2.0 * sum / 2f64.powi(n as i32)).min(1.0)
}

fn choose_eval<'a>(program: &'a Program, said: Option<&String>) -> Result<&'a EvalDecl, String> {
    let evals = &program.file.evals;
    let alone: Vec<&EvalDecl> = evals.iter().filter(|e| e.against.is_none()).collect();
    if let Some(title) = said {
        let e = evals.iter().find(|e| &e.name == title);
        let e = e.ok_or(format!("no eval \"{title}\""))?;
        if e.against.is_some() {
            return Err(format!("eval \"{title}\" sets agents side by side (`against`): a text is searched for one of them, on an eval without it"));
        }
        return Ok(e);
    }
    match alone.as_slice() {
        [one] => Ok(one),
        [] => Err("this program has no `eval` of one agent: a text is searched against cases whose right answer is known (`eval \"title\" { cases ... run ... score ... }`)".into()),
        many => {
            let names: Vec<String> = many.iter().map(|e| format!("\"{}\"", e.name)).collect();
            Err(format!("say on which eval with `--eval`: {}", names.join(", ")))
        }
    }
}

fn summary(runs: &[Run]) -> Value {
    let n = runs.len().max(1) as f64;
    let w = Worth::of(runs);
    let micros: i64 = runs
        .iter()
        .filter_map(|r| r.played.cost["money"].as_object())
        .flat_map(|m| m.values().map(|v| v.as_str().map_or(0, micros_of)))
        .sum();
    let tokens = |k: &str| -> u64 {
        runs.iter()
            .map(|r| r.played.cost[k].as_u64().unwrap_or(0))
            .sum()
    };
    json!({
        "right": runs.iter().filter(|r| r.right()).count(),
        "of": runs.len(),
        "scores": (w.scores / n * 1000.0).round() / 10.0,
        "refused": w.refused,
        "money_a_run": if micros > 0 { json!(amount(micros / n as i64)) } else { Value::Null },
        "tokens_a_run": (tokens("input_tokens") + tokens("output_tokens")) / n as u64,
    })
}

/// Searches, and says what was found: a report as JSON. A text that did
/// better on the cases held back is written to the log of proposals.
pub fn run(
    program: &Program,
    path: &str,
    target: &str,
    o: &Options,
    say: &dyn Fn(&str),
) -> Result<Value, String> {
    let place = place(program, target)?;
    let base = pieces(&place.read);
    let ev = choose_eval(program, o.eval.as_ref())?;
    let slug: String = target
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = program.root.join(".leash").join("tune").join(slug);
    // (Kept beside the folder of the runs, which each search begins anew.)
    let shared = crate::Shared::new();
    let cases = crate::evaluate::cases(program, ev, &shared, &dir.with_extension("cases"))?;
    if cases.len() < FEWEST {
        return Err(format!(
            "eval \"{}\" has {} case(s): half are learned from and half held back to judge by, and under {FEWEST} neither says anything",
            ev.name,
            cases.len()
        ));
    }
    let coach = match &o.by {
        None => None,
        Some(n) => {
            let names = program.file.agents.iter().map(|a| a.name.as_str());
            let a = program.file.agent(n).ok_or_else(|| {
                format!(
                    "`--by {n}`: the program has no agent of that name{}",
                    crate::check::near(n, names)
                )
            })?;
            if a.does.is_some_and(|k| k != crate::catalogue::Kind::Text)
                || a.provider == "remote"
                || !a.params.is_empty()
            {
                return Err(format!("`--by {n}`: another text is written by an agent whose model answers in words, and that takes no inputs"));
            }
            Some(writer(program, a)?)
        }
    };
    if coach.is_none() && place.what == "agent" {
        return Err(format!("`--by AGENT`: which agent writes other texts for `{target}` (examples are tried for a task's `goal` alone)"));
    }
    let (learn, held) = parted(ev, &cases);
    let times = o.times.unwrap_or(ev.times).max(1);
    let jobs = |of: &[usize]| -> Vec<Job> {
        (0..times)
            .flat_map(|t| of.iter().map(move |c| (*c, t)))
            .collect()
    };
    let (learn, held) = (jobs(&learn), jobs(&held));
    let least = 2 * learn.len() + 2 * held.len();
    if o.limit.is_none() && o.plays.is_none() {
        return Err(format!(
            "say how much it may spend: `--limit \"2.00 USD\"`, or `--plays N` runs. Each text is played on {} run(s), and the best on {} more beside the one there is: {least} at least",
            learn.len(),
            held.len()
        ));
    }
    if let Some(n) = o.plays.filter(|n| *n < least) {
        return Err(format!(
            "`--plays {n}` is too few: {} run(s) to learn from, for the text there is and for one other, and {} held back for each: {least} at least",
            learn.len(),
            held.len()
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Search {
        ev,
        cases,
        place: place.clone(),
        dir,
        shared,
        purse: Purse {
            limit: o.limit.clone(),
            most: o.plays,
            held_back: 2 * held.len(),
            ..Default::default()
        },
        parallel: o.parallel.max(1),
    };
    let found = search(
        program,
        path,
        &base,
        coach.as_ref(),
        o,
        (&learn, &held),
        &mut s,
        say,
    );
    s.shared.stop();
    found
}

#[allow(clippy::too_many_arguments)]
fn search(
    program: &Program,
    path: &str,
    base: &[Piece],
    coach: Option<&Program>,
    o: &Options,
    (learn, held): (&[Job], &[Job]),
    s: &mut Search,
    say: &dyn Fn(&str),
) -> Result<Value, String> {
    let place = s.place.clone();
    let key = Place::key(place.what);
    say(&format!(
        "the `{key}` of {} `{}`, on eval \"{}\": {} run(s) to learn from, {} held back",
        place.what,
        place.name,
        s.ev.name,
        learn.len(),
        held.len()
    ));
    let (runs, end) = s.play(program, "0", learn, None)?;
    if end == "spent" {
        return Err(format!("the limit is reached before the {} run(s) with the text there is: one costs {} at most", learn.len(), amount(s.purse.dearest)));
    }
    if runs.iter().all(|r| r.asked.is_empty()) {
        return Err(format!(
            "eval \"{}\" never comes to {} `{}`: there is nothing to learn from",
            s.ev.name, place.what, place.name
        ));
    }
    let mut tried = vec![Tried {
        by: "as it is".into(),
        why: String::new(),
        pieces: base.to_vec(),
        bare: base.to_vec(),
        written: place.written.clone(),
        program: None,
        runs,
        left: String::new(),
    }];
    say(&line_of(&tried[0], learn.len()));
    let margin = {
        let src = source(&place.file).unwrap_or_default();
        let from = src[..place.start].rfind('\n').map_or(0, |i| i + 1);
        let own: String = src[from..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        format!("{own}  ")
    };
    let (mut best, mut in_vain, mut n) = (0usize, 0, 0);
    let known = match place.what {
        "task" => examples_of(s.ev, &s.cases, &tried[0].runs, base),
        _ => vec![],
    };
    // As many as show each kind of answer once, and twice.
    let kinds: std::collections::BTreeSet<&str> = known.iter().map(|e| e.answer.as_str()).collect();
    let once = kinds.len().clamp(3, 6);
    // At least as many cases are left to measure it by.
    let few = learn
        .iter()
        .map(|(c, _)| c)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        / 2;
    let mut examples: Vec<usize> = [2 * once, once].into_iter().filter(|k| *k <= few).collect();
    let mut stopped = "";
    let perfect = |t: &Tried| t.runs.iter().all(|r| r.right() && r.refused() == 0);
    while n < o.tries {
        if perfect(&tried[best]) {
            break;
        }
        if !s.purse.fits(s.parallel.min(learn.len())) {
            stopped = "it has spent what it may";
            break;
        }
        // The next text: examples first, which no model is asked for.
        let next = loop {
            let Some(k) = examples.pop() else { break None };
            if let Some(p) = with_examples(&tried[best].bare, &known, k) {
                break Some((
                    format!("{k} examples"),
                    "right answers to learn from".to_string(),
                    Ok(p),
                ));
            }
        };
        let (by, why, text) = match (next, coach) {
            (Some(t), _) => t,
            (None, None) => break,
            (None, Some(c)) => {
                let by = o.by.clone().unwrap_or_default();
                let told = about(program, &place, s.ev, &s.cases, &tried, best);
                let journal = s.dir.join(format!("asked-{}.jsonl", n + 1));
                match ask(c, s, &tried[best].pieces, base, &told, &journal)? {
                    Ok((text, why)) => (by, why, read_back(&text, &values(base))),
                    Err(m) => (by, String::new(), Err(m)),
                }
            }
        };
        n += 1;
        let mut t = Tried {
            by,
            why,
            pieces: vec![],
            bare: vec![],
            written: String::new(),
            program: None,
            runs: vec![],
            left: String::new(),
        };
        let made = text.and_then(|p| {
            if tried.iter().any(|t| t.pieces == p) {
                return Err("a text already tried".to_string());
            }
            let written = literal(&p, &margin)?;
            t.bare = match t.by.ends_with(" examples") {
                true => tried[best].bare.clone(),
                false => p.clone(),
            };
            t.pieces = p;
            t.written = written;
            with_text(path, &place, &t.written)
        });
        let mut on = learn.len();
        match made {
            Err(m) => {
                t.left = format!("not played: {}", cut(&m, 300));
                in_vain += 1;
            }
            Ok(p) => {
                in_vain = 0;
                // Those the best got wrong come first: a text that does not
                // mend them is let go of early.
                let mut order = learn.to_vec();
                let of = |j: &Job| {
                    let r = tried[best].runs.iter().find(|r| r.job() == *j);
                    r.map_or((i64::MAX, 0), |r| {
                        ((r.share() * 1000.0) as i64, -(r.refused() as i64))
                    })
                };
                // A case whose answer it holds says nothing of a text.
                let text = shown(&t.pieces);
                order.retain(|(c, _)| !shows(&text, &s.cases, *c));
                order.sort_by_key(of);
                on = order.len();
                let (runs, end) = s.play(&p, &n.to_string(), &order, Some(&tried[best].runs))?;
                t.runs = runs;
                t.left = match on {
                    0 => "not played: it holds the answer of every case".to_string(),
                    _ => end.to_string(),
                };
                t.program = Some(p);
            }
        }
        say(&line_of(&t, on));
        let whole = t.left.is_empty();
        let (its, there) = side_by(&t.runs, &tried[best].runs);
        let ahead = whole && its.beats(&there);
        let spent = t.left == "spent";
        tried.push(t);
        if ahead {
            best = tried.len() - 1;
            // Other words, with the examples: they were tried with the old.
            if !tried[best].by.ends_with(" examples") && examples.is_empty() && once <= few {
                examples.push(once);
            }
        }
        if spent {
            stopped = "it has spent what it may";
            break;
        }
        if in_vain == 3 {
            stopped = "three texts in a row could not be played";
            break;
        }
    }
    let mut report = json!({
        "what": place.what,
        "name": place.name,
        "eval": s.ev.name,
        "learned_from": learn.len(),
        "held_back": held.len(),
        "texts": tried.iter().map(|t| json!({
            "by": t.by,
            "why": t.why,
            "text": shown(&t.pieces),
            "went": summary(&t.runs),
            "left": t.left,
        })).collect::<Vec<_>>(),
        "best": best,
        "stopped": stopped,
        "proposal": null,
    });
    let none = if perfect(&tried[0]) {
        Some("every run was right at the first try with the text there is: these cases have nothing to teach".to_string())
    } else if best == 0 {
        Some("no text tried did better on the cases it learned from".to_string())
    } else {
        None
    };
    if none.is_none() {
        s.purse.held_back = 0;
        say("on the runs held back, beside the text there is:");
        let (was, _) = s.play(program, "0-held", held, None)?;
        let p = tried[best].program.as_ref().unwrap_or(program);
        let (now, _) = s.play(p, &format!("{best}-held"), held, None)?;
        compare(&mut report, program, o, &place, &tried[best], &was, &now)?;
    } else {
        report["none"] = json!(none);
    }
    report["runs"] = json!(s.purse.runs);
    report["asked"] = json!(s.purse.turns);
    report["cost"] = s.purse.json();
    Ok(report)
}

/// The best text beside the one there is, on what neither was chosen by; and
/// the proposal, when it did better.
fn compare(
    report: &mut Value,
    program: &Program,
    o: &Options,
    place: &Place,
    best: &Tried,
    was: &[Run],
    now: &[Run],
) -> Result<(), String> {
    let cases: std::collections::BTreeSet<usize> = now.iter().map(|r| r.played.case).collect();
    let (mut better, mut worse, mut same) = (0, 0, 0);
    for c in cases {
        let of = |runs: &[Run]| Worth::of(runs.iter().filter(|r| r.played.case == c));
        let (a, b) = (of(was), of(now));
        match (b.beats(&a), a.beats(&b)) {
            (true, _) => better += 1,
            (_, true) => worse += 1,
            _ => same += 1,
        }
    }
    let p = chance(better, worse);
    report["compared"] = json!({
        "as_it_is": summary(was),
        "best": summary(now),
        "better": better,
        "worse": worse,
        "same": same,
        "chance": p,
    });
    if was.len() != now.len() {
        report["none"] = json!("the limit was reached before the two were played on the same runs");
        return Ok(());
    }
    if better <= worse || Worth::of(was).scores > Worth::of(now).scores + 1e-9 {
        report["none"] = json!("on the runs held back it did no better than the text there is: what it gained on the others was theirs alone");
        return Ok(());
    }
    if p > OFTEN {
        report["none"] = json!(format!(
            "on the runs held back it did better on {better} case(s) and worse on {worse}, and {}: an eval of more cases would tell (its text is in the report, `--format json`)",
            by_chance(p)
        ));
        return Ok(());
    }
    let (a, b) = (&report["compared"]["as_it_is"], &report["compared"]["best"]);
    let because = format!(
        "{} `{}` asked with other words ({}): on {} runs of eval \"{}\" that no text was chosen by, {} were right with them and {} with the words there are; answers refused on the way: {} and {}. Better on {better} case(s), worse on {worse}, the same on {same}: {}.",
        place.what,
        place.name,
        best.by,
        now.len(),
        report["eval"].as_str().unwrap_or(""),
        b["right"],
        a["right"],
        b["refused"],
        a["refused"],
        by_chance(p),
    );
    let proposal = crate::learn::wording(
        place.what,
        &place.name,
        &best.written,
        &place.written,
        because,
        now.len(),
    );
    // Said to be right before it is proposed: the change, as it will be made.
    crate::learn::patch_text(program, &proposal)?;
    let new = crate::learn::record_one(&proposal, &o.runs, &program.plan)?;
    report["proposal"] = json!(proposal.id);
    report["new"] = json!(new);
    report["line"] = json!(best.written);
    Ok(())
}

fn by_chance(p: f64) -> String {
    match p {
        p if p > 0.5 => "chance alone would as soon do it".into(),
        p => format!(
            "chance alone would do as much 1 time in {}{}",
            (1.0 / p).round(),
            if p > 0.05 {
                ", so more cases would tell better"
            } else {
                ""
            }
        ),
    }
}

/// Asks the owner's agent for one more text. The outer error ends the search;
/// the inner one is a text that was not found.
#[allow(clippy::type_complexity)]
fn ask(
    coach: &Program,
    s: &mut Search,
    now: &[Piece],
    base: &[Piece],
    told: &str,
    journal: &Path,
) -> Result<Result<(String, String), String>, String> {
    crate::private::create_dir_all(&s.dir).map_err(|e| format!("{}: {e}", s.dir.display()))?;
    let at = journal.to_string_lossy().to_string();
    let inputs = json!({"now": shown(now), "kept": values(base), "about": told});
    let r = crate::Engine::live_sharing(coach, &s.shared)
        .keep_version(false)
        .journal(&at)
        .run(Some("another"), &inputs, &json!({}), "owner")?;
    let cost = crate::status(&at)
        .map(|st| st["cost"].clone())
        .unwrap_or(Value::Null);
    s.purse.take(&cost, false)?;
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    Ok(match r.outcome {
        Outcome::Done(v) => Ok((text(&v, "instructions"), text(&v, "mistake"))),
        Outcome::Failed(m) => Err(m),
        _ => Err("no text was handed in".into()),
    })
}

fn line_of(t: &Tried, of: usize) -> String {
    let words = cut(&shown(&t.pieces).replace('\n', " "), 60);
    let how = match t.runs.len() {
        0 => t.left.clone(),
        n => {
            let right = t.runs.iter().filter(|r| r.right()).count();
            let refused: usize = t.runs.iter().map(Run::refused).sum();
            let end = match t.left.as_str() {
                "no better" => format!(", let go of after {n} of {of}: it could do no better"),
                "spent" => format!(", stopped after {n} of {of}: it has spent what it may"),
                _ => String::new(),
            };
            format!("{right}/{n} right, {refused} answer(s) refused{end}")
        }
    };
    format!(
        "  {:<12} {how}{}",
        t.by,
        if t.by == "as it is" || words.is_empty() {
            String::new()
        } else {
            format!("\n{:15}{words}", "")
        }
    )
}

/// The report, for a person. What each text did was said as it was played.
pub fn text(r: &Value, path: &str) -> String {
    let mut s = String::new();
    let c = &r["compared"];
    if !c.is_null() {
        for (name, a) in [("as it is", &c["as_it_is"]), ("the best", &c["best"])] {
            s.push_str(&format!(
                "  {name:<12} {}/{} right, {} answer(s) refused, {} tokens a run{}\n",
                a["right"],
                a["of"],
                a["refused"],
                a["tokens_a_run"],
                a["money_a_run"]
                    .as_str()
                    .map(|m| format!(", {m} a run"))
                    .unwrap_or_default(),
            ));
        }
        s.push_str(&format!(
            "  better on {} case(s), worse on {}, the same on {}: {}\n",
            c["better"],
            c["worse"],
            c["same"],
            by_chance(c["chance"].as_f64().unwrap_or(1.0))
        ));
    }
    if let Some(why) = r["none"].as_str() {
        s.push_str(&format!("nothing to propose: {why}\n"));
    }
    if let Some(why) = r["stopped"].as_str().filter(|w| !w.is_empty()) {
        s.push_str(&format!("the search stopped: {why}\n"));
    }
    let money: Vec<String> = r["cost"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(cur, v)| format!("{} {cur}", v.as_str().unwrap_or("")))
        .collect();
    s.push_str(&format!(
        "{} run(s) played, {} text(s) asked for{}\n",
        r["runs"],
        r["asked"],
        if money.is_empty() {
            String::new()
        } else {
            format!(", {} in all", money.join(" and "))
        }
    ));
    if let Some(id) = r["proposal"].as_str() {
        s.push_str(&format!(
            "proposal {id}: `leash learn {path} show {id}`, then `approve {id}`, then `apply {id}`. Nothing is changed until then.\n"
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_file(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                every_file(&p, out);
            } else if p.extension().is_some_and(|x| x == "leash" || x == "md") {
                out.push(p);
            }
        }
    }

    /// Every goal and every `system` of the examples and the book, taken to
    /// pieces and written again, is the text it was.
    #[test]
    fn a_text_written_again_is_the_same_text() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![];
        every_file(&root.join("examples"), &mut files);
        every_file(&root.join("docs/src"), &mut files);
        let mut n = 0;
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            let blocks: Vec<&str> = match f.extension().is_some_and(|x| x == "md") {
                false => vec![&text],
                true => (text.split("```leash").skip(1))
                    .filter_map(|b| b.split_once('\n')?.1.split("\n```").next())
                    .collect(),
            };
            for src in blocks {
                let Ok(toks) = lex(src) else { continue };
                for w in toks.windows(2) {
                    let (Tok::Ident(what), Tok::Ident(name)) = (&w[0].tok, &w[1].tok) else {
                        continue;
                    };
                    if what != "task" && what != "agent" {
                        continue;
                    }
                    for (_, _, read) in find_in(src, what, name).into_iter().flatten() {
                        let p = pieces(&read);
                        let again = literal(&p, "      ")
                            .unwrap_or_else(|e| panic!("{}: {name}: {e}: {read}", f.display()));
                        let Some(Tok::Str(s)) = lex(&again).unwrap().first().map(|t| t.tok.clone())
                        else {
                            panic!("{again}");
                        };
                        assert_eq!(
                            shown(&pieces(&s)).trim(),
                            shown(&p).replace(" \n", "\n").trim(),
                            "{}",
                            f.display()
                        );
                        assert_eq!(values(&pieces(&s)), values(&p));
                        // What an agent hands back, read again, is that too.
                        let back = read_back(&shown(&p), &values(&p));
                        assert_eq!(
                            back.as_ref().map(|b| values(b).len()),
                            Ok(values(&p).len()),
                            "{read}"
                        );
                        n += 1;
                    }
                }
            }
        }
        assert!(n > 400, "{n}");
    }

    #[test]
    fn a_text_is_found_where_it_is_written() {
        let of = |src: &str, what: &str, name: &str| -> Vec<Result<String, String>> {
            find_in(src, what, name)
                .into_iter()
                .map(|f| f.map(|(_, _, t)| t))
                .collect()
        };
        let src = r#"
task draft(a: Text) -> x: Text { by: writer  goal: "one {a}"  on fail { notify owner "goal: no" } }
workflow w() -> Text {
  let note = task "two"
  x: Text = task inner { ensure x.len > 0  goal: """
    three
    """ }
  task said "four" -> y: Text { }
  task from_file -> z: Text { goal: brief(a) }
  return x
}
test "t" { task draft returns "goal"  expect done }
agent a from b { system: "five" }
agent c { model: "m" }
"#;
        assert_eq!(of(src, "task", "draft"), [Ok("one {a}".to_string())]);
        assert_eq!(of(src, "task", "note"), [Ok("two".to_string())]);
        assert_eq!(of(src, "task", "inner"), [Ok("three".to_string())]);
        assert_eq!(of(src, "task", "said"), [Ok("four".to_string())]);
        assert!(of(src, "task", "from_file")[0]
            .as_ref()
            .unwrap_err()
            .contains("not a text written there"));
        assert_eq!(of(src, "agent", "a"), [Ok("five".to_string())]);
        assert!(of(src, "agent", "c")[0]
            .as_ref()
            .unwrap_err()
            .contains("writes no `system`"));
    }

    #[test]
    fn values_are_read_back_from_a_goal() {
        let p = pieces("Order {o.id} of {who}: {body}");
        let v = values_in("Order 7 of Ana: hi: there", &p).unwrap();
        let v: Vec<&str> = v.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(v, ["7", "Ana", "hi: there"]);
        assert_eq!(values_in("Another", &p), None);
        assert_eq!(values_in("ab", &pieces("{a}{b}")), None);
    }

    /// Both halves hold as many of each right answer, give or take one, and
    /// the order of the file is nothing to them.
    #[test]
    fn the_two_halves_are_alike() {
        let of = |score: &str| {
            let p = Program::parse(&format!(
                "use roles {{ owner }}\nworkflow w(m: Text) -> Text {{ return m }}\neval \"e\" {{ cases [{{ m: \"a\", k: \"b\" }}]  run w(m: case.m) as owner  score \"s\": {score} }}"
            ));
            p.map_err(|e| e.join("\n")).unwrap()
        };
        let kinds = [
            "x", "x", "x", "x", "x", "x", "y", "y", "y", "z", "z", "z", "z",
        ];
        let mut cases: Vec<Value> = (kinds.iter().enumerate())
            .map(|(i, k)| json!({"m": format!("message {i}"), "k": k}))
            .collect();
        for score in [
            "result == case.k",
            "case.k == result",
            "case.k == result.trim",
        ] {
            let p = of(score);
            let ev = &p.file.evals[0];
            let told = |cases: &[Value], half: &[usize]| {
                let mut v: Vec<String> = half.iter().map(|i| cases[*i].to_string()).collect();
                v.sort();
                v
            };
            let (learn, held) = parted(ev, &cases);
            assert_eq!((learn.len(), held.len()), (7, 6));
            for (k, n) in [("x", 3), ("y", 1), ("z", 2)] {
                let here = learn.iter().filter(|i| cases[**i]["k"] == k).count();
                assert!(
                    score.ends_with("trim") || here == n || here == n + 1,
                    "{k}: {here}"
                );
            }
            let before = told(&cases, &learn);
            cases.reverse();
            assert_eq!(told(&cases, &parted(ev, &cases).0), before);
        }
    }

    #[test]
    fn a_text_shows_the_cases_it_was_made_of() {
        let case = |m: &str, k: &str| json!({"m": m, "k": k});
        let cases = [
            case("It says \"no\" twice.", "bill"),
            case("lamp", "bill"),
            case("Where is my lamp?", "parcel"),
        ];
        let of =
            |text: &str| -> Vec<usize> { (0..3).filter(|i| shows(text, &cases, *i)).collect() };
        assert_eq!(
            of("Sort it: a \"bill\" or a parcel, for a lamp too. {m}"),
            Vec::<usize>::new()
        );
        assert_eq!(of(&with(&["It says \"no\" twice."])), [0]);
        assert_eq!(of("such as: It says \"no\" twice."), [0]);
        assert_eq!(of(&with(&["lamp"])), [1]);
        assert_eq!(of(&with(&["lamp", "Where is my lamp?"])), [1, 2]);
        fn with(shown: &[&str]) -> String {
            let one = |m: &&str| format!("- {} -> \"bill\"\n", json!(m));
            shown.iter().map(one).collect()
        }
    }

    #[test]
    fn chance_is_the_sign_test() {
        assert_eq!(chance(0, 0), 1.0);
        assert_eq!(chance(3, 3), 1.0);
        assert!((chance(6, 0) - 0.03125).abs() < 1e-9);
        assert!((chance(5, 1) - 0.21875).abs() < 1e-9);
        assert_eq!(chance(1, 5), chance(5, 1));
        assert_eq!(
            by_chance(chance(12, 0)),
            "chance alone would do as much 1 time in 2048"
        );
    }

    #[test]
    fn the_program_that_asks_for_another_text_is_right() {
        Program::parse(WRITER).map_err(|e| e.join("\n")).unwrap();
    }
}
