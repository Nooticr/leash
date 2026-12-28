//! What could be written at a place of a file: what an editor offers while
//! a line is being typed.
//!
//! The place says what is wanted. After a `.`, what the value before it
//! has: its fields, its methods and the language's own, by its type when
//! the type can be told. After `agent:`, an agent; after `run`, a
//! workflow; where a type is written, a type; where a test says a step,
//! the steps. At the beginning of a line, the words that begin a line
//! there: not the same at the top of a file, in a workflow, in a test or
//! in an agent. Anywhere else a value is written: the names bound above
//! in the item, the figures of the team, and what the program declares.
//!
//! A file being typed is seldom whole. The place is read from the text
//! alone; what the program declares is read from the program as it is
//! now, or, while it cannot be put together, as it last could.

use crate::ast::{self, Type};
use crate::expr::type_name;
use crate::names::{self, Names};
use std::path::Path;
use std::rc::Rc;

/// One thing an editor may offer: a label, what kind of thing it is (as
/// the Language Server Protocol numbers them) and a word about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub label: String,
    pub kind: u8,
    pub detail: String,
}

const METHOD: u8 = 2;
const FUNCTION: u8 = 3;
const FIELD: u8 = 5;
const VARIABLE: u8 = 6;
const CLASS: u8 = 7;
const INTERFACE: u8 = 8;
const MODULE: u8 = 9;
const ENUM: u8 = 13;
const KEYWORD: u8 = 14;
const SHAPE: u8 = 20;
const CONSTANT: u8 = 21;
const STRUCT: u8 = 22;
const EVENT: u8 = 23;

/// The words that begin a declaration at the top of a file.
const TOP: [&str; 50] = [
    "tls",
    "workflow",
    "task",
    "agent",
    "type",
    "enum",
    "fn",
    "trait",
    "impl",
    "rule",
    "tools",
    "api",
    "db",
    "handlers",
    "signal",
    "policy",
    "team",
    "test",
    "eval",
    "use",
    "import",
    "public",
    "private",
    "let",
    "skill",
    "rubric",
    "lessons",
    "tenant",
    "quota",
    "zone",
    "sandbox",
    "package",
    "lock",
    "shift",
    "trial",
    "webhook",
    "failures",
    "oauth",
    "basic",
    "digest",
    "aws",
    "oci",
    "program",
    "queue",
    "notes",
    "memory",
    "knowledge",
    "session",
    "main",
    "around",
];

/// The words that begin a line of a workflow.
const STEPS: [&str; 51] = [
    "undo", "task", "workflow", "run", "spawn", "call", "let", "await", "say", "wait", "fail",
    "emit", "post", "start", "ask", "for", "if", "match", "repeat", "ensure", "return", "yield",
    "agent", "agents", "access", "budget", "schedule", "expose", "route", "before", "after", "on",
    "break", "continue", "hold", "race", "listen", "stages", "calls", "stop", "try", "together",
    "note", "add", "close", "version", "tags", "metadata", "connect", "around", "with",
];

/// The words that begin a line of a test.
const TESTS: [&str; 16] = [
    "run", "fork", "given", "tool", "task", "judge", "trusted", "answer", "later", "cancel",
    "expect", "tenant", "trial", "webhook", "events", "connect",
];

/// What an agent is given.
const AGENT: [&str; 54] = [
    "can",
    "provider",
    "model",
    "does",
    "voice",
    "size",
    "language",
    "takes",
    "hears",
    "max_file",
    "max_turn_files",
    "serve",
    "url",
    "key",
    "oauth",
    "basic",
    "digest",
    "aws",
    "oci",
    "system",
    "thinking",
    "tool_calls",
    "interface",
    "tools",
    "knows",
    "context",
    "long_messages",
    "long_answers",
    "long_conversation",
    "port",
    "max_tokens",
    "max_turns",
    "temperature",
    "top_p",
    "stop",
    "seed",
    "parameters",
    "metadata",
    "rules",
    "ensure",
    "forbid",
    "persona",
    "timeout",
    "quiet",
    "poll",
    "concurrent",
    "rest",
    "price",
    "choices",
    "on",
    "quarantined",
    "record",
    "headers",
    "spotlight",
];

/// What a task is given.
const TASK: [&str; 28] = [
    "label",
    "by",
    "system",
    "goal",
    "history",
    "without",
    "tools",
    "requires",
    "questions",
    "conversation",
    "handoffs",
    "speakers",
    "reads",
    "learns",
    "autonomy",
    "fix",
    "example",
    "empty",
    "unchecked",
    "trace",
    "best",
    "ensure",
    "should",
    "within",
    "quiet",
    "reuse",
    "metadata",
    "on",
];

/// What is said of a failure, and around a step.
const HOOK: [&str; 11] = [
    "retry", "backoff", "wait", "then", "notify", "ask", "escalate", "abort", "skip", "call", "log",
];

/// The words a value may begin with.
const VALUES: [&str; 9] = [
    "none", "true", "false", "if", "match", "for", "check", "run", "await",
];

/// The types the language has of its own.
const TYPES: [&str; 19] = [
    "Text", "Int", "Number", "Bool", "Money", "Duration", "Url", "Json", "Audio", "Image", "Video",
    "Document", "Model3D", "File", "List", "Map", "Approval", "Agent", "Secret",
];

