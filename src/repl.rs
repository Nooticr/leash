//! `leash repl`: lines of Leash read one at a time, each worked out at
//! once, as `python`, `node` or `ghci` do. An expression is printed with its
//! type, a `let` names a value for the lines after it, and an `fn`, a `type`
//! or an `enum` is kept for them.
//!
//! Nothing is evaluated here by a second interpreter: each line is written
//! into a program (the program the session was started on, the session's
//! declarations, then a workflow that binds the line's value), and that
//! program is held to the compiler's every rule, as `leash check` would
//! hold it. The value is then worked out by the engine's own evaluator,
//! with a host that reaches nothing: no model, no tool, no person.

use crate::ast::AgentDecl;
use crate::ast::{Step, Type};
use crate::expr::type_name;
use crate::host::{Call, Host, ToolSpec, Turn, TurnRequest};
use crate::lexer::{lex, Tok};
use crate::real::Real as _;
use crate::Program;
use serde_json::Value;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

/// The workflow each line is written into, and the name its value is bound
/// to there: names no program writes.
const WRAP: &str = "repl_line__";
const IT: &str = "it__";

const HELP: &str = "Type an expression to see its value and its type, `let name = value` to
name a value for the lines after it, or a declaration (`fn`, `type`, `enum`,
`trait`, `impl`, `rule`) to keep it; declaring a name again replaces it.
Lines go on while a bracket or a \"\"\" is open.

  :type <expr>    the type of an expression, without working it out
  :list           what is declared and bound
  :load <file>    the declarations of a .leash file
  :reset          forget every declaration and value of the session
  :help           this
  :quit           leave (Ctrl-D does too)

Nothing here reaches a model, a tool or a person: a task, a workflow, an
`ask` or a `call` is played with `leash run`.";

/// Words that begin a declaration at the top of a file, when a name (or a
/// brace) follows them.
const DECLARES: [&str; 27] = [
    "fn", "type", "enum", "trait", "impl", "public", "rule", "rules", "rubric", "workflow", "task",
    "agent", "signal", "notes", "queue", "lock", "use", "test", "eval", "team", "failures",
    "oauth", "basic", "digest", "aws", "oci", "around",
];

/// Steps that reach outside: a model, a tool, a person, another run.
const REACHES: [&str; 15] = [
    "run", "call", "ask", "task", "follow", "emit", "wait", "post", "spawn", "start", "await",
    "hold", "undo", "listen", "stages",
];

/// Steps that only mean something inside a workflow.
const STEPS: [&str; 12] = [
    "say", "return", "yield", "fail", "ensure", "for", "repeat", "break", "continue", "parallel",
    "race", "stop",
];

/// The program a session was started on.
struct Base {
    /// As it was named: a folder or a file.
    path: String,
    /// The file the session's lines are written after.
    entry: PathBuf,
    text: String,
}

/// A declaration of the session.
struct Decl {
    /// What a declaration of the same name replaces: `fn:double`.
    key: String,
    text: String,
}

/// A name a `let` of the session gave a value to.
struct Bound {
    name: String,
    ty: Option<Type>,
    value: Value,
    /// The `let` as it was written: read again when its type cannot be
    /// written as an input of the workflow.
    text: String,
}

/// Which lines of the written program came from where.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Base,
    Decl(usize),
    New,
    Wrapper,
    Replay(usize),
    Input,
}

struct Written {
    src: String,
    /// First and last line (from 1) of each part.
    parts: Vec<(usize, usize, Part)>,
}

impl Written {
    fn push(&mut self, text: &str, part: Part) {
        let from = self.src.lines().count() + 1;
        self.src.push_str(text);
        if !self.src.ends_with('\n') {
            self.src.push('\n');
        }
        let to = self.src.lines().count();
        self.parts.push((from, to.max(from), part));
    }

    fn part_of(&self, line: usize) -> Option<(Part, usize)> {
        self.parts
            .iter()
            .find(|(a, b, _)| (*a..=*b).contains(&line))
            .map(|(a, _, p)| (*p, line - a))
    }
}

/// What reaching outside was asked for, by the evaluator.
#[derive(Default)]
struct Nowhere {
    reached: Option<String>,
}

