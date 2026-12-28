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
use crate::real::Real as _;
use crate::types::Told;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Words that say something to the language wherever they stand: no name
/// is one of them. (A word that says something in one place only, such as
/// `to`, is tried like any other: the program read again says whether it
/// can be a name where it would be written.)
pub const TAKEN: [&str; 79] = [
    "workflow", "task", "agent", "type", "enum", "fn", "rule", "tools", "api", "handlers",
    "signal", "policy", "team", "test", "use", "import", "public", "private", "let", "run", "call",
    "ask", "say", "wait", "fail", "ensure", "return", "yield", "if", "else", "match", "for", "in",
    "parallel", "repeat", "until", "start", "await", "spawn", "emit", "post", "expose", "access",
    "on", "notify", "retry", "abort", "escalate", "goal", "by", "check", "judge", "none", "true",
    "false", "Text", "Int", "Bool", "Url", "Audio", "Image", "Video", "Document", "Model3D",
    "File", "List", "Approval", "trait", "impl", "self", "Self", "result", "main", "not", "and",
    "quorum", "rubric", "break", "continue",
];

/// The words of the language that the compiler refuses as the name of
/// anything a program declares (a value, an input, an `fn`, an agent, a
/// workflow): a value, or a word inside an expression.
pub const NOT_A_NAME: [&str; 16] = [
    "true", "false", "none", "self", "Self", "if", "else", "match", "for", "in", "let", "fn",
    "return", "yield", "not", "and",
];

/// The words that begin a step: refused besides as the name of a value, an
/// input, an `fn` or the item of a loop, which a step could be read as. (A
/// workflow or an agent is named where a step cannot begin: `run ask(...)`.
/// The rest of `TAKEN` say something only where a declaration stands, and
/// a value may still be called `rule` or `policy`.)
pub const NOT_A_VALUE: [&str; 17] = [
    "task", "run", "call", "ask", "say", "wait", "fail", "ensure", "emit", "spawn", "await",
    "repeat", "until", "workflow", "agent", "break", "continue",
];

/// Those of [`NOT_A_VALUE`] that a value may be called all the same: what a
/// caller sends is named by its own words, `task` more often than any.
pub const A_VALUE_TOO: [&str; 3] = ["task", "agent", "workflow"];

/// A field's name as a program writes it: in quotes where it is no name of
/// the language's.
pub fn as_written(name: &str) -> String {
    let mut c = name.chars();
    let plain = c.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && c.all(|c| c.is_alphanumeric() || c == '_');
    match plain {
        true => name.to_string(),
        false => crate::recorded::quoted(name),
    }
}

/// Fields one after another, as a program writes them.
pub fn all_as_written<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.map(as_written).collect::<Vec<_>>().join(", ")
}

/// Whether a field may have this name, written in quotes where it is no name
/// of the language's: one the engine reads as a method of its own may not.
pub fn may_be_quoted(name: &str) -> bool {
    let engines = [
        crate::json::MARK,
        crate::maps::MARK,
        crate::span::MARK,
        "number:",
    ];
    !name.is_empty()
        && name.len() <= 200
        && !name.contains(char::is_control)
        && !engines.iter().any(|m| name.starts_with(m))
}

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
    /// A method, with whose it is: `trait Summary` (the trait's, and each
    /// type's that answers to it) or `type Lead`.
    Method(String, String),
    /// A field of a declared type.
    Field(String, String),
    /// A step of a workflow, by the name a test and the journal say it by
    /// (`task draft`, a workflow inside a workflow).
    Step(String, Option<(usize, usize)>),
    /// A figure of the team (`metric open_incidents: Int = 0`).
    Metric(String),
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
            "returns" | "fails" | "return" | "yield" | "with" | "provide" | "given"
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
                | "db"
                | "handlers"
                | "signal"
                | "rule"
                | "fn"
                | "test"
                | "eval"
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
pub(crate) struct Names {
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
    /// Whose each method of the program is, by its name: `trait Summary`,
    /// `type Lead`.
    families: HashMap<String, Vec<String>>,
    /// The figures the team keeps.
    metrics: HashSet<String>,
    /// The type of each name a workflow binds: by file, item and name.
    local_types: HashMap<(usize, usize, String), Vec<Type>>,
}

