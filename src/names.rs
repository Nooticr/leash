//! Where a name is written, and writing another in its place: what an
//! editor asks for as "find references" and "rename".
//!
//! A name is found the way the compiler finds it. The pass that gives each
//! name of a module its full path says, of every token, which declaration
//! it stands for and which names its item binds for itself; the places of
//! a name are the tokens that pass says are the same thing. A rename is
//! then tried before it is given: the program is read again with the new
//! name written in, and a rename that would leave it refused is refused.

use crate::analyze::{self, Report, Severity};
use crate::ast::{Step, Type};
use crate::expr::type_name;
use crate::lexer::Tok;
use crate::parser::{Seen, Stretch};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The methods of the language itself: no program's to rename.
const OWN_METHODS: [&str; 15] = [
    "all",
    "any",
    "at",
    "contains",
    "count",
    "starts_with",
    "ends_with",
    "filter",
    "map",
    "join",
    "or",
    "replace",
    "skip",
    "split",
    "take",
];

/// Words that say something to the language wherever they stand: no name
/// is one of them. (A word that says something in one place only, such as
/// `to`, is tried like any other: the program read again says whether it
/// can be a name where it would be written.)
const TAKEN: [&str; 69] = [
    "workflow", "task", "agent", "type", "enum", "fn", "rule", "tools", "api", "handlers",
    "signal", "policy", "team", "test", "use", "import", "public", "private", "let", "run", "call",
    "ask", "say", "wait", "fail", "ensure", "return", "yield", "if", "else", "match", "for", "in",
    "parallel", "repeat", "until", "start", "await", "spawn", "emit", "post", "expose", "access",
    "on", "notify", "retry", "abort", "escalate", "goal", "by", "check", "judge", "none", "true",
    "false", "Text", "Int", "Bool", "Url", "List", "Approval", "trait", "impl", "self", "Self",
    "result", "main", "not", "and",
];

/// A stretch of one line of a file: where a name is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub file: String,
    /// The line, from 0, and the columns in an editor's units (UTF-16).
    pub line: usize,
    pub from: usize,
    pub to: usize,
    /// The same place in bytes of the file's text.
    pub start: usize,
    pub end: usize,
    /// The name is declared or bound here, not only used.
    pub declares: bool,
}