impl Host for Nowhere {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let _ = req;
        self.reached = Some("a model".into());
        Err("no model here".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        crate::host::open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        self.reached = Some(format!("the tool `{full}`"));
        Err(format!("`{full}` cannot be called here"))
    }
    fn judge(&mut self, a: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        self.reached = Some(format!("the judge `{}`", a.name));
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn needs_run(what: &str) -> String {
    format!(
        "{what}, which needs `leash run`: the REPL calls no model, no tool and no person, and works out only what the engine computes itself"
    )
}

/// What a step that reaches outside does, said for `needs_run`.
fn reaching(word: &str) -> String {
    match word {
        "run" | "spawn" | "start" | "await" => format!("`{word}` plays a task or a workflow"),
        "call" | "follow" => format!("`{word}` calls a tool"),
        "ask" => "`ask` puts a question to a person".into(),
        "task" => "a `task` is done by a model".into(),
        "wait" => "`wait` waits on time or a signal".into(),
        "listen" => "`listen` waits for signals".into(),
        "stages" => "`stages` are played one after the other".into(),
        "hold" => "`hold` waits for a lock that other runs take".into(),
        "undo" => "`undo` is played when a workflow fails".into(),
        _ => format!("`{word}` reaches outside the engine"),
    }
}

/// Whether the text is not finished yet: a bracket open, or a text opened
/// with three quotes and not closed.
pub fn open(text: &str) -> bool {
    match lex(text) {
        Err(e) => e.contains("three quotes"),
        Ok(toks) => {
            let mut depth = 0i64;
            for t in &toks {
                match t.tok {
                    Tok::Sym("{" | "(" | "[") => depth += 1,
                    Tok::Sym("}" | ")" | "]") => depth -= 1,
                    _ => {}
                }
            }
            depth > 0
        }
    }
}

/// The words a text begins with, as the lexer reads them (comments and
/// blank lines skipped).
fn words(text: &str) -> Vec<Tok> {
    lex(text)
        .map(|t| {
            t.into_iter()
                .map(|t| t.tok)
                .filter(|t| !matches!(t, Tok::Eof))
                .collect()
        })
        .unwrap_or_default()
}

fn ident(t: Option<&Tok>) -> Option<&str> {
    match t {
        Some(Tok::Ident(s)) => Some(s),
        _ => None,
    }
}

/// What a declaration replaces when it is written again: `fn:double`.
/// None for a text that is no declaration.
fn decl_key(text: &str) -> Option<String> {
    let toks = words(text);
    let mut i = 0;
    if ident(toks.first()) == Some("public") {
        i = 1;
    }
    let kw = ident(toks.get(i))?;
    if !DECLARES.contains(&kw) || kw == "public" {
        return None;
    }
    let next = toks.get(i + 1);
    let named = match next {
        Some(Tok::Ident(n)) => n.clone(),
        Some(Tok::Str(s)) => s.clone(),
        Some(Tok::Sym("{" | "<" | "(")) if matches!(kw, "team" | "impl") => String::new(),
        _ => return None,
    };
    Some(match kw {
        "type" | "enum" | "trait" => format!("type:{named}"),
        "fn" | "rule" => format!("fn:{named}"),
        "impl" => {
            // `impl Summary for Lead`: the words up to its brace.
            let all: Vec<String> = toks[i..]
                .iter()
                .take_while(|t| !matches!(t, Tok::Sym("{")))
                .map(|t| match t {
                    Tok::Ident(s) => s.clone(),
                    Tok::Sym(s) => s.to_string(),
                    _ => String::new(),
                })
                .collect();
            all.join(" ")
        }
        other => format!("{other}:{named}"),
    })
}

/// `let name = value` or `let name: Type = value`: the name, the type as
/// written, the value as written.
fn split_let(text: &str) -> Option<(String, Option<String>, String)> {
    let rest = text.trim_start().strip_prefix("let")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty() || !name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    let rest = rest[end..].trim_start();
    let (ty, rest) = match rest.strip_prefix(':') {
        Some(r) => {
            // The type ends at the `=` that is not part of `==`, `=>`, `<=`...
            let b = r.as_bytes();
            let at = (0..b.len()).find(|&i| {
                b[i] == b'='
                    && b.get(i + 1) != Some(&b'=')
                    && b.get(i + 1) != Some(&b'>')
                    && (i == 0 || !matches!(b[i - 1], b'<' | b'>' | b'!' | b'='))
            })?;
            (Some(r[..at].trim().to_string()), &r[at..])
        }
        None => (None, rest),
    };
    let value = rest.strip_prefix('=')?;
    if value.starts_with('=') {
        return None;
    }
    Some((name.to_string(), ty, value.trim().to_string()))
}

/// Whether a value of this type can be handed to the workflow as an input,
/// its type written out.
fn writable(t: &Type) -> bool {
    match t {
        Type::Named(n) => !n.is_empty() && !n.starts_with('{') && !n.contains('<'),
        Type::Param(_) | Type::Agent | Type::Approval => false,
        Type::Optional(_) if t.is_nothing() => false,
        Type::Optional(i) | Type::List(i) | Type::Map(i) => writable(i),
        Type::Tuple(parts) => parts.iter().all(writable),
        _ => true,
    }
}

/// A value as Leash writes it: texts quoted, records with their fields,
/// a shape of an enum with its name.
pub fn show(v: &Value) -> String {
    match v {
        Value::Null => "none".into(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(show).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(m)
            if m.len() == 2
                && m.get("agent").is_some_and(Value::is_string)
                && m.get("given").is_some_and(Value::is_object) =>
        {
            crate::expr::text(v)
        }
        Value::Object(m) => {
            let fields = |skip: Option<&str>| {
                m.iter()
                    .filter(|(k, _)| Some(k.as_str()) != skip)
                    .map(|(k, v)| format!("{k}: {}", show(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            match m.get("is").and_then(Value::as_str) {
                Some(shape) if shape.starts_with(char::is_uppercase) => {
                    if m.len() == 1 {
                        shape.to_string()
                    } else {
                        format!("{shape}({})", fields(Some("is")))
                    }
                }
                _ => format!("{{{}}}", fields(None)),
            }
        }
        other => other.to_string(),
    }
}

/// One session.
pub struct Session {
    base: Option<Base>,
    decls: Vec<Decl>,
    bound: Vec<Bound>,
}

/// What one line came to.
enum Came {
    Value(Value, Option<Type>),
    Type(Option<Type>),
}

impl Session {
    /// A session on the program at `path`, or on none.
    pub fn new(path: Option<&str>) -> Result<Session, String> {
        let base = match path {
            None => None,
            Some(path) => {
                let p = Path::new(path);
                if crate::workspace::is_workspace(path) {
                    return Err(format!(
                        "leash repl: {path} is a workspace: name one of its members"
                    ));
                }
                let entry = if p.is_dir() {
                    p.join("main.leash")
                } else {
                    p.to_path_buf()
                };
                if !entry.is_file() {
                    return Err(format!(
                        "leash repl: no program at {path} (no {})",
                        entry.display()
                    ));
                }
                // The program as it is must hold, before anything is added.
                Program::load(path)
                    .map_err(|errs| crate::analyze::refusal(path, &errs).refusal_text())?;
                let text =
                    crate::read_source(&entry).map_err(|e| format!("{}: {e}", entry.display()))?;
                Some(Base {
                    path: path.to_string(),
                    entry,
                    text,
                })
            }
        };
        Ok(Session {
            base,
            decls: vec![],
            bound: vec![],
        })
    }

    /// The names Tab completes: what the session bound and declared, and
    /// the program's own declarations.
    fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.bound.iter().map(|b| b.name.clone()).collect();
        v.extend(
            self.decls
                .iter()
                .filter_map(|d| d.key.split_once(':').map(|(_, n)| n.to_string())),
        );
        if self.base.is_some() {
            if let Ok((program, _)) = self.compile(&self.write(None, None, None)) {
                let f = &program.file;
                let ok = |n: &str| !n.contains(['<', '#', '{']) && n != WRAP && n != IT;
                v.extend(f.fns.iter().map(|d| d.name.clone()).filter(|n| ok(n)));
                v.extend(f.types.iter().map(|d| d.name.clone()).filter(|n| ok(n)));
                v.extend(f.workflows.iter().map(|w| short(&w.name)).filter(|n| ok(n)));
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// The program the session was started on, as it was named.
    pub fn program(&self) -> Option<&str> {
        self.base.as_ref().map(|b| b.path.as_str())
    }

    /// The program for a line: the session's base, its declarations (one
    /// left out, one added), and the workflow the line is bound in.
    fn write(
        &self,
        skip: Option<usize>,
        new: Option<&str>,
        line: Option<(&str, Option<&str>)>,
    ) -> Written {
        let mut w = Written {
            src: String::new(),
            parts: vec![],
        };
        if let Some(b) = &self.base {
            w.push(&b.text, Part::Base);
        }
        for (i, d) in self.decls.iter().enumerate() {
            if Some(i) != skip {
                w.push(&d.text, Part::Decl(i));
            }
        }
        if let Some(n) = new {
            w.push(n, Part::New);
        }
        let inputs: Vec<String> = self
            .bound
            .iter()
            .filter_map(|b| {
                let t = b.ty.as_ref().filter(|t| writable(t))?;
                Some(format!("{}: {}", b.name, type_name(t)))
            })
            .collect();
        w.push(
            &format!("workflow {WRAP}({}) -> Int {{", inputs.join(", ")),
            Part::Wrapper,
        );
        for (i, b) in self.bound.iter().enumerate() {
            if !b.ty.as_ref().is_some_and(writable) {
                w.push(&b.text, Part::Replay(i));
            }
        }
        if let Some((expr, ty)) = line {
            let head = match ty {
                Some(t) => format!("let {IT}: {t} = "),
                None => format!("let {IT} = "),
            };
            w.push(&format!("{head}{expr}"), Part::Input);
        }
        w.push("return 0\n}", Part::Wrapper);
        w
    }

    /// The written program, held to the compiler; with the type the line's
    /// value was found to have.
    fn compile(&self, w: &Written) -> Result<(Program, Option<Type>), Vec<String>> {
        let (made, reads) = crate::types::reading(|| match &self.base {
            None => Program::parse(&w.src),
            Some(b) => {
                crate::overlay(&b.entry, Some(w.src.clone()));
                let made = Program::load(&b.path);
                crate::overlay(&b.entry, None);
                made
            }
        });
        let program = made?;
        let ty = reads
            .iter()
            .rev()
            .find(|r| r.what == crate::types::Told::Name && r.name == IT)
            .and_then(|r| r.ty.clone());
        Ok((program, ty))
    }

    /// The compiler's refusal, each error at the line the person wrote,
    /// with a mark under what it is about where the message names it.
    fn refusal(&self, w: &Written, input: &str, errs: &[String]) -> String {
        let mut out = vec![];
        for e in errs {
            let (file, line, msg) = where_of(e);
            let ours = match (&self.base, file.as_deref()) {
                (None, _) => true,
                (Some(_), None) => true,
                (Some(b), Some(f)) => same_file(f, &b.entry),
            };
            let part = if ours { w.part_of(line) } else { None };
            match part {
                Some((Part::Input | Part::New, at)) => {
                    let text = input.lines().nth(at).unwrap_or("");
                    out.push(format!("error: {msg}"));
                    if !text.trim().is_empty() {
                        out.push(format!("  | {text}"));
                        let found = crate::fault::within(text, &msg)
                            .or_else(|| crate::analyze::quoted_columns(text, &msg));
                        if let Some((from, to)) = found {
                            out.push(format!(
                                "  | {}{}",
                                " ".repeat(from - 1),
                                "^".repeat((to - from).max(1))
                            ));
                        }
                    }
                }
                Some((Part::Decl(i), at)) => {
                    let d = &self.decls[i];
                    let first = d.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                    out.push(format!(
                        "error: in `{}` (declared earlier): {msg}",
                        first.trim()
                    ));
                    if let Some(text) = d.text.lines().nth(at) {
                        out.push(format!("  | {text}"));
                    }
                }
                Some((Part::Replay(i), _)) => {
                    out.push(format!(
                        "error: in `{}` (bound earlier): {msg}",
                        self.bound[i].text.trim()
                    ));
                }
                Some((Part::Base, _)) => {
                    let b = self.base.as_ref().expect("a base");
                    out.push(format!("error: {}:{line}: {msg}", b.entry.display()));
                }
                Some((Part::Wrapper, _)) | None if file.is_some() && line > 0 => {
                    out.push(format!("error: {}:{line}: {msg}", file.unwrap_or_default()))
                }
                // What is typed is followed by a line of its own here, which
                // whoever typed it does not see.
                _ => out.push(format!(
                    "error: {}",
                    msg.replace("found `return`", "found the end of the line")
                )),
            }
        }
        out.join("\n")
    }

    /// The line's value worked out by the engine's evaluator, in the
    /// program the compiler passed. The names the session bound are its
    /// inputs.
    fn evaluate(&self, program: &Program) -> Result<Value, String> {
        let wf = program
            .file
            .workflows
            .iter()
            .find(|w| w.name == WRAP)
            .ok_or("the line was not read as a value")?;
        let mut vars = serde_json::Map::new();
        for b in &self.bound {
            vars.insert(b.name.clone(), b.value.clone());
        }
        let mut host = Nowhere::default();
        let mut last = Value::Null;
        for step in &wf.body.steps {
            match step {
                Step::Let(name, e, _, ty) => {
                    let mut v = crate::testing::eval_with(
                        &program.file,
                        e,
                        &Value::Object(vars.clone()),
                        &mut host,
                    )
                    .map_err(|why| match host.reached.take() {
                        Some(what) => needs_run(&format!("it calls {what}")),
                        None => why,
                    })?;
                    if let Some(t) = ty {
                        crate::expr::fit(&mut v, t, &program.file)?;
                    }
                    vars.insert(name.clone(), v.clone());
                    last = v;
                }
                Step::Return(..) => {}
                _ => {
                    return Err(needs_run("this is a step of a workflow"));
                }
            }
        }
        Ok(last)
    }

    /// A line worked out: its value (unless only its type is asked) and
    /// its type.
    fn line(&self, input: &str, ty: Option<&str>, only_type: bool) -> Result<Came, String> {
        let w = self.write(None, None, Some((input, ty)));
        let (program, found) = self
            .compile(&w)
            .map_err(|errs| self.explain(&w, input, &errs))?;
        if only_type {
            return Ok(Came::Type(found));
        }
        let v = self.evaluate(&program)?;
        Ok(Came::Value(v, found))
    }

    /// The refusal, or what the line reaches when that is why.
    fn explain(&self, w: &Written, input: &str, errs: &[String]) -> String {
        if let Some(what) = self.reaches(input) {
            return format!("error: {}", needs_run(&what));
        }
        self.refusal(w, input, errs)
    }

    /// A task, a workflow or an agent the line names: what it would take a
    /// run to play.
    fn reaches(&self, input: &str) -> Option<String> {
        let toks = words(input);
        let w = self.write(None, None, None);
        let program = self.compile(&w).ok()?.0;
        let mut i = 0;
        while i < toks.len() {
            if let Tok::Ident(first) = &toks[i] {
                // `tasks::classify`: the path, as one name.
                let mut name = first.clone();
                let mut j = i + 1;
                while matches!(toks.get(j), Some(Tok::Sym("::"))) {
                    if let Some(Tok::Ident(n)) = toks.get(j + 1) {
                        name = format!("{name}::{n}");
                        j += 2;
                    } else {
                        break;
                    }
                }
                if matches!(toks.get(j), Some(Tok::Sym("("))) {
                    if let Some(wf) = program.file.workflow(&name).filter(|w| w.name != WRAP) {
                        let kind = if wf.from_task { "task" } else { "workflow" };
                        return Some(format!("`{}` is a {kind}", short(&name)));
                    }
                }
                i = j;
            } else {
                i += 1;
            }
        }
        None
    }

    /// A declaration kept, in place of the one of the same name, once the
    /// compiler takes the session with it.
    fn declare(&mut self, text: &str, key: String) -> Result<(), String> {
        let old = self.decls.iter().position(|d| d.key == key);
        let w = self.write(old, Some(text), None);
        self.compile(&w)
            .map_err(|errs| self.refusal(&w, text, &errs))?;
        let d = Decl {
            key,
            text: text.to_string(),
        };
        match old {
            Some(i) => {
                self.decls.remove(i);
                self.decls.push(d);
            }
            None => self.decls.push(d),
        }
        Ok(())
    }

    /// `:load file`: each declaration of the file, all kept or none.
    fn load(&mut self, path: &str) -> Result<usize, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let mut chunks = vec![];
        let mut buf = String::new();
        for l in text.lines() {
            buf.push_str(l);
            buf.push('\n');
            if !open(&buf) && !words(&buf).is_empty() {
                chunks.push(std::mem::take(&mut buf));
            }
        }
        if !words(&buf).is_empty() {
            chunks.push(buf);
        }
        let before = (
            self.decls.len(),
            self.decls
                .iter()
                .map(|d| (d.key.clone(), d.text.clone()))
                .collect::<Vec<_>>(),
        );
        let mut n = 0;
        for c in &chunks {
            // A declaration with no name the session knows how to replace
            // (a `let` of a model, a `zone`) is kept as it is.
            let key = decl_key(c).unwrap_or_else(|| format!("{path}:{n}:{}", c.trim()));
            let old = self.decls.iter().position(|d| d.key == key);
            let d = Decl {
                key,
                text: c.trim_end().to_string(),
            };
            match old {
                Some(i) => self.decls[i] = d,
                None => self.decls.push(d),
            }
            n += 1;
        }
        let w = self.write(None, None, None);
        if let Err(errs) = self.compile(&w) {
            let said = errs
                .iter()
                .map(|e| {
                    let (_, line, msg) = where_of(e);
                    match w.part_of(line) {
                        Some((Part::Decl(i), at)) => {
                            let l = self.decls[i].text.lines().nth(at).unwrap_or("").trim();
                            format!("error: {msg}\n  | {l}")
                        }
                        _ => format!("error: {msg}"),
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let _ = before.0;
            self.decls = before
                .1
                .into_iter()
                .map(|(key, text)| Decl { key, text })
                .collect();
            return Err(format!("{said}\n{path}: nothing loaded"));
        }
        Ok(n)
    }

    /// What `:list` says.
    fn list(&self) -> String {
        let mut out = vec![];
        if let Some(b) = &self.base {
            let mut names = vec![];
            let (program, _) = match self.compile(&self.write(None, None, None)) {
                Ok(p) => p,
                Err(_) => return "the session no longer compiles: `:reset`".into(),
            };
            let f = &program.file;
            // What the session declared itself is listed below, as written.
            let mine = |n: &str| {
                self.decls
                    .iter()
                    .any(|d| d.key == format!("fn:{n}") || d.key == format!("type:{n}"))
            };
            let fns: Vec<&str> = f
                .fns
                .iter()
                .map(|d| d.name.as_str())
                .filter(|n| !mine(n) && !n.contains('<') && !n.contains('#'))
                .collect();
            if !fns.is_empty() {
                names.push(format!("fn {}", fns.join(", ")));
            }
            let types: Vec<&str> = f
                .types
                .iter()
                .filter(|t| t.origin.is_none())
                .map(|t| t.name.as_str())
                .filter(|n| !mine(n) && !n.contains('<') && !n.starts_with('{'))
                .collect();
            if !types.is_empty() {
                names.push(format!("type {}", types.join(", ")));
            }
            let tasks: Vec<String> = f
                .workflows
                .iter()
                .filter(|w| w.name != WRAP)
                .map(|w| short(&w.name))
                .collect();
            if !tasks.is_empty() {
                names.push(format!(
                    "tasks and workflows (`leash run` plays them) {}",
                    tasks.join(", ")
                ));
            }
            out.push(format!("program {}:", b.path));
            for n in names {
                out.push(format!("  {n}"));
            }
        }
        for d in &self.decls {
            let mut lines = d
                .text
                .lines()
                .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"));
            let first = lines.next().unwrap_or("").trim_end();
            let more = if lines.next().is_some() { " ..." } else { "" };
            out.push(format!("{first}{more}"));
        }
        for b in &self.bound {
            let ty = b.ty.as_ref().map(type_name).unwrap_or_else(|| "_".into());
            out.push(format!(
                "let {}: {ty} = {}",
                b.name,
                shown(&b.value, b.ty.as_ref())
            ));
        }
        if out.is_empty() {
            return "nothing declared or bound yet".into();
        }
        out.join("\n")
    }

    /// One entry (a line, or the lines of an open bracket): what is printed,
    /// and what is said as an error. `None` to leave.
    pub fn enter(&mut self, input: &str) -> Option<Result<String, String>> {
        let text = input.trim();
        if text.is_empty() {
            return Some(Ok(String::new()));
        }
        if let Some(cmd) = text.strip_prefix(':') {
            let (word, rest) = cmd.split_once(char::is_whitespace).unwrap_or((cmd, ""));
            let rest = rest.trim();
            return match word {
                "q" | "quit" | "exit" => None,
                "h" | "help" | "?" => Some(Ok(HELP.into())),
                "t" | "type" if !rest.is_empty() => Some(match self.line(rest, None, true) {
                    Ok(Came::Type(t)) => Ok(t
                        .as_ref()
                        .map(type_name)
                        .unwrap_or_else(|| "_ (not known before a run)".into())),
                    Ok(Came::Value(..)) => unreachable!("only the type was asked"),
                    Err(e) => Err(e),
                }),
                "l" | "list" => Some(Ok(self.list())),
                "load" if !rest.is_empty() => Some(
                    self.load(rest)
                        .map(|n| format!("{n} declaration(s) from {rest}")),
                ),
                "reset" => {
                    self.decls.clear();
                    self.bound.clear();
                    Some(Ok("the session is empty again".into()))
                }
                "type" | "t" | "load" => Some(Err(format!(
                    "`:{word}` takes {}",
                    if word == "load" {
                        "a file"
                    } else {
                        "an expression"
                    }
                ))),
                _ => Some(Err(format!("no command `:{word}`: `:help` lists them"))),
            };
        }
        let toks = words(text);
        let first = ident(toks.first()).unwrap_or("");
        if let Some(key) = decl_key(text) {
            return Some(self.declare(text, key).map(|_| String::new()));
        }
        if first == "let" {
            let Some((name, ty, value)) = split_let(text) else {
                return Some(Err("a `let` is written `let name = value`".into()));
            };
            return Some(match self.line(&value, ty.as_deref(), false) {
                Ok(Came::Value(v, t)) => {
                    let _ = ty;
                    let ty = t;
                    self.bound.retain(|b| b.name != name);
                    self.bound.push(Bound {
                        name,
                        ty,
                        value: v,
                        text: text.to_string(),
                    });
                    Ok(String::new())
                }
                Ok(Came::Type(_)) => unreachable!("a value was asked"),
                Err(e) => Err(e),
            });
        }
        let tasked = matches!(toks.get(1), Some(Tok::Sym(":")))
            && toks
                .iter()
                .any(|t| matches!(t, Tok::Ident(w) if w == "task"));
        if REACHES.contains(&first) || tasked {
            let what = if tasked { "task" } else { first };
            return Some(Err(format!("error: {}", needs_run(&reaching(what)))));
        }
        if STEPS.contains(&first) {
            return Some(Err(format!(
                "error: `{first}` is a step of a workflow: here, write an expression, a `let`, a declaration (`fn`, `type`, `enum`) or a command (`:help`)"
            )));
        }
        Some(match self.line(text, None, false) {
            Ok(Came::Value(v, t)) => Ok(format!(
                "{}  : {}",
                shown(&v, t.as_ref()),
                t.as_ref().map(type_name).unwrap_or_else(|| "_".into())
            )),
            Ok(Came::Type(_)) => unreachable!("a value was asked"),
            Err(e) => Err(e),
        })
    }
}

/// `tasks::classify::classify`, as it is written: `tasks::classify`.
fn short(name: &str) -> String {
    match name.rsplit_once("::") {
        Some((head, last)) if head.rsplit("::").next() == Some(last) => head.to_string(),
        _ => name.to_string(),
    }
}

/// A value at the top of what is printed: a record with its type's name.
fn shown(v: &Value, t: Option<&Type>) -> String {
    match (v, t) {
        (Value::Object(m), Some(Type::Named(n)))
            if !m.contains_key("is") && !n.is_empty() && !n.starts_with('{') =>
        {
            let fields: Vec<String> = m.iter().map(|(k, v)| format!("{k}: {}", show(v))).collect();
            format!("{n} {{ {} }}", fields.join(", "))
        }
        _ => show(v),
    }
}

/// `file:12: message` or `line 12: message`: the file, the line, the rest.
fn where_of(e: &str) -> (Option<String>, usize, String) {
    if let Some(rest) = e.strip_prefix("line ") {
        if let Some((n, msg)) = rest.split_once(':') {
            if let Ok(n) = n.trim().parse() {
                return (None, n, msg.trim().to_string());
            }
        }
    }
    let (file, line, msg) = crate::analyze::located(e);
    ((!file.is_empty()).then_some(file), line, msg)
}

fn same_file(a: &str, b: &Path) -> bool {
    let a = Path::new(a);
    a == b || (a.real().ok().is_some() && a.real().ok() == b.real().ok())
}

/// `leash repl [program]`: the session, on standard input and output.
pub fn main(path: Option<&str>) -> Result<i32, String> {
    let mut session = Session::new(path)?;
    let stdin = std::io::stdin();
    let shown = stdin.is_terminal();
    let mut out = std::io::stdout();
    if shown {
        let on = session
            .program()
            .map(|p| format!(", with the program {p}"))
            .unwrap_or_default();
        println!(
            "leash {} repl{on}: an expression, a `let`, a declaration; `:help`, `:quit`",
            env!("CARGO_PKG_VERSION")
        );
    }
    if shown {
        return edited(&mut session);
    }
    let mut buf = String::new();
    let mut lines = stdin.lock().lines();
    loop {
        if shown {
            print!("{}", if buf.is_empty() { "leash> " } else { "....> " });
            let _ = out.flush();
        }
        let line = match lines.next() {
            Some(Ok(l)) => l,
            Some(Err(e)) => return Err(format!("leash repl: {e}")),
            None => {
                // What was left open is worked out as it is: the compiler
                // says what is missing.
                if !buf.trim().is_empty() {
                    if let Some(r) = session.enter(&buf) {
                        say(r.map_err(|e| {
                            format!("{e}\n(the input ended with a bracket or a \"\"\" still open)")
                        }));
                    }
                }
                if shown {
                    println!();
                }
                return Ok(0);
            }
        };
        buf.push_str(&line);
        buf.push('\n');
        if open(&buf) {
            continue;
        }
        let entry = std::mem::take(&mut buf);
        match session.enter(&entry) {
            None => return Ok(0),
            Some(r) => say(r),
        }
    }
}

/// The session at a terminal: line editing, a history file, Tab completion.
/// Ctrl-C clears what is typed; Ctrl-D on an empty line leaves.
fn edited(session: &mut Session) -> Result<i32, String> {
    use rustyline::error::ReadlineError;
    let names = std::rc::Rc::new(std::cell::RefCell::new(session.names()));
    let mut rl: rustyline::Editor<crate::repl_line::Names, rustyline::history::FileHistory> =
        rustyline::Editor::with_config(
            rustyline::Config::builder()
                .completion_type(rustyline::CompletionType::List)
                .auto_add_history(false)
                .build(),
        )
        .map_err(|e| format!("leash repl: {e}"))?;
    rl.set_helper(Some(crate::repl_line::Names {
        names: names.clone(),
    }));
    let history = crate::repl_line::history_file();
    if let Some(h) = &history {
        let _ = rl.load_history(h);
    }
    let save = |rl: &mut rustyline::Editor<_, _>| {
        if let Some(h) = &history {
            if let Some(dir) = h.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = rl.save_history(h);
        }
    };
    let mut buf = String::new();
    loop {
        let prompt = if buf.is_empty() { "leash> " } else { "....> " };
        let line = match rl.readline(prompt) {
            Ok(l) => l,
            Err(ReadlineError::Interrupted) => {
                buf.clear();
                continue;
            }
            Err(ReadlineError::Eof) => {
                if !buf.trim().is_empty() {
                    if let Some(r) = session.enter(&buf) {
                        say(r.map_err(|e| {
                            format!("{e}\n(the input ended with a bracket or a \"\"\" still open)")
                        }));
                    }
                }
                println!();
                save(&mut rl);
                return Ok(0);
            }
            Err(e) => {
                save(&mut rl);
                return Err(format!("leash repl: {e}"));
            }
        };
        if !line.trim().is_empty() {
            let _ = rl.add_history_entry(line.as_str());
        }
        buf.push_str(&line);
        buf.push('\n');
        if open(&buf) {
            continue;
        }
        let entry = std::mem::take(&mut buf);
        let r = session.enter(&entry);
        *names.borrow_mut() = session.names();
        match r {
            None => {
                save(&mut rl);
                return Ok(0);
            }
            Some(r) => say(r),
        }
    }
}

fn say(r: Result<String, String>) {
    match r {
        Ok(s) if s.is_empty() => {}
        Ok(s) => println!("{s}"),
        Err(e) => {
            let e = if e.starts_with("error") || e.contains("\nerror") {
                e
            } else {
                format!("error: {e}")
            };
            eprintln!("{e}");
        }
    }
}