thread_local! {
    /// Each program as it last could be put together: what an editor is
    /// answered from while a line is half typed.
    static KEPT: std::cell::RefCell<HashMap<String, std::rc::Rc<Names>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// The program a file belongs to, as it is now. It is kept when it could
/// be put together, for `last`.
pub(crate) fn look(file: &Path) -> std::rc::Rc<Names> {
    let names = std::rc::Rc::new(Names::of(file));
    if names.report.file.is_some() {
        KEPT.with(|k| {
            k.borrow_mut().insert(names.program.clone(), names.clone());
        });
    }
    names
}

/// The program a file belongs to, as it last could be put together.
pub(crate) fn last(file: &Path) -> Option<std::rc::Rc<Names>> {
    let program = program_of(file).to_string_lossy().to_string();
    KEPT.with(|k| k.borrow().get(&program).cloned())
}

impl Names {
    /// The program put together, when it could be.
    pub(crate) fn file(&self) -> Option<&crate::ast::File> {
        self.report.file.as_ref()
    }

    /// The names an item binds, each with its type when it has one type
    /// wherever it is bound. The item is said by its name.
    pub(crate) fn bound_in(&self, item: &str) -> Vec<(String, Type)> {
        let mut blocks = vec![];
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            for (i, t) in first.toks.iter().enumerate() {
                if t.declares && word(&first.toks, i).is_some_and(|w| short(w) == short(item)) {
                    blocks.push((file, t.block));
                }
            }
        }
        let mut out: Vec<(String, Type)> = vec![];
        for ((file, block, name), known) in &self.local_types {
            let Some(t) = known.first() else { continue };
            if blocks.contains(&(*file, *block))
                && known.iter().all(|o| type_name(o) == type_name(t))
            {
                out.push((name.clone(), t.clone()));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The type of a name an item binds.
    pub(crate) fn bound(&self, item: &str, name: &str) -> Option<Type> {
        let all = self.bound_in(item);
        all.into_iter().find(|(n, _)| n == name).map(|(_, t)| t)
    }

    /// The type of a name, when every item that binds it agrees on it.
    pub(crate) fn bound_somewhere(&self, name: &str) -> Option<Type> {
        let mut found: Option<Type> = None;
        for ((_, _, n), known) in &self.local_types {
            if n != name {
                continue;
            }
            for t in known {
                match &found {
                    Some(f) if type_name(f) != type_name(t) => return None,
                    _ => found = Some(t.clone()),
                }
            }
        }
        found
    }

    /// The steps of the program, by the names a test says them by.
    pub(crate) fn steps(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            for i in 0..first.toks.len() {
                if let Some(w) = word(&first.toks, i).filter(|_| self.names_step(file, i)) {
                    if !out.iter().any(|o| o == w) {
                        out.push(w.to_string());
                    }
                }
            }
        }
        out
    }

    fn of(file: &Path) -> Names {
        let program = program_of(file).to_string_lossy().to_string();
        let ((report, reads), traces) =
            crate::traced(|| crate::types::reading(|| analyze::analyze(&program)));
        let mut declared = HashSet::new();
        let mut shapes = HashSet::new();
        let mut methods = HashSet::new();
        let mut families: HashMap<String, Vec<String>> = HashMap::new();
        let mut metrics = HashSet::new();
        if let Some(f) = &report.file {
            metrics.extend(
                f.team
                    .iter()
                    .flat_map(|t| t.metrics.iter().map(|m| m.name.clone())),
            );
            declared = crate::parser::declared_names(f);
            for t in &f.types {
                shapes.extend(t.variants.iter().map(|v| v.name.clone()));
            }
            let said = f.traits.iter().flat_map(|t| t.methods.iter());
            for d in f.fns.iter().chain(said) {
                if let Some(m) = &d.method {
                    methods.insert(m.name.clone());
                    let whose = match &m.by_trait {
                        Some(t) => format!("trait {t}"),
                        None => format!("type {}", m.of),
                    };
                    families.entry(m.name.clone()).or_default().push(whose);
                }
            }
            for t in &f.traits {
                for d in &t.methods {
                    let name = d
                        .method
                        .as_ref()
                        .map_or(short(&d.name), |m| m.name.as_str());
                    let name = name.rsplit('.').next().unwrap_or(name).to_string();
                    methods.insert(name.clone());
                    families
                        .entry(name)
                        .or_default()
                        .push(format!("trait {}", t.name));
                }
            }
            for all in families.values_mut() {
                all.sort();
                all.dedup();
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
            families,
            metrics,
            local_types: HashMap::new(),
        };
        for r in &names.reads {
            let (Told::Name, Some(ty)) = (r.what, &r.ty) else {
                continue;
            };
            let (file, line) = (r.line / crate::FILE_SPAN, r.line % crate::FILE_SPAN);
            let item = names
                .traces
                .get(file)
                .and_then(|t| t.first())
                .and_then(|s| s.toks.iter().find(|t| t.declares && t.tok.line == line))
                .map(|t| t.block);
            if let Some(block) = item {
                names
                    .local_types
                    .entry((file, block, r.name.clone()))
                    .or_default()
                    .push(ty.clone());
            }
        }
        names.loose = names.loose_keys();
        names.played = names.played_in();
        names
    }

    fn index(&self, file: &Path) -> Option<usize> {
        let want = file.real().unwrap_or(file.to_path_buf());
        self.report.files.iter().position(|f| {
            let p = Path::new(f);
            p.real().unwrap_or(p.to_path_buf()) == want
        })
    }

    fn src(&self, file: usize) -> &str {
        self.report.sources.get(file).map_or("", |s| s.as_str())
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
        if self.metric_at(file, k, i, &w) {
            return Ok((Symbol::Metric(w), a, b));
        }
        if k == 0 && self.names_step(file, i) && !before(toks, i, "->") {
            // Two steps of one name that no test says are two steps:
            // this one is renamed alone.
            let said = self.traces.iter().enumerate().any(|(f, t)| {
                t.first().is_some_and(|s| {
                    (0..s.toks.len())
                        .any(|j| word(&s.toks, j) == Some(w.as_str()) && self.says_step(f, j))
                })
            });
            let alone = (self.steps_named(&w) > 1 && !said).then_some((file, a));
            return Ok((Symbol::Step(w, alone), a, b));
        }
        if k == 0 && self.says_step(file, i) {
            // What an `ask` gives is its name and the step's at once.
            let asked: Vec<Item> = self.asks(&w);
            return match asked.as_slice() {
                [] => Ok((Symbol::Step(w, None), a, b)),
                [(f, scope)] => Ok((
                    Symbol::Local {
                        file: *f,
                        stretch: 0,
                        scope: *scope,
                        name: w,
                        of: None,
                    },
                    a,
                    b,
                )),
                _ => Err(format!(
                    "more than one step is named `{w}`: a test says a step by its name alone, and the server cannot tell which"
                )),
            };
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
                    self.call_at(file, k, i)
                        .map(|whose| (Symbol::Method(whose, w), a, b))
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
            let whose = self
                .said_in(file, i)
                .ok_or("this method is of a type the program does not declare")?;
            return Ok((Symbol::Method(whose, w), a, b));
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
        let served = self
            .report
            .file
            .as_ref()
            .and_then(|f| f.tools.iter().find(|e| !e.builtin && e.names.contains(&w)));
        if let Some(set) = served {
            return Err(if set.apis.is_empty() {
                format!(
                    "`{w}` is the name `{}` has for the tool where it is served: it is not the program's to change",
                    set.name
                )
            } else {
                format!(
                    "`{w}` is a tool of `{}`: the server does not rename a tool, which is said in `tools: [...]`, in `call`, in a policy and in tests",
                    set.name
                )
            });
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
        let ty = f.solid(ty);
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
            .filter(|r| r.what == Told::Field)
            .map(|r| r.line)
            .filter(|l| *l <= line && l / crate::FILE_SPAN == file)
            .max();
        let mut of: Vec<Option<String>> = self
            .reads
            .iter()
            .filter(|r| r.what == Told::Field && Some(r.line) == step && r.name == w)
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
        let test = j.is_some_and(|j| self.played.contains_key(&(file, j)));
        if !matches!(of.as_slice(), [Some(_)]) && (test || of.len() > 1) {
            // The value is a name of the run, or of the item: its type is
            // the one the workflow that holds it gave it.
            if let Some(t) = self.run_value(file, k, i) {
                let t = match t {
                    Type::Optional(inner) => *inner,
                    other => other,
                };
                return self.field_home(&type_name(&t), w).ok_or_else(|| {
                    format!("`.{w}` is not read here of a type the program declares")
                });
            }
        }
        if matches!(of.as_slice(), [] | [None]) && test {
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

    /// Where a step is given the name a test says it by: after `task` or
    /// `workflow` inside a workflow, or what an `ask` gives (`ask owner ->
    /// ok: Approval`).
    fn names_step(&self, file: usize, i: usize) -> bool {
        let toks = &self.traces[file][0].toks;
        let t = &toks[i];
        if t.full.is_some() || self.played.contains_key(&(file, i)) || after_dot(toks, i) {
            return false;
        }
        if i > 0 && matches!(word(toks, i - 1), Some("task" | "workflow")) {
            return word(toks, i).is_some();
        }
        before(toks, i, "->")
            && (0..i)
                .rev()
                .take_while(|j| toks[*j].tok.line == t.tok.line)
                .any(|j| word(toks, j) == Some("ask") && !after_dot(toks, j))
    }

    /// Where a test says a step by its name.
    fn says_step(&self, file: usize, i: usize) -> bool {
        let toks = &self.traces[file][0].toks;
        self.played.contains_key(&(file, i))
            && toks[i].full.is_none()
            && !after_dot(toks, i)
            && i > 0
            && matches!(word(toks, i - 1), Some("task" | "judge" | "answer" | "in"))
            // `task answer returns ...`: there `answer` is the step, not
            // the word that says one.
            && !self.says_step(file, i - 1)
    }

    /// The items whose `ask` gives a name.
    fn asks(&self, name: &str) -> Vec<Item> {
        let mut out = vec![];
        for (file, trace) in self.traces.iter().enumerate() {
            let Some(first) = trace.first() else { continue };
            for i in 0..first.toks.len() {
                if word(&first.toks, i) == Some(name)
                    && before(&first.toks, i, "->")
                    && self.names_step(file, i)
                {
                    out.push((file, self.at[file][i].scope));
                }
            }
        }
        out
    }

    /// How many steps of the program are given a name.
    fn steps_named(&self, name: &str) -> usize {
        self.traces
            .iter()
            .enumerate()
            .filter_map(|(file, t)| Some((file, t.first()?)))
            .map(|(file, s)| {
                (0..s.toks.len())
                    .filter(|i| word(&s.toks, *i) == Some(name) && self.names_step(file, *i))
                    .count()
            })
            .sum()
    }

    /// Whether an item binds a name itself.
    fn binds_name(&self, file: usize, scope: (usize, usize), name: &str) -> bool {
        let toks = &self.traces[file][0].toks;
        (0..toks.len()).any(|j| {
            self.at[file][j].scope == scope
                && word(toks, j) == Some(name)
                && (toks[j].binds || self.key_binds(file, j))
                && !(j > 0 && word(toks, j - 1) == Some("metric"))
        })
    }

    /// Whether a token is a figure of the team: where it is declared, or
    /// where it is read and nothing nearer has its name.
    fn metric_at(&self, file: usize, k: usize, i: usize, name: &str) -> bool {
        let s = &self.traces[file][k];
        let toks = &s.toks;
        if !self.metrics.contains(name)
            || word(toks, i) != Some(name)
            || toks[i].full.is_some()
            || after_dot(toks, i)
        {
            return false;
        }
        if k == 0 && i > 0 && word(toks, i - 1) == Some("metric") {
            return true;
        }
        if is(toks, i + 1, ":") || toks[i].binds || (k > 0 && toks[i].local && !toks[i].outer) {
            return false;
        }
        let at = if k == 0 { Some(i) } else { s.within };
        !at.is_some_and(|j| self.binds_name(file, self.at[file][j].scope, name))
    }

    /// In a test, the type of the value a `.field` is read of, when that
    /// value is a name of the run (`lead.company`, `lead.fact.source`).
    fn run_value(&self, file: usize, k: usize, i: usize) -> Option<Type> {
        let f = self.report.file.as_ref()?;
        let s = &self.traces[file][k];
        let toks = &s.toks;
        let mut chain = vec![];
        let mut j = i;
        while j >= 2 && after_dot(toks, j) {
            word(toks, j - 2)?;
            chain.push(j - 2);
            j -= 2;
        }
        let base = *chain.last()?;
        if after_dot(toks, base) || toks[base].full.is_some() {
            return None;
        }
        let at = if k == 0 { base } else { s.within? };
        let (home, scope) = match self.played.get(&(file, at)) {
            // In a test: a name of the run, read where the test is played.
            Some(run) => (*run)?,
            // In the program: a name its own item binds, and binds once
            // (a second `let`, or the `x` of `x => ...`, could be another).
            None => {
                let own = if k == 0 {
                    toks[base].local
                } else {
                    toks[base].local && toks[base].outer
                };
                let scope = self.at[file][at].scope;
                let name = word(toks, base)?;
                let first = &self.traces[file][0].toks;
                let bound = (0..first.len())
                    .filter(|j| {
                        self.at[file][*j].scope.0 == scope.0
                            && word(first, *j) == Some(name)
                            && (first[*j].binds || self.key_binds(file, *j))
                    })
                    .count();
                if !own || bound != 1 {
                    return None;
                }
                (file, scope)
            }
        };
        let known = self
            .local_types
            .get(&(home, scope.0, word(toks, base)?.to_string()))?;
        let mut t = known.first()?.clone();
        if !known.iter().all(|o| type_name(o) == type_name(&t)) {
            return None;
        }
        for idx in chain.iter().rev().skip(1) {
            let inner = f.solid(&t).clone();
            let d = f.type_decl(&type_name(&inner))?;
            t = d
                .fields
                .iter()
                .find(|(n, _)| Some(n.as_str()) == word(toks, *idx))?
                .1
                .clone();
        }
        Some(t)
    }

    /// Whose the method said at a token is: the trait's or the type's its
    /// `fn` is written in.
    fn said_in(&self, file: usize, i: usize) -> Option<String> {
        let toks = &self.traces[file][0].toks;
        let b = toks[i].block;
        let mut k = toks.iter().position(|t| t.block == b)?;
        while matches!(word(toks, k), Some("public" | "private")) {
            k += 1;
        }
        let head = word(toks, k)?;
        let (mut first, mut second, mut by) = (None, None, false);
        let mut j = k + 1;
        while j < toks.len() && !is(toks, j, "{") {
            if word(toks, j) == Some("for") {
                by = true;
            } else if toks[j].full.is_some() {
                let slot = if by { &mut second } else { &mut first };
                if slot.is_none() {
                    *slot = self.decl(file, &toks[j]);
                }
            }
            j += 1;
        }
        match (head, by) {
            ("trait", _) | ("impl", true) => first.map(|t| format!("trait {t}")),
            ("impl", false) => first.map(|t| format!("type {t}")),
            _ => None,
        }
    }

    /// Whose the method called at a token is, when the compiler knows one
    /// for every call of that name in its step.
    fn call_at(&self, file: usize, k: usize, i: usize) -> Result<String, String> {
        let toks = &self.traces[file][k].toks;
        let w = word(toks, i).unwrap_or("");
        let line = toks[i].tok.line + file * crate::FILE_SPAN;
        let step = self
            .reads
            .iter()
            .filter(|r| r.what == Told::Method)
            .map(|r| r.line)
            .filter(|l| *l <= line && l / crate::FILE_SPAN == file)
            .max();
        let mut of: Vec<&str> = self
            .reads
            .iter()
            .filter(|r| r.what == Told::Method && Some(r.line) == step && r.name == w)
            .filter_map(|r| r.of.as_deref())
            .collect();
        of.sort();
        of.dedup();
        if of.len() != 1 {
            // The value is a name its item binds: the method is its type's.
            let whose = self.run_value(file, k, i).and_then(|t| {
                let name = type_name(&t);
                let base = name.split('<').next()?.trim_end_matches('?').to_string();
                let f = self.report.file.as_ref()?;
                let m = f
                    .fns
                    .iter()
                    .filter_map(|d| d.method.as_ref())
                    .find(|m| m.of == base && m.name == w)?;
                Some(match &m.by_trait {
                    Some(t) => format!("trait {t}"),
                    None => format!("type {}", m.of),
                })
            });
            if let Some(whose) = whose {
                return Ok(whose);
            }
        }
        match (of.as_slice(), self.families.get(w).map(Vec::as_slice)) {
            ([one], _) => Ok(one.to_string()),
            ([], Some([one])) => Ok(one.clone()),
            ([], _) => Err(format!(
                "`.{w}(...)` is called here of a value whose type the compiler does not say, and more than one type has a method `{w}`: the server cannot tell which"
            )),
            _ => Err(format!(
                "this step calls `.{w}(...)` of more than one type: name one of the values with `let` first, so each is told apart"
            )),
        }
    }

    /// The types a method is one of: the type itself, or every type that
    /// answers to the trait.
    fn owners(&self, whose: &str) -> Vec<String> {
        let Some(f) = &self.report.file else {
            return vec![];
        };
        match whose.split_once(' ') {
            Some(("trait", t)) => f
                .fns
                .iter()
                .filter_map(|d| d.method.as_ref())
                .filter(|m| m.by_trait.as_deref() == Some(t))
                .map(|m| m.of.clone())
                .collect(),
            Some((_, x)) => vec![x.to_string()],
            None => vec![],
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
                    if let Symbol::Local {
                        file: f,
                        stretch: 0,
                        scope,
                        name,
                        ..
                    } = sym
                    {
                        // What an `ask` gives, said by a test as a step.
                        if k == 0
                            && w == name
                            && self.says_step(file, i)
                            && self.asks(name).contains(&(*f, *scope))
                        {
                            out.push(place(file, a, b, false));
                            continue;
                        }
                    }
                    match sym {
                        Symbol::Step(name, alone) => {
                            if k == 0 && w == name && alone.is_none_or(|at| at == (file, a)) {
                                let names = self.names_step(file, i) && !before(toks, i, "->");
                                if names || self.says_step(file, i) {
                                    out.push(place(file, a, b, names));
                                }
                            }
                        }
                        Symbol::Metric(name) => {
                            if self.metric_at(file, k, i, name) {
                                let declares =
                                    k == 0 && i > 0 && word(toks, i - 1) == Some("metric");
                                out.push(place(file, a, b, declares));
                            }
                        }
                        Symbol::Decl(name) => {
                            for (n, a, b) in self.named(file, t) {
                                if &n == name {
                                    let at_home = self.home(name) == Some((file, t.tok.line))
                                        && self.shapes.contains(name);
                                    out.push(place(file, a, b, t.declares || at_home));
                                }
                            }
                        }
                        Symbol::Method(whose, name) => {
                            if w != name || t.full.is_some() {
                                continue;
                            }
                            let said =
                                k == 0 && i > 0 && word(toks, i - 1) == Some("fn") && !t.declares;
                            let mine = if said {
                                self.said_in(file, i).as_ref() == Some(whose)
                            } else {
                                after_dot(toks, i)
                                    && is(toks, i + 1, "(")
                                    && self.call_at(file, k, i).as_ref() == Ok(whose)
                            };
                            if mine {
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
        let step = match sym {
            Symbol::Step(name, None) => Some(name),
            Symbol::Local {
                name, stretch: 0, ..
            } if !self.asks(name).is_empty() => Some(name),
            _ => None,
        };
        if let Some(name) = step {
            if self.steps_named(name) > 1 {
                for (file, trace) in self.traces.iter().enumerate() {
                    let Some(first) = trace.first() else { continue };
                    for (i, t) in first.toks.iter().enumerate() {
                        if word(&first.toks, i) == Some(name.as_str()) && self.says_step(file, i) {
                            return Some(format!(
                                "{}:{}: a test says the step `{name}` by its name alone, and more than one step has that name: the server cannot tell which is meant",
                                self.report.files[file], t.tok.line
                            ));
                        }
                    }
                }
            }
        }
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
            | Symbol::Method(_, name)
            | Symbol::Step(name, _)
            | Symbol::Metric(name)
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
            Symbol::Step(..) => {
                if self.steps_named(new) > 0 {
                    return Some(format!("a step is already named `{new}`"));
                }
            }
            Symbol::Metric(_) => {
                if self.metrics.contains(new) {
                    return Some(format!("the team already keeps a `{new}`"));
                }
                if places.iter().any(clash) {
                    return Some(format!(
                        "`{new}` is already a name where `{old}` is read: one would be taken for the other"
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
            Symbol::Method(whose, _) => {
                if crate::generic::language_method(new) {
                    return Some(format!("`.{new}(...)` is the language's own"));
                }
                // A type has one method of a name: its own, or one a trait
                // it answers to says.
                let owners = self.owners(whose);
                let theirs = self.report.file.iter().flat_map(|f| f.fns.iter());
                let taken = theirs
                    .filter_map(|d| d.method.as_ref())
                    .find(|m| m.name == new && owners.contains(&m.of));
                if let Some(m) = taken {
                    return Some(format!("{} already has a method `{new}`", short(&m.of)));
                }
                let said = self
                    .families
                    .get(new)
                    .is_some_and(|all| all.contains(whose));
                if said {
                    return Some(format!("`{}` already has a method `{new}`", short(whose)));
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
/// `main.leash` or a `workspace.leash`, or the file alone.
pub fn program_of(file: &Path) -> PathBuf {
    crate::program_of(file)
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

/// Why a name is not renamed while the program cannot be put together.
const UNREADABLE: &str = "the program cannot be read as it is: fix its errors, then rename";

/// A message with every word `from` written `to`.
fn swap(message: &str, from: &str, to: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = message;
    while let Some(at) = rest.find(from) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + from.len()..].chars().next();
        out.push_str(&rest[..at]);
        if before.is_some_and(part) || after.is_some_and(part) {
            out.push_str(from);
        } else {
            out.push_str(to);
        }
        rest = &rest[at + from.len()..];
    }
    out.push_str(rest);
    out
}

impl Names {
    /// Put together, every file read: what a rename needs, errors or not.
    fn readable(&self) -> bool {
        self.report.file.is_some()
            && self.traces.len() == self.report.files.len()
            && self.report.sources.len() == self.report.files.len()
    }

    /// Why the program's errors keep this name as it is, if they do. A
    /// name the compiler finds by its path or in its item is found in a
    /// program with errors as well, and is renamed where no file it is
    /// written in has an error. A field or a method is found by the types
    /// of the values it is read of, which an error leaves unknown: it waits
    /// for a program with no error.
    fn blocked(&self, sym: &Symbol, idx: usize) -> Option<String> {
        let errors: Vec<&analyze::Diagnostic> = self
            .report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        if errors.is_empty() {
            return None;
        }
        if matches!(sym, Symbol::Field(..) | Symbol::Method(..)) {
            return Some(
                "a field or a method is renamed once the program has no error: fix them first"
                    .into(),
            );
        }
        let mut files: Vec<usize> = self.places(sym).iter().map(|p| p.file).collect();
        files.push(idx);
        for f in files {
            let name = self.report.files.get(f)?;
            if let Some(d) = errors.iter().find(|d| &d.file == name) {
                let shown = Path::new(name)
                    .file_name()
                    .map_or(name.clone(), |n| n.to_string_lossy().to_string());
                return Some(format!(
                    "{shown} has an error (line {}): fix it, then rename",
                    d.line
                ));
            }
        }
        None
    }
}

/// What the name an item binds at a place is, for an editor's hover: the
/// name with its type, and what gives it (`the result of task `draft``).
/// `None` for a name that is not one an item binds.
pub fn describe(file: &Path, line: usize, character: usize) -> Option<String> {
    let (names, idx, off) = at(file, line, character).ok()?;
    let (sym, ..) = names.symbol(idx, off).ok()?;
    let Symbol::Local {
        file: home,
        scope,
        name,
        of,
        ..
    } = &sym
    else {
        return None;
    };
    let places = names.places(&sym);
    let decl = places.iter().find(|p| p.declares)?;
    let src = names.src(decl.file);
    let line_start = src[..decl.start].rfind('\n').map_or(0, |n| n + 1);
    let line_end = src[decl.end..]
        .find('\n')
        .map_or(src.len(), |n| decl.end + n);
    let before_it = src[line_start..decl.start].trim();
    let after_it = src[decl.end..line_end].trim();
    // Its type: as the compiler read it, or else as it is written.
    let known = names
        .local_types
        .get(&(*home, scope.0, name.clone()))
        .and_then(|all| {
            let t = all.first()?;
            all.iter()
                .all(|o| type_name(o) == type_name(t))
                .then(|| type_name(t))
        });
    let f = names.report.file.as_ref();
    // An input: given by name by others (`of`), or written in the header
    // of its item.
    let first = &names.traces.get(decl.file)?.first()?.toks;
    let header = first
        .iter()
        .position(|t| t.tok.start == decl.start)
        .and_then(|i| names.at.get(decl.file)?.get(i))
        .filter(|at| at.header)
        .and_then(|at| names.owner(decl.file, at.scope));
    let owner = of.clone().or(header);
    let input = owner.as_deref().and_then(|owner| {
        let f = f?;
        let params = f
            .workflows
            .iter()
            .find(|w| w.name == owner)
            .map(|w| (if w.from_task { "task" } else { "workflow" }, &w.params))
            .or_else(|| {
                f.fns
                    .iter()
                    .find(|d| d.name == owner)
                    .map(|d| ("fn", &d.params))
            })
            .or_else(|| {
                f.rules
                    .iter()
                    .find(|d| d.name == owner)
                    .map(|d| ("rule", &d.params))
            })
            .or_else(|| {
                f.agents
                    .iter()
                    .find(|d| d.name == owner)
                    .map(|d| ("agent", &d.params))
            })?;
        let p = params.1.iter().find(|p| &p.name == name)?;
        Some((params.0, owner, type_name(&p.ty)))
    });
    let written = after_it.strip_prefix(':').map(|rest| {
        let mut depth = 0i32;
        let end = rest
            .char_indices()
            .find(|&(_, c)| {
                match c {
                    '<' | '(' | '[' => depth += 1,
                    '>' | ')' | ']' if depth > 0 => depth -= 1,
                    _ => {}
                }
                depth == 0 && matches!(c, '=' | '{' | ',' | ')')
            })
            .map_or(rest.len(), |(k, _)| k);
        rest[..end].trim().to_string()
    });
    let ty = known
        .or_else(|| input.as_ref().map(|i| i.2.clone()))
        .or(written.filter(|w| !w.is_empty()));
    // What gives it, read from the step that binds it.
    let step = |text: &str| -> String {
        let text = text.trim();
        let mut w = text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'));
        let first = w.next().unwrap_or("");
        let second = w.find(|x| !x.is_empty()).unwrap_or("");
        match first {
            "task" => format!("the result of task `{second}`"),
            "run" | "start" | "await" => format!("the result of `{first} {second}`"),
            "call" => format!("what the tool `{second}` returns"),
            "ask" => format!("the answer to `ask {second}`"),
            "" => "a value this item gives a name to".to_string(),
            _ => format!("the value of `{}`", text.trim_end_matches('{').trim()),
        }
    };
    let word_before = before_it
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-' || c == '>'))
        .next()
        .unwrap_or("");
    let what = if let Some((kind, owner, _)) = &input {
        format!("an input of {kind} `{}`", short(owner))
    } else if word_before == "let" {
        "a `let`".to_string()
    } else if word_before == "for" {
        "the item of a `for`".to_string()
    } else if before_it.ends_with("->") {
        step(before_it.trim_end_matches("->"))
    } else if after_it.starts_with("=>") {
        "what a `match` arm (or a `=>`) gives a name to".to_string()
    } else if let Some((_, rest)) = after_it
        .split_once('=')
        .filter(|_| after_it.starts_with(':'))
    {
        step(rest)
    } else {
        "a value this item gives a name to".to_string()
    };
    let shown = match ty {
        Some(t) => format!("{name}: {t}"),
        None => name.clone(),
    };
    Some(format!("```leash\n{shown}\n```\n{what}"))
}

/// Whether the name at a place can be given another: where it stands, or
/// why not.
pub fn renamable(file: &Path, line: usize, character: usize) -> Result<Spot, String> {
    let (names, idx, off) = at(file, line, character)?;
    if !names.readable() {
        return Err(UNREADABLE.into());
    }
    let (sym, start, end) = names.symbol(idx, off)?;
    if let Some(why) = names.blocked(&sym, idx) {
        return Err(why);
    }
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
    if !names.readable() {
        return Err(UNREADABLE.into());
    }
    let (sym, ..) = names.symbol(idx, off)?;
    if let Some(why) = names.blocked(&sym, idx) {
        return Err(why);
    }
    let places = names.places(&sym);
    let old = match &sym {
        Symbol::Decl(n) => short(n).to_string(),
        Symbol::Local { name, .. }
        | Symbol::Given { name, .. }
        | Symbol::Method(_, name)
        | Symbol::Step(name, _)
        | Symbol::Metric(name)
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
    if let Symbol::Method(whose, name) = &sym {
        // A call the compiler could not say the type of: it may be this
        // method, and would be left behind.
        for (f, trace) in names.traces.iter().enumerate() {
            for (k, s) in trace.iter().enumerate() {
                for (i, t) in s.toks.iter().enumerate() {
                    let called = word(&s.toks, i) == Some(name.as_str())
                        && after_dot(&s.toks, i)
                        && is(&s.toks, i + 1, "(");
                    if !called {
                        continue;
                    }
                    if let Err(why) = names.call_at(f, k, i) {
                        return Err(format!(
                            "{}:{}: {why} ({} is one of them)",
                            names.report.files[f],
                            t.tok.line,
                            short(whose)
                        ));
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
    let mut edits = edits;
    // A set of tools is named in the lock too, before each tool it holds
    // (`"web.fetch_page"`): the lock follows, or the tools would no
    // longer be the ones a person looked at.
    let mut lock: Option<(String, String)> = None;
    let is_set = |name: &str| {
        let f = names.report.file.as_ref();
        f.is_some_and(|f| {
            f.tools
                .iter()
                .any(|e| e.name == name && !e.builtin && !e.hub)
        })
    };
    if let Symbol::Decl(name) = sym.clone() {
        let root = Path::new(&names.program);
        let root = if root.is_dir() {
            root.to_path_buf()
        } else {
            root.parent().unwrap_or(Path::new(".")).to_path_buf()
        };
        let path = root.join(crate::tools_lock::FILE);
        if let (true, Ok(text)) = (is_set(&name), crate::read_source(&path)) {
            let file = path.to_string_lossy().to_string();
            let key = format!("\"{name}.");
            let from = name.len() - short(&name).len();
            for (at, _) in text.match_indices(&key) {
                let start = at + 1 + from;
                let end = at + 1 + name.len();
                let begin = text[..start].rfind('\n').map_or(0, |n| n + 1);
                let units = |to: usize| text[begin..to].chars().map(char::len_utf16).sum();
                edits.push(Edit {
                    at: Spot {
                        file: file.clone(),
                        line: text[..start].matches('\n').count(),
                        from: units(start),
                        to: units(end),
                        start,
                        end,
                        declares: false,
                    },
                    text: new.to_string(),
                });
            }
            lock = Some((file, text));
        }
    }
    // Tried before it is given.
    let mut changed: Vec<(PathBuf, String)> = vec![];
    let texts = names.report.files.iter().enumerate();
    let texts = texts.map(|(f, name)| (name.clone(), names.src(f).to_string()));
    for (name, mut text) in texts.chain(lock) {
        let mut mine: Vec<&Edit> = edits.iter().filter(|e| e.at.file == name).collect();
        mine.sort_by_key(|e| std::cmp::Reverse(e.at.start));
        for e in &mine {
            text.replace_range(e.at.start..e.at.end, &e.text);
        }
        if !mine.is_empty() {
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
    // The errors the program had are still there, the name in them
    // changed: only one it did not have refuses the rename.
    let had: Vec<(String, usize, String)> = names
        .report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.file.clone(), d.line, d.message.clone()))
        .collect();
    if let Some(d) = after.diagnostics.iter().find(|d| {
        d.severity == Severity::Error
            && !had
                .iter()
                .any(|(f, l, m)| *f == d.file && *l == d.line && *m == swap(&d.message, new, &old))
    }) {
        return Err(format!(
            "with `{new}` in the place of `{old}` the program would be refused ({}:{}: {}): nothing is changed",
            d.file, d.line, d.message
        ));
    }
    Ok(edits)
}