/// A bracket that is open where the editor stands.
#[derive(Debug, Clone, Copy)]
struct Frame {
    ch: u8,
    at: usize,
}

/// Where the editor stands, read from the text before it.
enum Stand {
    /// In a text, outside its `{values}`, or in a comment: nothing to offer.
    Prose,
    Code(Vec<Frame>),
}

/// Reads a text up to a place the way the lexer would: which brackets
/// are open there, and whether the place is code at all.
fn stand(text: &str, off: usize) -> Stand {
    let b = text.as_bytes();
    // A string is a frame too (`"`), and so is a value inside one (`i`).
    let mut stack: Vec<Frame> = vec![];
    let mut i = 0;
    while i < off {
        let c = b[i];
        let in_text = stack.last().is_some_and(|f| f.ch == b'"');
        if in_text {
            match c {
                b'\\' => {
                    i += 2;
                    continue;
                }
                b'"' => {
                    stack.pop();
                }
                b'{' => stack.push(Frame { ch: b'i', at: i }),
                _ => {}
            }
            i += 1;
            continue;
        }
        match c {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(text.len(), |n| i + n);
                if end >= off {
                    return Stand::Prose;
                }
                i = end;
                continue;
            }
            b'"' => stack.push(Frame { ch: b'"', at: i }),
            b'{' | b'(' | b'[' => stack.push(Frame { ch: c, at: i }),
            b'}' | b')' | b']' => {
                let want = match c {
                    b'}' => *b"{i",
                    b')' => *b"((",
                    _ => *b"[[",
                };
                // A bracket that closes nothing is a line half typed:
                // what is open stays open.
                if stack.last().is_some_and(|f| want.contains(&f.ch)) {
                    stack.pop();
                }
            }
            _ => {}
        }
        i += 1;
    }
    if stack.last().is_some_and(|f| f.ch == b'"') {
        return Stand::Prose;
    }
    Stand::Code(stack.into_iter().filter(|f| f.ch != b'"').collect())
}

fn is_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words of a stretch of text, in order.
fn words(s: &str) -> Vec<&str> {
    s.split(|c: char| !is_part(c))
        .filter(|w| !w.is_empty())
        .collect()
}

/// What opened a bracket: the text of its line before it, from the
/// bracket before it when that one is on the same line.
fn head<'a>(text: &'a str, frames: &[Frame], k: usize) -> &'a str {
    let at = frames[k].at;
    let mut from = text[..at].rfind('\n').map_or(0, |n| n + 1);
    if k > 0 && frames[k - 1].at >= from {
        from = frames[k - 1].at + 1;
    }
    &text[from..at]
}

/// The word a bracket was opened by (`type`, `test`, `access`, `on`), past
/// `public` and `private`.
fn opener<'a>(text: &'a str, frames: &[Frame], k: usize) -> &'a str {
    words(head(text, frames, k))
        .into_iter()
        .find(|w| !matches!(*w, "public" | "private"))
        .unwrap_or("")
}

/// The item the editor stands in: the word that declares it and its name
/// (`workflow main`, `impl Lead`, `test`).
fn item<'a>(text: &'a str, frames: &[Frame]) -> (&'a str, &'a str) {
    if frames.is_empty() {
        return ("", "");
    }
    let said = words(head(text, frames, 0));
    let mut said = said
        .into_iter()
        .skip_while(|w| matches!(*w, "public" | "private"));
    let mut kind = said.next().unwrap_or("");
    let mut name = said.next().unwrap_or("");
    if frames[0].ch == b'(' && !TOP.contains(&kind) {
        // `main(note: Text) -> Text {`: a workflow said by its name alone.
        (kind, name) = ("workflow", kind);
    }
    if kind == "impl" {
        // `impl Summary for Lead`: the type is what `self` is.
        let rest: Vec<&str> = said.collect();
        if let Some(k) = rest.iter().position(|w| *w == "for") {
            name = rest.get(k + 1).copied().unwrap_or(name);
        }
    }
    (kind, name)
}