/// One change of a rename: what is written at a place from now on.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub at: Spot,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Symbol {
    /// A declaration of the program, by its full path.
    Decl(String),
    /// A name an item binds for itself: an input, a result, a `let`. `of`
    /// is the declaration whose input it is, when others give it by name.
    Local {
        file: usize,
        stretch: usize,
        scope: (usize, usize),
        name: String,
        of: Option<String>,
    },
    /// A part of a shape of an enum (`Sent(to: Text)`), given by name.
    Given { of: String, name: String },
    /// A method, for every type that has one of that name.
    Method(String),
    /// A field of a declared type.
    Field(String, String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Short {
    No,
    /// `Lead { name }`, where the local is the one renamed: `name: new`.
    Local,
    /// The same, where the field is: `new: name`.
    Field,
}

#[derive(Debug, Clone)]
struct Place {
    file: usize,
    start: usize,
    end: usize,
    declares: bool,
    short: Short,
}

/// An item of the program: its file, and its place among that file's
/// items (with which of its methods, in an `impl` or a `trait`).
type Item = (usize, (usize, usize));

/// Where a token of a file stands in its item.
#[derive(Debug, Clone, Copy)]
struct At {
    /// The item, and which of its methods when it is an `impl` or a `trait`.
    scope: (usize, usize),
    /// Before the item's body: among its inputs and what it gives.
    header: bool,
    parens: i32,
    /// The bracket the token is directly inside of.
    open: Option<usize>,
}

fn word(toks: &[Seen], i: usize) -> Option<&str> {
    match toks.get(i).map(|t| &t.tok.tok) {
        Some(Tok::Ident(w)) => Some(w.as_str()),
        _ => None,
    }
}

fn is(toks: &[Seen], i: usize, s: &str) -> bool {
    matches!(toks.get(i).map(|t| &t.tok.tok), Some(Tok::Sym(x)) if *x == s)
}

fn before(toks: &[Seen], i: usize, s: &str) -> bool {
    i > 0 && is(toks, i - 1, s)
}

fn after_dot(toks: &[Seen], i: usize) -> bool {
    before(toks, i, ".") || before(toks, i, "?.")
}

/// The bracket each token is directly inside of.
fn openers(toks: &[Seen]) -> Vec<Option<usize>> {
    let mut out = Vec::with_capacity(toks.len());
    let mut stack: Vec<usize> = vec![];
    for (i, t) in toks.iter().enumerate() {
        if matches!(t.tok.tok, Tok::Sym(")" | "}" | "]")) {
            stack.pop();
        }
        out.push(stack.last().copied());
        if matches!(t.tok.tok, Tok::Sym("(" | "{" | "[")) {
            stack.push(i);
        }
    }
    out
}

fn layout(toks: &[Seen]) -> Vec<At> {
    let open = openers(toks);
    let mut out = Vec::with_capacity(toks.len());
    let (mut depth, mut parens) = (0i32, 0i32);
    let mut block = usize::MAX;
    let (mut sub, mut methods, mut header) = (0usize, false, true);
    for (i, t) in toks.iter().enumerate() {
        if t.block != block {
            block = t.block;
            sub = 0;
            header = true;
            parens = 0;
            let mut k = i;
            while matches!(word(toks, k), Some("public" | "private")) {
                k += 1;
            }
            methods = matches!(word(toks, k), Some("impl" | "trait"));
        }
        if methods && depth == 1 && word(toks, i) == Some("fn") {
            sub += 1;
            header = true;
            parens = 0;
        }
        let base = if methods && sub > 0 { 1 } else { 0 };
        if is(toks, i, ")") {
            parens -= 1;
        } else if is(toks, i, "}") {
            depth -= 1;
        }
        out.push(At {
            scope: (block, sub),
            header,
            parens,
            open: open[i],
        });
        if is(toks, i, "(") {
            parens += 1;
        } else if is(toks, i, "{") {
            if depth == base {
                header = false;
            }
            depth += 1;
        } else if is(toks, i, "=") && parens == 0 && depth == base {
            header = false;
        }
    }
    out
}

/// `note: Text = task draft { ... }`: a result named before its step, with
/// its type between the name and the `=` on the same line.
fn typed_result(toks: &[Seen], i: usize) -> bool {
    if !is(toks, i + 1, ":") {
        return false;
    }
    let line = toks[i].tok.line;
    let mut k = i + 2;
    let mut any = false;
    while let Some(t) = toks.get(k) {
        if t.tok.line != line {
            return false;
        }
        match &t.tok.tok {
            Tok::Sym("=") => return any,
            Tok::Ident(w) if w.chars().next().is_some_and(|c| c.is_uppercase()) => any = true,
            Tok::Sym("<" | ">" | "," | "(" | ")" | "?" | "[" | "]") => {}
            _ => return false,
        }
        k += 1;
    }
    false
}

/// `Lead { name }`: a field given the value of the same name, written once.
fn shorthand(toks: &[Seen], at: &[At], i: usize, decls: &dyn Fn(&Seen) -> bool) -> bool {
    let Some(o) = at[i].open else {
        return false;
    };
    if !is(toks, o, "{") || is(toks, i + 1, ":") || o == 0 {
        return false;
    }
    if !builds(toks, o, decls) {
        return false;
    }
    !matches!(
        toks[i - 1].tok.tok,
        Tok::Sym(
            ":" | "..."
                | "."
                | "?."
                | "("
                | "["
                | "+"
                | "-"
                | "*"
                | "/"
                | "%"
                | "!"
                | "=="
                | "!="
                | ">"
                | "<"
                | ">="
                | "<="
                | "&&"
                | "||"
                | "??"
                | "="
                | "=>"
        )
    )
}

/// Whether the brace at `o` begins a value written without the name of a
/// type (`{ title: "Why" }`): it stands where a value is awaited. A brace
/// after a name or a `)` opens a body, and its keys are settings.
fn literal(toks: &[Seen], o: usize) -> bool {
    if o == 0 || !is(toks, o, "{") {
        return false;
    }
    match &toks[o - 1].tok.tok {
        Tok::Sym(s) => matches!(
            *s,
            ":" | "=" | "(" | "[" | "," | "==" | "!=" | "??" | "=>" | "+"
        ),
        Tok::Ident(w) => matches!(
            w.as_str(),
            "returns" | "return" | "yield" | "with" | "provide" | "given"
        ),
        _ => false,
    }
}

/// Whether the text at `i` stands where a shape is said by its name:
/// `is: "Sent"` in a value, `x.is == "Sent"` in a condition.
fn said_as_shape(toks: &[Seen], i: usize) -> bool {
    let key = i >= 2 && is(toks, i - 1, ":") && word(toks, i - 2) == Some("is");
    let asked = i >= 3
        && (is(toks, i - 1, "==") || is(toks, i - 1, "!="))
        && word(toks, i - 2) == Some("is")
        && after_dot(toks, i - 2);
    key || asked
}

/// The name a bracket follows: `draft(`, `Lead {`, `Page<Lead> {`.
fn head(toks: &[Seen], o: usize) -> Option<usize> {
    if o == 0 {
        return None;
    }
    let mut k = o - 1;
    if is(toks, o, "{") && is(toks, k, ">") {
        let mut d = 0i32;
        loop {
            if is(toks, k, ">") {
                d += 1;
            } else if is(toks, k, "<") {
                d -= 1;
                if d == 0 {
                    break;
                }
            }
            if k == 0 {
                return None;
            }
            k -= 1;
        }
        if k == 0 {
            return None;
        }
        k -= 1;
    }
    word(toks, k).map(|_| k)
}

/// Whether the brace at `o` builds a value of a declared type (`Lead {
/// name: "Ana" }`). After a type that a header ends with, it opens a body
/// (`-> outline: Section {`, `impl Section {`), and its keys are settings.
fn builds(toks: &[Seen], o: usize, decls: &dyn Fn(&Seen) -> bool) -> bool {
    let Some(h) = head(toks, o).filter(|h| decls(&toks[*h])) else {
        return false;
    };
    if h == 0 {
        return true;
    }
    let said = match &toks[h - 1].tok.tok {
        Tok::Ident(w) => matches!(
            w.as_str(),
            "impl"
                | "for"
                | "type"
                | "enum"
                | "trait"
                | "agent"
                | "workflow"
                | "task"
                | "tools"
                | "api"
                | "handlers"
                | "signal"
                | "rule"
                | "fn"
                | "test"
        ),
        Tok::Sym("->") => true,
        Tok::Sym(":") => h >= 3 && is(toks, h - 3, "->"),
        _ => false,
    };
    !said
}

/// Whether the brace at `o` is the one a type declares its fields in.
fn declares_fields(toks: &[Seen], o: usize) -> bool {
    head(toks, o).is_some_and(|h| h > 0 && toks[h].declares && word(toks, h - 1) == Some("type"))
}

/// The names written in a path, each with where it stands in the text.
fn segments(src: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut from = None;
    for (k, c) in src[start..end].char_indices() {
        let part = c.is_alphanumeric() || c == '_';
        match (part, from) {
            (true, None) => from = Some(start + k),
            (false, Some(f)) => {
                out.push((f, start + k));
                from = None;
            }
            _ => {}
        }
    }
    if let Some(f) = from {
        out.push((f, end));
    }
    out
}

fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn module(name: &str) -> &str {
    name.rsplit_once("::").map(|(m, _)| m).unwrap_or("")
}

/// A program read for its names.
struct Names {
    program: String,
    report: Report,
    traces: Vec<Vec<Stretch>>,
    declared: HashSet<String>,
    shapes: HashSet<String>,
    methods: HashSet<String>,
    at: Vec<Vec<At>>,
    reads: Vec<crate::types::Read>,
    loose: HashMap<(usize, usize), String>,
    /// Inside a test, the item whose values a token reads by their names:
    /// the workflow of the task being scripted, or the one that is run.
    /// `None` when a test's token has no such item that can be told.
    played: HashMap<(usize, usize), Option<Item>>,
}

impl Names {
    fn of(file: &Path) -> Names {
        let program = program_of(file).to_string_lossy().to_string();
        let ((report, reads), traces) =
            crate::traced(|| crate::types::reading(|| analyze::analyze(&program)));
        let mut declared = HashSet::new();
        let mut shapes = HashSet::new();
        let mut methods = HashSet::new();
        if let Some(f) = &report.file {
            declared = crate::parser::declared_names(f);
            for t in &f.types {
                shapes.extend(t.variants.iter().map(|v| v.name.clone()));
            }
            let said = f.traits.iter().flat_map(|t| t.methods.iter());
            for d in f.fns.iter().chain(said) {
                if let Some(m) = &d.method {
                    methods.insert(m.name.clone());
                }
            }
        }
        let at = traces
            .iter()
            .map(|t| t.first().map(|s| layout(&s.toks)).unwrap_or_default())
            .collect();
        let mut names = Names {
            program,
            report,
            traces,
            declared,
            shapes,
            methods,
            at,
            reads,
            loose: HashMap::new(),
            played: HashMap::new(),
        };
        names.loose = names.loose_keys();
        names.played = names.played_in();
        names
    }

    fn index(&self, file: &Path) -> Option<usize> {
        let want = file.canonicalize().unwrap_or(file.to_path_buf());
        self.report.files.iter().position(|f| {
            let p = Path::new(f);
            p.canonicalize().unwrap_or(p.to_path_buf()) == want
        })
    }

    fn src(&self, file: usize) -> &str {
        self.report.sources.get(file).map_or("", |s| s.as_str())
    }

    fn whole(&self) -> bool {
        self.report.count(Severity::Error) == 0
            && self.report.file.is_some()
            && self.traces.len() == self.report.files.len()
            && self.report.sources.len() == self.report.files.len()
    }

    /// The declarations a token names, each with where its name stands:
    /// the last of a path, and the enum before a shape said with it.
    fn named(&self, file: usize, s: &Seen) -> Vec<(String, usize, usize)> {
        let Some(full) = &s.full else {
            return vec![];
        };
        let segs = segments(self.src(file), s.tok.start, s.tok.end);
        let Some(&(a, b)) = segs.last() else {
            return vec![];
        };
        if self.declared.contains(full) {
            return vec![(full.clone(), a, b)];
        }
        let Some((of, shape)) = full.rsplit_once("::") else {
            return vec![];
        };
        if !self.declared.contains(of) {
            return vec![];
        }
        let home = module(of);
        let variant = if home.is_empty() {
            shape.to_string()
        } else {
            format!("{home}::{shape}")
        };
        let mut out = vec![];
        if self.declared.contains(&variant) {
            out.push((variant, a, b));
        }
        if segs.len() >= 2 {
            let (a, b) = segs[segs.len() - 2];
            out.push((of.to_string(), a, b));
        }
        out
    }

    /// The declaration a token names first: what a bracket after it is of.
    fn decl(&self, file: usize, s: &Seen) -> Option<String> {
        self.named(file, s).into_iter().next().map(|(n, ..)| n)
    }

    /// Where the compiler says a declaration is: its file and line (from 1).
    fn home(&self, name: &str) -> Option<(usize, usize)> {
        let f = self.report.file.as_ref()?;
        let line = f
            .workflows
            .iter()
            .filter(|w| w.name == name)
            .map(|w| w.line)
            .chain(f.types.iter().flat_map(|t| {
                let own = (t.name == name).then_some(t.line);
                let shape = t.variants.iter().filter(|v| v.name == name).map(|v| v.line);
                own.into_iter().chain(shape)
            }))
            .next()?;
        Some((line / crate::FILE_SPAN, line % crate::FILE_SPAN))
    }

    /// Whether a name's key in a header or before a step binds it.
    fn key_binds(&self, file: usize, i: usize) -> bool {
        let toks = &self.traces[file][0].toks;
        let at = &self.at[file][i];
        // An input in a header, what a step gives (`-> outline: Section`),
        // or a result named before its step.
        is(toks, i + 1, ":")
            && ((at.header && at.parens >= 1)
                || before(toks, i, "->")
                || (!at.header && typed_result(toks, i)))
    }

    /// The declaration an item makes, when its inputs are given by name.
    fn owner(&self, file: usize, scope: (usize, usize)) -> Option<String> {
        if scope.1 != 0 {
            return None;
        }
        let toks = &self.traces[file][0].toks;
        let i = toks.iter().position(|t| t.block == scope.0 && t.declares)?;
        let name = self.decl(file, &toks[i])?;
        is(toks, i + 1, "(").then_some(name)
    }

    /// The scope a declaration's inputs are bound in.
    fn header_of(&self, name: &str) -> Option<(usize, (usize, usize))> {
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            for (i, t) in first.toks.iter().enumerate() {
                if t.declares && self.decl(file, t).as_deref() == Some(name) {
                    return Some((file, self.at[file][i].scope));
                }
            }
        }
        None
    }

    /// Whether a scope already says `name`: binds it, reads it, or reads a
    /// declaration of that name.
    fn says(&self, file: usize, stretch: usize, scope: (usize, usize), name: &str) -> bool {
        let trace = &self.traces[file];
        let hit = |t: &Seen| {
            word(std::slice::from_ref(t), 0) == Some(name)
                || t.full.as_deref().is_some_and(|f| short(f) == name)
        };
        if stretch > 0 {
            return trace[stretch]
                .toks
                .iter()
                .any(|t| t.block == scope.0 && (t.local || t.binds) && hit(t));
        }
        let toks = &trace[0].toks;
        let own = toks.iter().enumerate().any(|(i, t)| {
            self.at[file][i].scope == scope
                && hit(t)
                && (t.local || t.binds || t.full.is_some() || self.key_binds(file, i))
        });
        own || trace.iter().skip(1).any(|s| {
            s.within.is_some_and(|j| self.at[file][j].scope == scope)
                && s.toks
                    .iter()
                    .any(|t| hit(t) && (t.outer || t.full.is_some()))
        })
    }

    /// What is written at a place of a file, and where exactly.
    fn symbol(&self, file: usize, off: usize) -> Result<(Symbol, usize, usize), String> {
        let trace = self.traces.get(file).ok_or("this file is not read yet")?;
        let mut found = None;
        for (k, s) in trace.iter().enumerate() {
            for (i, t) in s.toks.iter().enumerate() {
                if matches!(t.tok.tok, Tok::Ident(_)) && t.tok.start <= off && off <= t.tok.end {
                    found = Some((k, i));
                }
            }
        }
        let (k, i) = found.ok_or("there is no name here")?;
        let toks = &trace[k].toks;
        let s = &toks[i];
        let w = word(toks, i).unwrap_or("").to_string();
        let (a, b) = (s.tok.start, s.tok.end);
        if w == "_" {
            return Err("`_` takes whatever is left and gives it no name".into());
        }
        // (A word that only says something in its place, such as `goal`,
        // may be an input's name: those are found below like any name.)
        let never = ["none", "true", "false", "self", "Self", "result"];
        if s.full.is_none() && never.contains(&w.as_str()) && !after_dot(toks, i) {
            return Err(format!("`{w}` is a word of the language"));
        }
        if s.full.as_deref().is_some_and(|f| short(f) == "main") {
            return Err("`main` is where the program starts: it keeps its name".into());
        }
        if s.full.is_some() {
            let named = self.named(file, s);
            return match named.iter().find(|(_, a, b)| *a <= off && off <= *b) {
                Some((name, a, b)) => Ok((Symbol::Decl(name.clone()), *a, *b)),
                None => Err(
                    "this names a folder or a file of the program: it is renamed by renaming that"
                        .into(),
                ),
            };
        }
        if after_dot(toks, i) {
            if is(toks, i + 1, "(") {
                return if self.methods.contains(&w) {
                    Ok((Symbol::Method(w), a, b))
                } else {
                    Err(format!(
                        "`.{w}(...)` is the language's own: it has one name"
                    ))
                };
            }
            return match self.read_at(file, k, i) {
                Ok(of) => Ok((Symbol::Field(of, w), a, b)),
                Err(why) => Err(why),
            };
        }
        if k == 0 && i > 0 && word(toks, i - 1) == Some("fn") && !s.declares {
            return Ok((Symbol::Method(w), a, b));
        }
        if is(toks, i + 1, ":") {
            if k == 0 && self.key_binds(file, i) {
                let scope = self.at[file][i].scope;
                let of = self.at[file][i]
                    .header
                    .then(|| self.owner(file, scope))
                    .flatten();
                return Ok((
                    Symbol::Local {
                        file,
                        stretch: 0,
                        scope,
                        name: w,
                        of,
                    },
                    a,
                    b,
                ));
            }
            let open = if k == 0 {
                self.at[file][i].open
            } else {
                openers(toks)[i]
            };
            if let Some(o) = open {
                let of = head(toks, o).and_then(|h| self.decl(file, &toks[h]));
                match (of, is(toks, o, "(")) {
                    (Some(of), true) if self.shapes.contains(&of) => {
                        return Ok((Symbol::Given { of, name: w }, a, b));
                    }
                    (Some(of), true) => {
                        let (f, scope) = self.header_of(&of).ok_or_else(|| {
                            format!("`{}` is not declared with inputs", short(&of))
                        })?;
                        let sym = Symbol::Local {
                            file: f,
                            stretch: 0,
                            scope,
                            name: w.clone(),
                            of: Some(of.clone()),
                        };
                        if !self.places(&sym).iter().any(|p| p.declares) {
                            return Err(format!("`{}` takes no `{w}`", short(&of)));
                        }
                        return Ok((sym, a, b));
                    }
                    (Some(of), false)
                        if is(toks, o, "{")
                            && (declares_fields(toks, o)
                                || builds(toks, o, &|t| t.full.is_some())) =>
                    {
                        if let Some(of) = self.field_home(&of, &w) {
                            return Ok((Symbol::Field(of, w), a, b));
                        }
                    }
                    _ => {}
                }
            }
            if let (0, Some(of)) = (k, self.loose.get(&(file, i))) {
                return Ok(if self.shapes.contains(of) {
                    (
                        Symbol::Given {
                            of: of.clone(),
                            name: w,
                        },
                        a,
                        b,
                    )
                } else {
                    (Symbol::Field(of.clone(), w), a, b)
                });
            }
            return Err(format!(
                "`{w}:` is a setting of the language here, or a key no declaration of the program gives a name to"
            ));
        }
        if k == 0 && shorthand(toks, &self.at[file], i, &|t| t.full.is_some()) && !s.local {
            let o = self.at[file][i].open.unwrap_or(0);
            let of = head(toks, o).and_then(|h| self.decl(file, &toks[h]));
            if let Some(of) = of.and_then(|of| self.field_home(&of, &w)) {
                return Ok((Symbol::Field(of, w), a, b));
            }
        }
        if s.local {
            let (stretch, scope) = if k == 0 {
                (0, self.at[file][i].scope)
            } else if s.outer {
                let j = trace[k].within.unwrap_or(0);
                (0, self.at[file][j].scope)
            } else {
                (k, (s.block, 0))
            };
            let mut sym = Symbol::Local {
                file,
                stretch,
                scope,
                name: w.clone(),
                of: None,
            };
            let places = self.places(&sym);
            if !places.iter().any(|p| p.declares) {
                return Err(if TAKEN.contains(&w.as_str()) {
                    format!("`{w}` is a word of the language")
                } else {
                    format!(
                        "`{w}` is not a name this part of the program gives: there is nothing to rename"
                    )
                });
            }
            // An input others give by name: their `name:` goes with it.
            let toks = &trace[0].toks;
            let input = stretch == 0
                && toks.iter().enumerate().any(|(j, t)| {
                    self.at[file][j].scope == scope
                        && self.at[file][j].header
                        && word(toks, j) == Some(w.as_str())
                        && self.key_binds(file, j)
                        && t.block == scope.0
                });
            if input {
                if let Symbol::Local { of, .. } = &mut sym {
                    *of = self.owner(file, scope);
                }
            }
            return Ok((sym, a, b));
        }
        if TAKEN.contains(&w.as_str()) {
            return Err(format!("`{w}` is a word of the language"));
        }
        Err(format!(
            "`{w}` is not a name the program declares or binds: there is nothing to rename"
        ))
    }

    /// The declared type a field belongs to: the type itself, or the one
    /// it was made from (`Page<Lead>` is `Page`).
    fn field_home(&self, of: &str, field: &str) -> Option<String> {
        let f = self.report.file.as_ref()?;
        let d = f
            .type_decl(of)
            .or_else(|| f.type_decl(of.split('<').next()?))?;
        if !d.variants.is_empty() || !d.fields.iter().any(|(n, _)| n == field) {
            return None;
        }
        Some(match &d.origin {
            Some((base, _)) => base.clone(),
            None => d.name.clone(),
        })
    }

    /// The keys of a value written without the name of its type, where a
    /// test says what a task hands in or what a run is given: each with
    /// the declared type it is a field of. The compiler does not read
    /// these as the type's (a test may hand in a wrong value on purpose).
    fn loose_keys(&self) -> HashMap<(usize, usize), String> {
        let mut out = HashMap::new();
        let Some(f) = &self.report.file else {
            return out;
        };
        fn gather(steps: &[Step], out: &mut HashMap<String, Vec<Type>>) {
            for s in steps {
                match s {
                    Step::Task(t) => out
                        .entry(short(&t.name).to_string())
                        .or_default()
                        .push(t.out_type.clone()),
                    Step::Workflow(w) => gather(&w.body.steps, out),
                    other => {
                        for b in other.blocks() {
                            gather(b, out);
                        }
                    }
                }
            }
        }
        let mut tasks: HashMap<String, Vec<Type>> = HashMap::new();
        for w in &f.workflows {
            if w.from_task {
                tasks
                    .entry(short(&w.name).to_string())
                    .or_default()
                    .push(w.out_type.clone());
            }
            gather(&w.body.steps, &mut tasks);
        }
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            let toks = &first.toks;
            let (mut block, mut test) = (usize::MAX, false);
            let mut current: Option<Type> = None;
            for i in 0..toks.len() {
                if toks[i].block != block {
                    block = toks[i].block;
                    test = word(toks, i) == Some("test");
                    current = None;
                }
                if !test {
                    continue;
                }
                match word(toks, i) {
                    Some("task") => {
                        current = word(toks, i + 1)
                            .and_then(|n| tasks.get(short(n)))
                            .and_then(|all| {
                                let one = all.first()?;
                                all.iter()
                                    .all(|t| type_name(t) == type_name(one))
                                    .then(|| one.clone())
                            });
                    }
                    Some("returns") => {
                        if let Some(t) = &current {
                            self.walk(file, i + 1, t, &mut out);
                        }
                    }
                    Some("run") if is(toks, i + 2, "(") => {
                        let Some(w) = self.decl(file, &toks[i + 1]).and_then(|n| f.workflow(&n))
                        else {
                            continue;
                        };
                        let mut j = i + 3;
                        while j < toks.len() && self.at[file][j].open != self.at[file][i + 2].open {
                            if self.at[file][j].open == Some(i + 2) && is(toks, j + 1, ":") {
                                let p = w
                                    .params
                                    .iter()
                                    .find(|p| Some(p.name.as_str()) == word(toks, j));
                                if let Some(p) = p {
                                    self.walk(file, j + 2, &p.ty, &mut out);
                                }
                            }
                            j += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// For each token of each test: the item of the program whose values
    /// it may read by name. A test says what a task hands in with the
    /// values of the run (`task merge returns contacts`): those names are
    /// the workflow's, read where the test is played.
    fn played_in(&self) -> HashMap<(usize, usize), Option<Item>> {
        let mut tasks: HashMap<String, Vec<Item>> = HashMap::new();
        let test = |toks: &[Seen], i: usize| {
            let b = toks[i].block;
            let first = toks.iter().position(|t| t.block == b).unwrap_or(i);
            word(toks, first) == Some("test")
        };
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            let toks = &first.toks;
            for i in 0..toks.len() {
                if word(toks, i) == Some("task") && !before(toks, i, ".") && !test(toks, i) {
                    if let Some(n) = word(toks, i + 1) {
                        tasks
                            .entry(short(n).to_string())
                            .or_default()
                            .push((file, self.at[file][i + 1].scope));
                    }
                }
            }
        }
        let mut out = HashMap::new();
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            let toks = &first.toks;
            let mut block = usize::MAX;
            let (mut run, mut now) = (None, None);
            for i in 0..toks.len() {
                if !test(toks, i) {
                    continue;
                }
                if toks[i].block != block {
                    block = toks[i].block;
                    // The workflow the test runs, said first.
                    run = (i..toks.len())
                        .take_while(|j| toks[*j].block == block)
                        .find(|j| word(toks, *j) == Some("run"))
                        .and_then(|j| self.decl(file, toks.get(j + 1)?))
                        .and_then(|w| self.header_of(&w));
                    now = run;
                }
                let step = !after_dot(toks, i) && !is(toks, i + 1, ":");
                match word(toks, i) {
                    Some("task") if step => {
                        now = word(toks, i + 1)
                            .and_then(|n| tasks.get(short(n)))
                            .and_then(|all| {
                                let one = all.first()?;
                                all.iter().all(|t| t == one).then_some(*one)
                            });
                    }
                    Some("expect" | "answer" | "tool" | "given" | "later" | "cancel" | "judge")
                        if step =>
                    {
                        now = run;
                    }
                    _ => {}
                }
                out.insert((file, i), now);
            }
        }
        out
    }

    /// A name a test reads of the run it plays: written where a value is,
    /// and neither declared by the program nor bound by the test.
    fn read_of_run(
        &self,
        file: usize,
        k: usize,
        i: usize,
        name: &str,
    ) -> Option<Option<(usize, (usize, usize))>> {
        let s = &self.traces[file][k];
        let toks = &s.toks;
        let j = if k == 0 { i } else { s.within? };
        let ctx = self.played.get(&(file, j))?;
        let free = word(toks, i) == Some(name)
            && toks[i].full.is_none()
            && !toks[i].binds
            && !after_dot(toks, i)
            && !is(toks, i + 1, ":")
            && !(k > 0 && toks[i].local && !toks[i].outer);
        // (`task draft returns ...`: the task's own name is not a value.)
        let named = k == 0 && i > 0 && matches!(word(toks, i - 1), Some("task" | "judge" | "in"));
        (free && !named).then_some(*ctx)
    }

    /// Reads the value that begins at a token as a value of a type, and
    /// says of each of its keys which declared type it is a field of.
    fn walk(&self, file: usize, i: usize, ty: &Type, out: &mut HashMap<(usize, usize), String>) {
        let Some(f) = &self.report.file else { return };
        let toks = &self.traces[file][0].toks;
        let at = &self.at[file];
        let ty = match ty {
            Type::Optional(inner) => inner,
            other => other,
        };
        let inside = |j: usize| j < toks.len() && at[j].open != at[i].open;
        if is(toks, i, "{") {
            let name = type_name(ty);
            let Some(d) = f.type_decl(&name) else {
                return;
            };
            if !d.variants.is_empty() {
                // `{ is: "Answer", reply: "..." }`: a shape, said by its
                // name; its other keys are that shape's parts.
                let mut keys = vec![];
                let mut j = i + 1;
                while inside(j) {
                    if at[j].open == Some(i) && is(toks, j + 1, ":") {
                        keys.push(j);
                    }
                    j += 1;
                }
                let said = keys
                    .iter()
                    .find_map(|j| match toks.get(j + 2).map(|t| &t.tok.tok) {
                        Some(Tok::Str(text)) if word(toks, *j) == Some("is") => Some(text.clone()),
                        _ => None,
                    });
                let Some(v) = d.variants.iter().find(|v| Some(v.tag()) == said.as_deref()) else {
                    return;
                };
                for j in keys {
                    let part = v
                        .fields
                        .iter()
                        .find(|(n, _)| Some(n.as_str()) == word(toks, j));
                    if let Some((_, ft)) = part {
                        out.insert((file, j), v.name.clone());
                        self.walk(file, j + 2, ft, out);
                    }
                }
                return;
            }
            let home = match &d.origin {
                Some((base, _)) => base.clone(),
                None => d.name.clone(),
            };
            let mut j = i + 1;
            while inside(j) {
                if at[j].open == Some(i) && is(toks, j + 1, ":") {
                    let field = d
                        .fields
                        .iter()
                        .find(|(n, _)| Some(n.as_str()) == word(toks, j));
                    if let Some((_, ft)) = field {
                        out.insert((file, j), home.clone());
                        self.walk(file, j + 2, ft, out);
                    }
                }
                j += 1;
            }
        } else if is(toks, i, "[") {
            let Type::List(inner) = ty else { return };
            let mut j = i + 1;
            while inside(j) {
                let literal = is(toks, j, "[") || (is(toks, j, "{") && literal(toks, j));
                if at[j].open == Some(i) && literal {
                    self.walk(file, j, inner, out);
                }
                j += 1;
            }
        }
    }

    /// The type a `.field` is read of, when the compiler knows one type
    /// for every `.field` of its step.
    fn read_at(&self, file: usize, k: usize, i: usize) -> Result<String, String> {
        let toks = &self.traces[file][k].toks;
        let w = word(toks, i).unwrap_or("");
        let line = toks[i].tok.line + file * crate::FILE_SPAN;
        // The step a token is part of: the last one, at or above its line,
        // that the compiler read a field in.
        let step = self
            .reads
            .iter()
            .map(|r| r.line)
            .filter(|l| *l <= line && l / crate::FILE_SPAN == file)
            .max();
        let mut of: Vec<Option<String>> = self
            .reads
            .iter()
            .filter(|r| Some(r.line) == step && r.name == w)
            .map(|r| r.of.as_deref().and_then(|t| self.field_home(t, w)))
            .collect();
        of.sort();
        of.dedup();
        // In a test, a value of the run is read by its name, and the
        // compiler does not know its type: the field is the one type's
        // that has a field of that name, when there is one such type.
        let j = if k == 0 {
            Some(i)
        } else {
            self.traces[file][k].within
        };
        if matches!(of.as_slice(), [] | [None])
            && j.is_some_and(|j| self.played.contains_key(&(file, j)))
        {
            let mut homes: Vec<String> = self
                .report
                .file
                .iter()
                .flat_map(|f| f.types.iter())
                .filter(|t| t.origin.is_none() && t.variants.is_empty())
                .filter(|t| t.fields.iter().any(|(n, _)| n == w))
                .map(|t| t.name.clone())
                .collect();
            homes.dedup();
            return match homes.as_slice() {
                [one] => Ok(one.clone()),
                [] => Err(format!("`.{w}` is not read here of a type the program declares")),
                _ => Err(format!(
                    "a test reads `.{w}` of a value of the run it plays, and more than one type has a field `{w}`: the server cannot tell which"
                )),
            };
        }
        match of.as_slice() {
            [Some(t)] => Ok(t.clone()),
            [] | [None] => Err(format!(
                "`.{w}` is not read here of a type the program declares"
            )),
            _ => Err(format!(
                "this step reads `.{w}` of more than one type: name one of the values with `let` first, so each is told apart"
            )),
        }
    }

    /// Every place a name is written.
    fn places(&self, sym: &Symbol) -> Vec<Place> {
        let mut out: Vec<Place> = vec![];
        let place = |file, start, end, declares| Place {
            file,
            start,
            end,
            declares,
            short: Short::No,
        };
        for (file, trace) in self.traces.iter().enumerate() {
            for (k, s) in trace.iter().enumerate() {
                let toks = &s.toks;
                let open = if k == 0 { vec![] } else { openers(toks) };
                let opener = |i: usize| {
                    if k == 0 {
                        self.at[file][i].open
                    } else {
                        open[i]
                    }
                };
                // The declaration whose bracket a key is directly inside.
                let given_to = |i: usize, paren: bool| -> Option<(String, usize)> {
                    let o = opener(i)?;
                    if is(toks, o, "(") != paren || !(is(toks, o, "(") || is(toks, o, "{")) {
                        return None;
                    }
                    let h = head(toks, o)?;
                    self.decl(file, &toks[h]).map(|d| (d, h))
                };
                for (i, t) in toks.iter().enumerate() {
                    // A shape said as a text: `is: "Sent"`, `x.is == "Sent"`.
                    if let (Symbol::Decl(name), Tok::Str(text)) = (sym, &t.tok.tok) {
                        if self.shapes.contains(name)
                            && text == short(name)
                            && said_as_shape(toks, i)
                            && self.only_shape(name)
                        {
                            out.push(place(file, t.tok.start + 1, t.tok.end - 1, false));
                        }
                    }
                    let Some(w) = word(toks, i) else { continue };
                    let (a, b) = (t.tok.start, t.tok.end);
                    if let Symbol::Local {
                        file: f,
                        stretch: 0,
                        scope,
                        name,
                        ..
                    } = sym
                    {
                        if self.read_of_run(file, k, i, name) == Some(Some((*f, *scope))) {
                            out.push(place(file, a, b, false));
                            continue;
                        }
                    }
                    match sym {
                        Symbol::Decl(name) => {
                            for (n, a, b) in self.named(file, t) {
                                if &n == name {
                                    let at_home = self.home(name) == Some((file, t.tok.line))
                                        && self.shapes.contains(name);
                                    out.push(place(file, a, b, t.declares || at_home));
                                }
                            }
                        }
                        Symbol::Method(name) => {
                            if w != name || t.full.is_some() {
                                continue;
                            }
                            let said =
                                k == 0 && i > 0 && word(toks, i - 1) == Some("fn") && !t.declares;
                            if said || (after_dot(toks, i) && is(toks, i + 1, "(")) {
                                out.push(place(file, a, b, said));
                            }
                        }
                        Symbol::Given { of, name } => {
                            if w == name && k == 0 && self.loose.get(&(file, i)) == Some(of) {
                                out.push(place(file, a, b, false));
                            } else if w == name && is(toks, i + 1, ":") {
                                if let Some((d, h)) = given_to(i, true) {
                                    if &d == of {
                                        let home = self.home(of) == Some((file, toks[h].tok.line));
                                        out.push(place(file, a, b, home));
                                    }
                                }
                            }
                        }
                        Symbol::Local {
                            file: f,
                            stretch,
                            scope,
                            name,
                            of,
                        } => {
                            if w != name {
                                continue;
                            }
                            let key = is(toks, i + 1, ":");
                            if let (Some(of), true) = (of, key) {
                                if given_to(i, true).is_some_and(|(d, _)| &d == of) {
                                    let binds = k == 0 && self.key_binds(file, i);
                                    out.push(place(file, a, b, binds));
                                    continue;
                                }
                            }
                            if file != *f || t.full.is_some() {
                                continue;
                            }
                            if *stretch > 0 {
                                if k == *stretch && t.block == scope.0 && (t.local || t.binds) {
                                    out.push(place(file, a, b, t.binds));
                                }
                                continue;
                            }
                            if k > 0 {
                                let inside =
                                    s.within.is_some_and(|j| self.at[file][j].scope == *scope);
                                if inside && t.local && t.outer {
                                    out.push(place(file, a, b, false));
                                }
                                continue;
                            }
                            if self.at[file][i].scope != *scope {
                                continue;
                            }
                            let binds = t.binds || self.key_binds(file, i);
                            if binds || (t.local && !key) {
                                let mut p = place(file, a, b, binds);
                                if shorthand(toks, &self.at[file], i, &|t| t.full.is_some()) {
                                    p.short = Short::Local;
                                }
                                out.push(p);
                            }
                        }
                        Symbol::Field(of, name) => {
                            if w != name || t.full.is_some() {
                                continue;
                            }
                            if after_dot(toks, i) {
                                if !is(toks, i + 1, "(")
                                    && self.read_at(file, k, i).as_deref() == Ok(of.as_str())
                                {
                                    out.push(place(file, a, b, false));
                                }
                                continue;
                            }
                            if k == 0 && self.loose.get(&(file, i)) == Some(of) {
                                out.push(place(file, a, b, false));
                                continue;
                            }
                            let Some((d, _)) = given_to(i, false) else {
                                continue;
                            };
                            if self.field_home(&d, name).as_deref() != Some(of.as_str()) {
                                continue;
                            }
                            let o = opener(i).unwrap_or(0);
                            // In the type's own braces it is declared.
                            let declares = declares_fields(toks, o);
                            if !declares && !builds(toks, o, &|t| t.full.is_some()) {
                                continue;
                            }
                            if is(toks, i + 1, ":") {
                                out.push(place(file, a, b, declares));
                            } else if k == 0
                                && shorthand(toks, &self.at[file], i, &|t| t.full.is_some())
                            {
                                let mut p = place(file, a, b, false);
                                p.short = Short::Field;
                                out.push(p);
                            }
                        }
                    }
                }
            }
        }
        out.sort_by_key(|p| (p.file, p.start, !p.declares));
        out.dedup_by_key(|p| (p.file, p.start));
        out
    }

    /// Whether no other shape of the program is written the same.
    fn only_shape(&self, name: &str) -> bool {
        self.shapes
            .iter()
            .filter(|s| short(s) == short(name))
            .count()
            == 1
    }

    /// What stands in the way of a rename that only the run could tell:
    /// a place where the old name may be meant, and nothing says so.
    fn unplaced(&self, sym: &Symbol) -> Option<String> {
        for (file, trace) in self.traces.iter().enumerate() {
            for (k, s) in trace.iter().enumerate() {
                for (i, t) in s.toks.iter().enumerate() {
                    let at = format!("{}:{}", self.report.files[file], t.tok.line);
                    match (sym, &t.tok.tok) {
                        (Symbol::Decl(name), Tok::Str(text))
                            if self.shapes.contains(name) && text == short(name) =>
                        {
                            if !said_as_shape(&s.toks, i) {
                                return Some(format!(
                                    "{at}: the text \"{text}\" may say this shape by its name (a value's `.is` is its shape's name): the server cannot tell, and changes nothing"
                                ));
                            }
                            if !self.only_shape(name) {
                                return Some(format!(
                                    "{at}: \"{text}\" is said as a shape, and more than one enum has a shape of that name"
                                ));
                            }
                        }
                        (
                            Symbol::Local {
                                stretch: 0, name, ..
                            },
                            Tok::Ident(_),
                        ) if self.read_of_run(file, k, i, name) == Some(None) => {
                            return Some(format!(
                                "{at}: a test reads `{name}` of the run it plays, and nothing says of which workflow: the server cannot tell whether it is this one"
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        None
    }

    fn spot(&self, p: &Place) -> Spot {
        let src = self.src(p.file);
        let line_start = src[..p.start].rfind('\n').map_or(0, |n| n + 1);
        let units = |to: usize| src[line_start..to].chars().map(char::len_utf16).sum();
        Spot {
            file: self.report.files[p.file].clone(),
            line: src[..p.start].matches('\n').count(),
            from: units(p.start),
            to: units(p.end),
            start: p.start,
            end: p.end,
            declares: p.declares,
        }
    }

    /// Why a name cannot become `new`, when it cannot.
    fn refuses(&self, sym: &Symbol, places: &[Place], new: &str) -> Option<String> {
        let old = match sym {
            Symbol::Decl(n) => short(n),
            Symbol::Local { name, .. }
            | Symbol::Given { name, .. }
            | Symbol::Method(name)
            | Symbol::Field(_, name) => name,
        };
        let mut chars = new.chars();
        let first = chars.next();
        let written = first.is_some_and(|c| c.is_alphabetic() || c == '_')
            && chars.all(|c| c.is_alphanumeric() || c == '_');
        if !written {
            return Some(format!(
                "`{new}` is not a name: a name is letters, digits and `_`, and does not begin with a digit"
            ));
        }
        if TAKEN.contains(&new) {
            return Some(format!("`{new}` is a word of the language"));
        }
        let capital = |n: &str| n.chars().next().is_some_and(|c| c.is_uppercase());
        if capital(old) != capital(new) {
            return Some(if capital(old) {
                format!("`{old}` begins with a capital, as a type, an enum, a shape and a trait do: so must its new name")
            } else {
                format!("`{old}` begins with a small letter: so must its new name (a capital begins a type, an enum, a shape or a trait)")
            });
        }
        // Where the name is written, no other thing may already be called
        // `new`: one of the two would be taken for the other.
        let clash = |p: &Place| -> bool {
            let trace = &self.traces[p.file];
            for (k, s) in trace.iter().enumerate() {
                let Some(i) = s.toks.iter().position(|t| {
                    t.tok.start <= p.start
                        && p.end <= t.tok.end
                        && matches!(t.tok.tok, Tok::Ident(_))
                }) else {
                    continue;
                };
                return if k == 0 {
                    self.says(p.file, 0, self.at[p.file][i].scope, new)
                } else {
                    let j = s.within.unwrap_or(0);
                    self.says(p.file, k, (s.toks[i].block, 0), new)
                        || self.says(p.file, 0, self.at[p.file][j].scope, new)
                };
            }
            false
        };
        match sym {
            Symbol::Decl(name) => {
                if let Some(other) = self.declared.iter().find(|d| short(d) == new) {
                    return Some(format!(
                        "the program already declares `{other}`: two things would answer to `{new}`"
                    ));
                }
                let _ = name;
                if places.iter().any(clash) {
                    return Some(format!(
                        "`{new}` is already a name where `{old}` is used: one would be taken for the other"
                    ));
                }
            }
            Symbol::Local { .. } => {
                if places
                    .iter()
                    .filter(|p| p.declares || p.short != Short::No)
                    .any(clash)
                    || places.iter().any(clash)
                {
                    return Some(format!(
                        "`{new}` is already a name where `{old}` is: one would be taken for the other"
                    ));
                }
            }
            Symbol::Given { of, .. } => {
                let taken = self.places(&Symbol::Given {
                    of: of.clone(),
                    name: new.to_string(),
                });
                if !taken.is_empty() {
                    return Some(format!("`{}` already has a `{new}`", short(of)));
                }
            }
            Symbol::Method(_) => {
                if OWN_METHODS.contains(&new) {
                    return Some(format!("`.{new}(...)` is the language's own"));
                }
                if self.methods.contains(new) {
                    return Some(format!("the program already has a method `{new}`"));
                }
            }
            Symbol::Field(of, _) => {
                if self.field_home(of, new).is_some() {
                    return Some(format!("{of} already has a field `{new}`"));
                }
            }
        }
        None
    }
}

/// The program a file belongs to: the nearest folder above it that holds a
/// `main.spina`, or the file alone.
pub fn program_of(file: &Path) -> PathBuf {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d.join("main.spina").is_file() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    file.to_path_buf()
}

/// From a line and an editor's column to a place in the text, in bytes.
fn offset(src: &str, line: usize, character: usize) -> usize {
    let mut start = 0;
    for (n, row) in src.split_inclusive('\n').enumerate() {
        if n == line {
            let mut units = 0;
            for (k, c) in row.char_indices() {
                if units >= character || c == '\n' {
                    return start + k;
                }
                units += c.len_utf16();
            }
            return start + row.len();
        }
        start += row.len();
    }
    src.len()
}

fn at(file: &Path, line: usize, character: usize) -> Result<(Names, usize, usize), String> {
    let names = Names::of(file);
    let idx = names
        .index(file)
        .ok_or("this file is not part of a program that can be read")?;
    if names.traces.len() <= idx || names.report.sources.len() <= idx {
        return Err("the program cannot be read yet: see what is said of it".into());
    }
    let off = offset(names.src(idx), line, character);
    Ok((names, idx, off))
}

/// Every place the name written at a place of a file is written, in all
/// the files of its program: where it is declared and where it is used.
pub fn references(file: &Path, line: usize, character: usize) -> Vec<Spot> {
    let Ok((names, idx, off)) = at(file, line, character) else {
        return vec![];
    };
    match names.symbol(idx, off) {
        Ok((sym, ..)) => names.places(&sym).iter().map(|p| names.spot(p)).collect(),
        Err(_) => vec![],
    }
}

/// Whether the name at a place can be given another: where it stands, or
/// why not.
pub fn renamable(file: &Path, line: usize, character: usize) -> Result<Spot, String> {
    let (names, idx, off) = at(file, line, character)?;
    if !names.whole() {
        return Err(
            "the program has errors: a name is changed once the program can be read whole".into(),
        );
    }
    let (_, start, end) = names.symbol(idx, off)?;
    Ok(names.spot(&Place {
        file: idx,
        start,
        end,
        declares: false,
        short: Short::No,
    }))
}

/// The changes that give the name at a place another one, everywhere it
/// is written. Nothing is changed here: the changes are for an editor to
/// make. They are tried first, and refused when the program would not be
/// read whole with them.
pub fn rename(file: &Path, line: usize, character: usize, new: &str) -> Result<Vec<Edit>, String> {
    let (names, idx, off) = at(file, line, character)?;
    if !names.whole() {
        return Err(
            "the program has errors: a name is changed once the program can be read whole".into(),
        );
    }
    let (sym, ..) = names.symbol(idx, off)?;
    let places = names.places(&sym);
    let old = match &sym {
        Symbol::Decl(n) => short(n).to_string(),
        Symbol::Local { name, .. }
        | Symbol::Given { name, .. }
        | Symbol::Method(name)
        | Symbol::Field(_, name) => name.clone(),
    };
    if old == new {
        return Ok(vec![]);
    }
    if let Some(why) = names.refuses(&sym, &places, new) {
        return Err(why);
    }
    if let Some(why) = names.unplaced(&sym) {
        return Err(why);
    }
    if let Symbol::Field(of, name) = &sym {
        // A field read where the compiler could not say of what: it may
        // be this one, and would be left behind.
        for (f, trace) in names.traces.iter().enumerate() {
            for (k, s) in trace.iter().enumerate() {
                for (i, t) in s.toks.iter().enumerate() {
                    if word(&s.toks, i) != Some(name.as_str())
                        || !after_dot(&s.toks, i)
                        || is(&s.toks, i + 1, "(")
                    {
                        continue;
                    }
                    if let Err(why) = names.read_at(f, k, i) {
                        if why.contains("more than one type") {
                            return Err(format!(
                                "{}:{}: {why} ({of} is one of them)",
                                names.report.files[f], t.tok.line
                            ));
                        }
                    }
                }
            }
        }
    }
    if let Symbol::Field(of, name) | Symbol::Given { of, name } = &sym {
        // A value written without its type's name, where nothing says
        // which type it is of: its `name:` may be this field.
        for (f, trace) in names.traces.iter().enumerate() {
            for (k, s) in trace.iter().enumerate() {
                let open = openers(&s.toks);
                for (i, t) in s.toks.iter().enumerate() {
                    let loose = word(&s.toks, i) == Some(name.as_str())
                        && is(&s.toks, i + 1, ":")
                        && open[i].is_some_and(|o| literal(&s.toks, o));
                    if loose && !(k == 0 && names.loose.contains_key(&(f, i))) {
                        return Err(format!(
                            "{}:{}: `{name}:` is written in a value with no type named, and nothing says whether it is a {}: write the type's name before its `{{`, then rename",
                            names.report.files[f], t.tok.line, short(of)
                        ));
                    }
                }
            }
        }
    }
    let edits: Vec<Edit> = places
        .iter()
        .map(|p| Edit {
            at: names.spot(p),
            text: match p.short {
                Short::No => new.to_string(),
                Short::Local => format!("{old}: {new}"),
                Short::Field => format!("{new}: {old}"),
            },
        })
        .collect();
    // Tried before it is given.
    let mut changed: Vec<(PathBuf, String)> = vec![];
    for (f, name) in names.report.files.iter().enumerate() {
        let mut text = names.src(f).to_string();
        let mut any = false;
        for e in edits.iter().rev().filter(|e| &e.at.file == name) {
            text.replace_range(e.at.start..e.at.end, &e.text);
            any = true;
        }
        if any {
            changed.push((PathBuf::from(name), text));
        }
    }
    let held: Vec<Option<String>> = changed.iter().map(|(p, _)| crate::overlaid(p)).collect();
    for (p, text) in &changed {
        crate::overlay(p, Some(text.clone()));
    }
    let after = analyze::analyze(&names.program);
    for ((p, _), was) in changed.iter().zip(held) {
        crate::overlay(p, was);
    }
    if let Some(d) = after
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
    {
        return Err(format!(
            "with `{new}` in the place of `{old}` the program would be refused ({}:{}: {}): nothing is changed",
            d.file, d.line, d.message
        ));
    }
    Ok(edits)
}