/// The names an item binds above a place, read from its text: its
/// inputs, what its steps give, its `let`s, what a `for` goes over.
fn bound_above(text: &str, from: usize, off: usize) -> Vec<String> {
    let s = &text[from..off];
    let b = s.as_bytes();
    let mut toks: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = s[i..].chars().next().unwrap();
        if is_part(c) {
            let start = i;
            while i < b.len() && s[i..].chars().next().is_some_and(is_part) {
                i += s[i..].chars().next().unwrap().len_utf8();
            }
            toks.push((start, i));
        } else if c == '"' {
            // A text names nothing.
            i = if b[i..].starts_with(crate::lexer::BLOCK) {
                crate::lexer::block_close(b, i + 3).unwrap_or(b.len())
            } else {
                crate::lexer::text_end(b, i, true).unwrap_or(b.len())
            };
        } else if s[i..].starts_with("//") {
            i = s[i..].find('\n').map_or(b.len(), |n| i + n);
        } else {
            i += c.len_utf8();
        }
    }
    let word = |k: usize| &s[toks[k].0..toks[k].1];
    let after = |k: usize| s[toks[k].1..].trim_start();
    let before = |k: usize| s[..toks[k].0].trim_end();
    let lower = |w: &str| {
        w.chars()
            .next()
            .is_some_and(|c| c.is_lowercase() || c == '_')
    };
    let mut out: Vec<String> = vec![];
    let header_end = s.find('{').unwrap_or(s.len());
    let mut parens = 0i32;
    let mut seen = 0;
    for k in 0..toks.len() {
        for c in s[seen..toks[k].0].bytes() {
            match c {
                b'(' => parens += 1,
                b')' => parens -= 1,
                _ => {}
            }
        }
        seen = toks[k].0;
        let w = word(k);
        if !lower(w) || w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let prev = if k > 0 { word(k - 1) } else { "" };
        let follows = after(k);
        let input = toks[k].0 < header_end && parens == 1 && follows.starts_with(':') && k > 0;
        let given = before(k).ends_with("->") && !follows.starts_with('(');
        let named = matches!(prev, "let" | "for") && before(k).ends_with(prev);
        let taken = before(k).ends_with('(')
            && k > 0
            && prev == "let"
            && before(k).trim_end_matches('(').trim_end().ends_with("let");
        let lambda = follows.starts_with("=>");
        let line_start = s[..toks[k].0]
            .rfind('\n')
            .is_none_or(|n| s[n + 1..toks[k].0].trim().is_empty());
        let set = line_start
            && toks[k].0 > header_end
            && follows.starts_with('=')
            && !follows.starts_with("==")
            && !follows.starts_with("=>");
        // What the line being typed binds is not bound yet.
        let this_line = !s[toks[k].1..].contains('\n');
        let opened = s[toks[k].1..].contains('{');
        let later = this_line
            && (set || taken || (named && prev == "let") || (named && prev == "for" && !opened));
        // `l => ...` binds for what follows it on its line.
        let lambda = lambda && this_line;
        if (input || given || named || taken || lambda || set)
            && !later
            && !out.iter().any(|o| o == w)
            && w != "self"
        {
            out.push(w.to_string());
        }
    }
    out
}

fn plain(t: &Type) -> &Type {
    match t {
        Type::Optional(inner) => inner,
        other => other,
    }
}

/// What reading `.name` of a value of a type gives, when that can be told
/// without the compiler.
fn read_of(f: &ast::File, t: &Type, name: &str) -> Option<Type> {
    let t = f.solid(plain(t));
    if let Type::Named(n) = t {
        if let Some(d) = f.type_decl(n) {
            if let Some((_, ty)) = d.fields.iter().find(|(field, _)| field == name) {
                return Some(ty.clone());
            }
        }
    }
    match (name, t) {
        ("exists", _) => Some(Type::Bool),
        ("len" | "words" | "int", _) => Some(Type::Int),
        ("lower" | "upper" | "trim" | "host" | "is", _) => Some(Type::Text),
        ("lines" | "paragraphs" | "sentences" | "headings", _) => {
            Some(Type::List(Box::new(Type::Text)))
        }
        ("reverse" | "unique" | "sort", Type::List(_)) => Some(t.clone()),
        ("first" | "last", Type::List(inner)) => Some((**inner).clone()),
        (n, Type::Tuple(parts)) => n.parse::<usize>().ok().and_then(|i| parts.get(i)).cloned(),
        ("keys", Type::Map(_)) => Some(Type::List(Box::new(Type::Text))),
        ("values", Type::Map(inner)) => Some(Type::List(inner.clone())),
        ("entries", Type::Map(inner)) => Some(Type::List(Box::new(Type::Tuple(vec![
            Type::Text,
            (**inner).clone(),
        ])))),
        _ => match crate::members::typed(name, t, 0) {
            Some(Ok((_, gives))) => Some(gives),
            _ => None,
        },
    }
}

struct Out(Vec<Offer>);

impl Out {
    fn add(&mut self, label: &str, kind: u8, detail: &str) {
        if label.is_empty() || self.0.iter().any(|o| o.label == label) {
            return;
        }
        self.0.push(Offer {
            label: label.to_string(),
            kind,
            detail: detail.to_string(),
        });
    }

    fn words(&mut self, words: &[&str]) {
        for w in words {
            self.add(w, KEYWORD, "");
        }
    }
}

fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn inputs(params: &[ast::Param]) -> String {
    params
        .iter()
        .map(|p| format!("{}: {}", p.name, type_name(&p.ty)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The methods a declared type has: its own, and those of the traits it
/// answers to.
fn methods_of(f: &ast::File, of: &str, out: &mut Out) {
    for d in &f.fns {
        let Some(m) = &d.method else { continue };
        if m.of == of {
            let params: Vec<ast::Param> = d.params.iter().skip(1).cloned().collect();
            let detail = format!(
                "fn {}({}) -> {}",
                m.name,
                inputs(&params),
                type_name(&d.out)
            );
            out.add(&m.name, METHOD, &detail);
        }
    }
    for i in f.impls.iter().filter(|i| i.of == of) {
        for m in &i.methods {
            out.add(short(m), METHOD, "fn");
        }
        let Some(t) = i
            .by_trait
            .as_ref()
            .and_then(|t| f.traits.iter().find(|d| &d.name == t))
        else {
            continue;
        };
        for m in &t.methods {
            out.add(&m.name, METHOD, &format!("fn of {}", short(&t.name)));
        }
    }
}

/// What a value of a type has after a `.`.
fn members(f: &ast::File, t: &Type, out: &mut Out) {
    let own = |out: &mut Out, fields: &[(&str, &str)], methods: &[&str]| {
        for (name, gives) in fields {
            out.add(name, FIELD, gives);
        }
        for m in methods {
            out.add(m, METHOD, "of the language");
        }
    };
    let text = |out: &mut Out| {
        own(
            out,
            &[
                ("len", "Int"),
                ("words", "Int"),
                ("numbers", "List<Text>"),
                ("lower", "Text"),
                ("upper", "Text"),
                ("trim", "Text"),
                ("lines", "List<Text>"),
                ("paragraphs", "List<Text>"),
                ("sentences", "List<Text>"),
                ("headings", "List<Text>"),
                ("host", "Text"),
                ("int", "Int"),
            ],
            &[
                "contains",
                "starts_with",
                "ends_with",
                "replace",
                "split",
                "first_words",
                "pieces",
                "section",
                "or",
            ],
        )
    };
    match t {
        Type::Optional(_) => {
            // Read with `?.`, or say what stands for none.
            out.add("exists", FIELD, "Bool");
            out.add("or", METHOD, "of the language");
            return;
        }
        Type::Named(n) => match f.type_decl(n) {
            Some(d) if !d.variants.is_empty() => {
                out.add("is", FIELD, "Text");
                methods_of(f, &d.name, out);
            }
            Some(d) if !d.choices.is_empty() => text(out),
            Some(d) if d.held.is.is_some() => {
                members(f, f.under(t), out);
                methods_of(f, &d.name, out);
            }
            Some(d) => {
                for (name, ty) in &d.fields {
                    out.add(name, FIELD, &type_name(ty));
                }
                methods_of(f, &d.name, out);
                if let Some((origin, _)) = &d.origin {
                    methods_of(f, origin, out);
                }
            }
            None => {}
        },
        Type::Text
        | Type::Url
        | Type::Audio
        | Type::Image
        | Type::Video
        | Type::Document
        | Type::Model3D
        | Type::File => text(out),
        Type::Int => own(out, &[("int", "Int")], &["or"]),
        Type::List(inner) => {
            let item = type_name(inner);
            let mut fields = vec![
                ("len", "Int"),
                ("first", item.as_str()),
                ("last", item.as_str()),
                ("reverse", "the list"),
                ("unique", "the list"),
                ("sort", "the list"),
            ];
            if matches!(f.under(inner), Type::Int | Type::Number) {
                fields.push(("sum", item.as_str()));
            }
            own(
                out,
                &fields,
                &[
                    "all",
                    "any",
                    "at",
                    "contains",
                    "count",
                    "filter",
                    "map",
                    "join",
                    "take",
                    "find",
                    "position",
                    "sum_by",
                    "max_by",
                    "min_by",
                    "sort_by",
                    "flat_map",
                    "filter_map",
                    "group_by",
                    "take_while",
                    "skip_while",
                    "unique_by",
                    "partition",
                    "zip",
                    "skip",
                    "or",
                ],
            );
        }
        Type::Tuple(parts) => {
            for (i, p) in parts.iter().enumerate() {
                out.add(&i.to_string(), FIELD, &type_name(p));
            }
        }
        Type::Json => {
            for (name, gives, _) in crate::json::METHODS {
                let kind = match crate::json::BARE.contains(&name) {
                    true => FIELD,
                    false => METHOD,
                };
                out.add(name, kind, gives);
            }
        }
        Type::Map(inner) => {
            let item = type_name(inner);
            for (name, gives, _) in crate::maps::METHODS {
                let gives = if gives == "T?" {
                    format!("{item}?")
                } else {
                    gives
                        .replace(", T>", &format!(", {item}>"))
                        .replace("<T>", &format!("<{item}>"))
                        .replace(", T)", &format!(", {item})"))
                };
                let kind = if crate::maps::BARE.contains(&name) {
                    FIELD
                } else {
                    METHOD
                };
                out.add(name, kind, &gives);
            }
        }
        _ => {}
    }
    // `.to_cents`, `.is_digits`, `.abs`: the language's own members.
    let plain_t = plain(t);
    if !matches!(plain_t, Type::Optional(_) | Type::Tuple(_)) {
        for (name, gives, _, takes) in crate::members::of_type(plain_t) {
            out.add(name, if takes { METHOD } else { FIELD }, &gives);
        }
    }
    out.add("exists", FIELD, "Bool");
}

/// After a `.` whose value cannot be told: every field and method the
/// program declares, and the language's own.
fn any_member(f: &ast::File, out: &mut Out) {
    for d in &f.types {
        for (name, ty) in &d.fields {
            out.add(
                name,
                FIELD,
                &format!("{} of {}", type_name(ty), short(&d.name)),
            );
        }
    }
    for d in &f.fns {
        if let Some(m) = &d.method {
            out.add(&m.name, METHOD, &format!("fn of {}", short(&m.of)));
        }
    }
    members(f, &Type::Text, out);
    members(f, &Type::List(Box::new(Type::Text)), out);
    out.add("is", FIELD, "Text");
}

fn types(f: &ast::File, out: &mut Out) {
    for t in TYPES {
        out.add(t, STRUCT, "of the language");
    }
    for t in &f.types {
        let kind = if t.variants.is_empty() { STRUCT } else { ENUM };
        out.add(
            &t.name,
            kind,
            if t.variants.is_empty() {
                "type"
            } else {
                "enum"
            },
        );
    }
}

fn agents(f: &ast::File, out: &mut Out) {
    for a in &f.agents {
        out.add(&a.name, CLASS, "agent");
    }
}

fn roles(f: &ast::File, out: &mut Out) {
    for r in &f.roles {
        out.add(r, CONSTANT, "role");
    }
}

fn workflows(f: &ast::File, out: &mut Out) {
    for w in &f.workflows {
        let kind = if w.from_task { "task" } else { "workflow" };
        let detail = format!(
            "{kind} {}({}) -> {}",
            short(&w.name),
            inputs(&w.params),
            type_name(&w.out_type)
        );
        out.add(&w.name, FUNCTION, &detail);
    }
}

fn tools(f: &ast::File, sets: bool, out: &mut Out) {
    for e in &f.tools {
        if sets && !e.builtin && !e.workflows {
            out.add(&e.name, MODULE, "tools");
        }
        for t in e.names.iter().filter(|n| *n != ast::EVERY) {
            out.add(t, FUNCTION, &format!("tool of {}", e.name));
        }
        if e.all {
            out.add(
                &format!("{}.*", e.name),
                FUNCTION,
                "every tool its server lists",
            );
        }
    }
}

/// The steps of the program, by the names a test says them by.
fn steps(seen: &Names, out: &mut Out) {
    for name in seen.steps() {
        out.add(&name, EVENT, "step");
    }
}

/// Whatever a value may be made of: what the program declares.
fn values(f: &ast::File, out: &mut Out) {
    if let Some(t) = &f.tenant {
        out.add(
            "tenant",
            VARIABLE,
            &format!("profile of the client: {}", t.name),
        );
    }
    if let Some(team) = &f.team {
        for m in &team.metrics {
            out.add(&m.name, VARIABLE, &format!("metric: {}", type_name(&m.ty)));
        }
    }
    for d in f.fns.iter().filter(|d| d.method.is_none()) {
        let detail = format!(
            "fn {}({}) -> {}",
            short(&d.name),
            inputs(&d.params),
            type_name(&d.out)
        );
        out.add(&d.name, FUNCTION, &detail);
    }
    let inner = f.inner_rules();
    for d in (f.rules.iter()).filter(|d| !inner.contains(d.name.as_str())) {
        out.add(&d.name, FUNCTION, "rule");
    }
    for t in &f.types {
        if t.variants.is_empty() && t.choices.is_empty() {
            out.add(&t.name, STRUCT, "type");
        }
        for v in &t.variants {
            out.add(&v.name, SHAPE, &format!("shape of {}", short(&t.name)));
        }
    }
    agents(f, out);
}

/// The byte a line and a column (as an editor counts) stand for.
fn offset(text: &str, line: usize, character: usize) -> usize {
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(n) => start += n + 1,
            None => return text.len(),
        }
    }
    let mut units = 0;
    for (i, c) in text[start..].char_indices() {
        if units >= character || c == '\n' {
            return start + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The program as it is with a text in the place of a file, or, when it
/// cannot be put together so, as it last could.
fn seen_with(file: &Path, text: Option<String>) -> Option<Rc<Names>> {
    let held = crate::overlaid(file);
    if let Some(text) = &text {
        crate::overlay(file, Some(text.clone()));
    }
    let now = names::look(file);
    if text.is_some() {
        crate::overlay(file, held);
    }
    if now.file().is_some() {
        return Some(now);
    }
    names::last(file)
}

/// The type of the value written before a `.`: a name the item binds,
/// and the fields read of it (`lead.fact.source`).
fn receiver(
    seen: &Names,
    f: &ast::File,
    text: &str,
    frames: &[Frame],
    chain: &[&str],
) -> Option<Type> {
    let (kind, name) = item(text, frames);
    let base = *chain.first()?;
    let mut t = if base == "self" && matches!(kind, "impl") {
        Type::Named(
            f.types
                .iter()
                .find(|t| short(&t.name) == name)?
                .name
                .clone(),
        )
    } else if kind == "test" {
        // A test reads the values of the run it plays, by their names.
        let from = frames.first()?.at;
        let said = &text[from..];
        let run = said
            .find("run ")
            .map(|n| words(&said[n + 4..]).first().copied().unwrap_or(""));
        run.and_then(|w| seen.bound(w, base))
            .or_else(|| seen.bound_somewhere(base))?
    } else {
        seen.bound(name, base)?
    };
    for field in &chain[1..] {
        t = read_of(f, &t, field)?;
    }
    Some(t)
}

/// What could be written at a place of a file.
pub fn offers(file: &Path, line: usize, character: usize) -> Vec<Offer> {
    let text = crate::read_source(file).unwrap_or_default();
    let off = offset(&text, line, character);
    let mut from = off;
    while let Some(c) = text[..from].chars().next_back().filter(|c| is_part(*c)) {
        from -= c.len_utf8();
    }
    let lead = &text[..from];
    let frames = match stand(&text, from) {
        Stand::Prose => return vec![],
        Stand::Code(frames) => frames,
    };
    let mut out = Out(vec![]);
    let said = lead.trim_end();
    let line_start = lead.rfind('\n').map_or(0, |n| n + 1);
    let this_line = &lead[line_start..];
    let last_word = if said.len() < lead.len() || from == off && said.len() == lead.len() {
        words(&said[said.rfind('\n').map_or(0, |n| n + 1)..])
            .last()
            .copied()
            .filter(|w| said.ends_with(w))
            .unwrap_or("")
    } else {
        ""
    };
    let (kind, name) = item(&text, &frames);
    let inner = frames.len().checked_sub(1);
    let inner_ch = inner.map(|k| frames[k].ch);
    // The nearest bracket that says where this is: past the `if`s and
    // `for`s of a workflow, and past a value inside a text.
    let place = (0..frames.len())
        .rev()
        .filter(|k| frames[*k].ch == b'{')
        .map(|k| opener(&text, &frames, k))
        .find(|w| {
            matches!(
                *w,
                "type"
                    | "enum"
                    | "agent"
                    | "test"
                    | "team"
                    | "policy"
                    | "tools"
                    | "api"
                    | "db"
                    | "handlers"
                    | "task"
                    | "call"
                    | "access"
                    | "on"
                    | "before"
                    | "after"
                    | "use"
                    | "workflow"
                    | "fn"
                    | "rule"
                    | "impl"
                    | "trait"
            )
        })
        .unwrap_or(kind);
    let in_test = kind == "test";

    // After a `.`: what the value before it has.
    if lead.ends_with('.') && !lead.ends_with("..") {
        let dot = lead.len() - 1;
        let asked = lead[..dot].ends_with('?');
        let end = dot - usize::from(asked);
        let mut start = end;
        loop {
            let before = &lead[..start];
            if let Some(c) = before.chars().next_back().filter(|c| is_part(*c)) {
                start -= c.len_utf8();
            } else if before.ends_with("?.") && start > 2 {
                start -= 2;
            } else if before.ends_with('.') && !before.ends_with("..") && start > 1 {
                start -= 1;
            } else {
                break;
            }
        }
        let chain: Vec<&str> = lead[start..end]
            .split(['.', '?'])
            .filter(|w| !w.is_empty())
            .collect();
        let whole = start < end && !lead[..start].ends_with([')', ']', '"', '}']);
        // The line is read without what is being typed: `lead.` alone is
        // not a value, `lead` is.
        let healed = format!("{}{}", &text[..end], &text[off..]);
        let Some(seen) = seen_with(file, Some(healed)) else {
            return vec![];
        };
        let Some(f) = seen.file() else { return vec![] };
        // A set of tools, before one of its tools (`social.publish_post`).
        if let Some(set) = chain
            .first()
            .filter(|_| chain.len() == 1)
            .and_then(|w| f.tools.iter().find(|e| e.name == *w))
        {
            for t in &set.names {
                out.add(t, FUNCTION, &format!("tool of {}", set.name));
            }
            return out.0;
        }
        let known = if whole {
            receiver(&seen, f, &text, &frames, &chain)
        } else {
            None
        };
        match known {
            Some(t) if asked => members(f, plain(&t), &mut out),
            Some(t) => members(f, &t, &mut out),
            None => any_member(f, &mut out),
        }
        return out.0;
    }

    // After `hub::`: what a model can do; after `hub::text::`, the models
    // of the catalogue that do it. Known without reading the program.
    if lead.ends_with("::") {
        let mut start = lead.len() - 2;
        while let Some(c) = lead[..start]
            .chars()
            .next_back()
            .filter(|c| is_part(*c) || *c == ':')
        {
            start -= c.len_utf8();
        }
        let path = &lead[start..lead.len() - 2];
        if path == "hub" {
            for kind in crate::catalogue::KINDS {
                out.add(
                    kind.word(),
                    MODULE,
                    &format!("a model that {}", kind.says()),
                );
            }
            return out.0;
        }
        if let Some(kind) = path
            .strip_prefix("hub::")
            .and_then(crate::catalogue::Kind::of)
        {
            for m in crate::catalogue::MODELS.iter().filter(|m| m.kind == kind) {
                out.add(m.name, VARIABLE, &format!("{} ({})", m.about, m.repo));
            }
            return out.0;
        }
    }

    let Some(seen) = seen_with(file, None) else {
        // Nothing is known of the program yet: the words of the place.
        out.words(if frames.is_empty() { &TOP } else { &STEPS });
        return out.0;
    };
    let Some(f) = seen.file() else { return vec![] };

    // After `model::`: what that module declares.
    if lead.ends_with("::") {
        let mut start = lead.len() - 2;
        while let Some(c) = lead[..start]
            .chars()
            .next_back()
            .filter(|c| is_part(*c) || *c == ':')
        {
            start -= c.len_utf8();
        }
        let prefix = &lead[start..];
        for n in crate::parser::declared_names(f) {
            if let Some(rest) = n.strip_prefix(prefix) {
                let next = rest.split("::").next().unwrap_or(rest);
                let kind = if rest.contains("::") {
                    MODULE
                } else {
                    VARIABLE
                };
                out.add(next, kind, &n);
            }
        }
        return out.0;
    }

    // Where a type is written.
    let after_colon = said.ends_with(':') && !said.ends_with("::");
    let key = if after_colon {
        words(&said[said.rfind('\n').map_or(0, |n| n + 1)..])
            .last()
            .copied()
            .unwrap_or("")
    } else {
        ""
    };
    let first = words(this_line).first().copied().unwrap_or("");
    let in_header = inner_ch == Some(b'(')
        && inner.is_some_and(|k| {
            let opened = words(head(&text, &frames, k));
            let by = opened
                .iter()
                .find(|w| !matches!(**w, "public" | "private"))
                .copied()
                .unwrap_or("");
            matches!(by, "workflow" | "task" | "fn" | "tool" | "agent" | "rule")
                || (k > 0 && opener(&text, &frames, k - 1) == "enum")
        });
    let gives = said[..said.len() - usize::from(after_colon)]
        .trim_end()
        .rsplit_once("->")
        .is_some_and(|(_, name)| {
            let name = name.trim();
            !name.is_empty() && name.chars().all(is_part)
        });
    let typed = said.ends_with("->")
        || (after_colon
            && (in_header
                || gives
                || (inner_ch == Some(b'{') && place == "type")
                || matches!(first, "signal" | "metric")))
        || (said.ends_with('<')
            && said[..said.len() - 1]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric));
    if typed {
        types(f, &mut out);
        return out.0;
    }

    // A type and an enum give their own names: there is none to offer.
    let declares = inner.is_some_and(|k| {
        let body = if frames[k].ch == b'(' {
            k.checked_sub(1)
        } else {
            Some(k)
        };
        body.is_some_and(|k| {
            frames[k].ch == b'{' && matches!(opener(&text, &frames, k), "type" | "enum" | "use")
        })
    });
    if declares {
        return vec![];
    }

    // In an agent: what its model is, and what it does.
    if after_colon && place == "agent" {
        match key {
            "does" => {
                for kind in crate::catalogue::KINDS {
                    out.add(
                        kind.word(),
                        KEYWORD,
                        &format!("a model that {}", kind.says()),
                    );
                }
                return out.0;
            }
            "model" => {
                out.add("hub", MODULE, "a model of the hub: hub::text::qwen_0_5b");
                for m in &f.models {
                    out.add(&m.name, VARIABLE, &format!("model: {}", m.repo));
                }
                return out.0;
            }
            "provider" => {
                out.words(&["anthropic", "openai", "local", "http", "remote"]);
                return out.0;
            }
            _ => {}
        }
    }

    // After a word that says what comes next.
    if after_colon && matches!(key, "agent" | "by") {
        agents(f, &mut out);
        for (n, t) in seen.bound_in(name) {
            if t == Type::Agent {
                out.add(&n, VARIABLE, "Agent");
            }
        }
        return out.0;
    }
    match last_word {
        "run" | "spawn" | "start" => {
            if place == "test" {
                out.words(&["begun", "above"]);
            }
            workflows(f, &mut out);
            return out.0;
        }
        "begun" | "above" if place == "test" && words(this_line).first() == Some(&"run") => {
            workflows(f, &mut out);
            return out.0;
        }
        "emit" => {
            for s in &f.signals {
                out.add(&s.name, EVENT, &format!("signal: {}", type_name(&s.ty)));
            }
            return out.0;
        }
        "hold" => {
            for l in &f.locks {
                out.add(&l.name, VARIABLE, &format!("lock {}", l.shown()));
            }
            return out.0;
        }
        "post" => {
            for m in f.team.iter().flat_map(|t| &t.metrics) {
                out.add(&m.name, VARIABLE, &format!("metric: {}", type_name(&m.ty)));
            }
            return out.0;
        }
        // `ensure judge by expert`, `judge write by critic returns ...`.
        "by" if words(this_line).contains(&"judge") => {
            agents(f, &mut out);
            return out.0;
        }
        // `best of 3 by expert "..."`: who picks.
        "by" if words(this_line).contains(&"best") => {
            agents(f, &mut out);
            return out.0;
        }
        "of" if !in_test && words(this_line).first() == Some(&"best") => {
            return out.0;
        }
        "best" if !in_test => {
            out.add(
                "of",
                KEYWORD,
                "best of 3 by expert \"what makes one better\": several candidates, one picked",
            );
            return out.0;
        }
        "judge" if !in_test => {
            out.add("by", KEYWORD, "another agent judges");
            out.add("rubric", KEYWORD, "each criterion of a rubric is judged");
            return out.0;
        }
        // `ensure judge by expert rubric brand_voice`
        "rubric" if words(this_line).contains(&"judge") => {
            for r in &f.rubrics {
                out.add(
                    &r.name,
                    CLASS,
                    &format!("rubric of {} criteria", r.criteria.len()),
                );
            }
            return out.0;
        }
        // `learns: copy_lessons`, `teaches: describe`
        "learns" => {
            for s in f.sessions.iter().filter(|s| s.lessons) {
                out.add(&s.name, CLASS, "lessons");
            }
            return out.0;
        }
        // After `ensure judge by [a, b]`: how several judges are asked, and
        // what is said after the criterion.
        "]" if !in_test && words(this_line).contains(&"judge") => {
            out.add("quorum", KEYWORD, "so many of them must say yes");
            out.add(
                "cascade",
                KEYWORD,
                "the cheap judge first; the next only on a no or when unsure",
            );
            return out.0;
        }

        "notify" | "as" | "by" => {
            roles(f, &mut out);
            return out.0;
        }
        "ask" if !in_test => {
            roles(f, &mut out);
            return out.0;
        }
        "to" if words(this_line).contains(&"escalate") => {
            agents(f, &mut out);
            return out.0;
        }
        "call" | "tool_call" | "calls" => {
            tools(f, last_word == "tool_call", &mut out);
            for h in &f.handlers {
                out.add(h, FUNCTION, "handler");
            }
            return out.0;
        }
        "tool" if in_test => {
            tools(f, false, &mut out);
            return out.0;
        }
        "task" | "judge" | "trusted" | "answer" | "in" if in_test => {
            steps(&seen, &mut out);
            return out.0;
        }
        "impl" => {
            for t in &f.traits {
                out.add(&t.name, INTERFACE, "trait");
            }
            types(f, &mut out);
            return out.0;
        }
        "for" if first == "impl" => {
            types(f, &mut out);
            return out.0;
        }
        _ => {}
    }

    // In a list that says whose it is.
    if inner_ch == Some(b'[') {
        let k = inner.unwrap();
        let opened = words(head(&text, &frames, k));
        match opened.last().copied().unwrap_or("") {
            "tools" => {
                tools(f, true, &mut out);
                return out.0;
            }
            "agents" => {
                agents(f, &mut out);
                return out.0;
            }
            _ if place == "access" => {
                roles(f, &mut out);
                return out.0;
            }
            _ => {}
        }
    }

    // At the beginning of a line: the words that begin one here.
    let begins = this_line.trim().is_empty() && inner_ch != Some(b'(') && inner_ch != Some(b'[');
    if begins {
        match (inner_ch, place) {
            (None, _) => {
                out.words(&TOP);
                return out.0;
            }
            (_, "type" | "enum" | "use") => return vec![],
            (_, "test") => {
                out.words(&TESTS);
                return out.0;
            }
            (_, "agent") => {
                out.words(&AGENT);
                return out.0;
            }
            (_, "team") => {
                out.words(&["goal", "metric", "target"]);
                return out.0;
            }
            (_, "policy") => {
                out.words(&[
                    "approve", "gate", "limit", "only", "timeout", "keep", "redact", "rule",
                    "sign", "allow", "deny", "mask", "egress",
                ]);
                return out.0;
            }
            (_, "tools") => {
                out.words(&[
                    "url",
                    "command",
                    "args",
                    "env",
                    "client",
                    "protocol",
                    "key",
                    "oauth",
                    "basic",
                    "digest",
                    "aws",
                    "oci",
                    "use",
                    "reads",
                    "untrusted",
                    "tool",
                    "timeout",
                    "quiet",
                    "rest",
                    "hosts",
                ]);
                return out.0;
            }
            (_, "api" | "handlers") => {
                out.words(&[
                    "url",
                    "hosts",
                    "openapi",
                    "proto",
                    "a2a",
                    "call_back",
                    "key",
                    "oauth",
                    "basic",
                    "digest",
                    "aws",
                    "oci",
                    "tool",
                    "header",
                    "query",
                    "cookie",
                    "headers",
                    "timeout",
                    "quiet",
                    "poll",
                    "tries",
                    "rest",
                ]);
                return out.0;
            }
            (_, "oauth") => {
                out.words(&crate::oauth::HOLDS);
                return out.0;
            }
            (_, "aws" | "oci") => {
                out.words(&crate::clouds::words(place));
                return out.0;
            }
            (_, "db") => {
                out.words(&["url", "kind", "tool", "timeout", "tenant"]);
                return out.0;
            }
            (_, "access") => return vec![],
            (_, "on" | "before" | "after") => {
                out.words(&HOOK);
                return out.0;
            }
            (_, "call" | "calls") => {
                out.words(&["within", "quiet", "on"]);
                return out.0;
            }
            (_, "task") => out.words(&TASK),
            (_, "fn" | "rule" | "impl" | "trait") => out.words(&["let", "if", "match", "for"]),
            _ => out.words(&STEPS),
        }
    }

    // A value: the names bound above, then what the program declares.
    if in_test {
        let from = frames.first().map_or(0, |f| f.at);
        let run = text[from..]
            .find("run ")
            .map(|n| words(&text[from + n + 4..]).first().copied().unwrap_or(""));
        for (n, t) in run.map(|w| seen.bound_in(w)).unwrap_or_default() {
            out.add(&n, VARIABLE, &type_name(&t));
        }
        out.add("result", VARIABLE, "what the run gave");
    } else if !frames.is_empty() {
        let start = text[..frames[0].at].rfind('\n').map_or(0, |n| n + 1);
        let types = seen.bound_in(name);
        // The nearest first.
        for n in bound_above(&text, start, from).into_iter().rev() {
            let detail = types
                .iter()
                .find(|(b, _)| *b == n)
                .map(|(_, t)| type_name(t))
                .unwrap_or_default();
            out.add(&n, VARIABLE, &detail);
        }
        if matches!(kind, "impl" | "trait") {
            out.add("self", VARIABLE, name);
        }
    }
    values(f, &mut out);
    if !begins {
        out.words(&VALUES);
    }
    out.0
}
