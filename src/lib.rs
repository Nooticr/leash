//! Leash: a workflow language for agents.
//!
//! A project is a `main.leash` that imports as many files of workflows as it
//! likes. [`Program::load`] reads and checks all of it once. From there a
//! program is tested ([`Program::test`]), run ([`Engine`]) or served over HTTP
//! ([`serve::serve`]).

pub mod a2a;
mod about;
pub mod access;
pub mod accounts;
mod ag_ui;
mod aim;
pub mod alive;
pub mod aloud;
mod amount;
pub mod analyze;
pub mod ap2;
mod around;
pub mod ast;
pub mod asyncapi;
mod at_once;
mod attributes;
pub mod audit;
pub mod autonomy;
pub mod avro;
pub mod away;
mod bell;
mod beside;
pub mod board;
mod brings;
pub mod broker;
pub mod builtin;
pub mod bus;
mod by_provider;
pub mod catalogue;
pub mod chain;
mod changing;
pub mod check;
pub mod choice;
mod cloudevents;
mod clouds;
pub mod code;
pub mod coded;
pub mod condense;
pub mod connect;
pub mod contained;
pub mod container;
pub mod costs;
pub mod coverage;
pub mod crash;
pub mod dap;
pub mod data_policy;
pub mod dates;
pub mod db;
pub mod deep;
pub mod deploy;
pub mod deployment;
pub mod desks;
pub mod doc;
pub mod documents;
pub mod durable;
mod each;
pub mod edits;
pub mod egress;
mod endings;
pub mod endpoint;
pub mod evaluate;
pub mod events;
pub mod expr;
pub mod failure;
mod fault;
pub mod files;
pub mod flow;
mod footprint;
mod form;
pub mod format;
pub mod generic;
mod grpc;
pub mod guards;
pub mod hardening;
pub mod hearing;
mod held_up;
pub mod history;
pub mod host;
pub mod hosts;
pub mod house;
pub mod hub;
pub mod identity;
pub mod inbox;
pub mod journal;
pub(crate) mod jq;
pub mod json;
pub mod judges;
pub mod keep;
pub mod keep_admin;
mod kept;
pub mod kept_signals;
pub mod knowledge;
pub mod language;
pub mod learn;
pub mod lexer;
pub mod link;
pub mod live;
pub mod lock;
mod login;
pub mod losses;
pub mod lsp;
pub mod machine;
pub mod made;
pub mod maps;
pub mod marks;
pub mod markup;
pub mod math;
pub mod mcp;
pub mod mcp_sse;
pub mod mcp_stdio;
pub mod media;
pub mod meet;
pub mod members;
pub mod memory;
pub mod migrate;
pub mod money;
pub mod moves;
pub mod names;
pub mod narrow;
pub mod nats;
pub mod natsauth;
pub mod net;
mod noted;
pub mod number;
pub mod oauth;
pub mod offered;
pub mod offers;
mod on_disk;
pub mod on_model;
pub mod once;
pub mod openapi;
pub mod orders;
pub mod org;
pub mod others;
pub mod packages;
mod page;
mod page_sign_in;
pub mod parser;
pub mod parts;
mod pass;
pub mod pause;
pub mod people;
pub mod plan;
pub mod policy_scope;
pub mod private;
pub mod process;
pub mod proto;
mod questions;
mod quiet;
pub mod race;
pub mod read_once;
pub mod real;
pub mod recorded;
pub mod redact;
pub mod repl;
mod repl_line;
mod reply;
mod required;
pub mod rest;
pub mod retention;
pub mod reuse;
pub mod room;
pub mod rows;
pub mod runs;
pub mod runtime;
pub mod sampling;
pub mod schedule;
pub mod schema;
pub mod scoring;
pub mod seals;
pub mod secrets;
pub mod seen;
pub mod sent;
pub mod serve;
pub mod serve_local;
pub mod serve_ops;
pub mod serve_tls;
pub mod server_build;
mod shared;
pub mod sheets;
pub mod shift;
pub mod signed;
pub mod signs;
pub mod skills;
pub mod snapshot;
mod span;
pub mod spending;
pub mod stackless;
pub mod staff;
mod started;
pub mod stdio;
pub mod steps;
mod tables;
pub mod taint;
pub mod talk;
pub mod tell;
pub mod tenant;
pub mod testing;
pub mod tls;
pub mod tools;
pub mod tools_add;
pub mod tools_lock;
pub mod trace;
pub mod trace_out;
pub mod transport;
pub mod travel;
pub mod trial;
pub mod tried_again;
pub mod tune;
pub mod types;
pub mod ucp;
pub mod unasked;
pub mod unchecked;
pub mod unrecorded;
pub mod unsaid;
pub mod until;
mod uri_template;
pub mod usual;
pub mod uuid;
mod vectors;
pub mod versions;
pub mod view;
mod way_out;
pub mod web;
pub mod webhook;
pub mod whatif;
pub mod when;
pub mod whole;
mod wire;
pub mod work;
pub mod worklist;
pub mod workspace;
pub mod x402;
pub mod xml;
pub mod zone;

pub use host::{Call, Host};

/// A sink that keeps the pieces of the models' answers beside a journal,
/// in `<journal>.stream`, one JSON line each: where the server's feed reads
/// them as they come.
pub fn stream_file(journal: &str) -> host::Sink {
    aloud::writer(journal, |p| p.kind != "part")
}

/// Two sinks as one.
pub fn stream_both(a: host::Sink, b: host::Sink) -> host::Sink {
    std::sync::Arc::new(move |p: &host::Piece| {
        a(p);
        b(p);
    })
}
pub use journal::Journal;
pub use live::{LiveHost, Shared};
pub use runtime::Outcome;
pub use serde_json::Value;
pub use testing::TestReport;

use crate::real::Real as _;
use runtime::{Observer, Runtime};
use std::path::{Path, PathBuf};

/// Lines of the n-th file of a program are numbered from n million, so one
/// number says both which file and which line.
pub(crate) const FILE_SPAN: usize = 1_000_000;

/// A parsed and checked program. Holding one means the compiler's rules
/// passed: every task has its `ensure`, every failure reaches a human.
pub struct Program {
    /// Shared, not copied: every run, and every parallel branch of one, reads
    /// this same tree, and a large program's is tens of megabytes.
    pub file: std::sync::Arc<ast::File>,
    /// The fingerprint a run records and refuses to resume without.
    pub plan: String,
    /// The files it was read from, the entry first.
    pub files: Vec<String>,
    /// The directory the program lives in: where its `tools.lock` is.
    pub root: PathBuf,
    /// The model `--model` put its agents on (`on_model::put_on`): an earlier
    /// version a run resumes on is put on it too, not on the model it names.
    pub on_model: Option<String>,
}

/// A file as it stands from the program's folder; what stands elsewhere, by
/// the name it was found under.
fn from_folder(file: &str, root: &Path) -> String {
    let real = |p: &Path| p.real().unwrap_or_else(|_| p.to_path_buf());
    let (f, r) = (real(Path::new(file)), real(root));
    let from = f.strip_prefix(&r).map(real::shown);
    from.unwrap_or_else(|_| file.trim_start_matches("./").to_string())
}

pub(crate) fn locate(err: &str, files: &[String]) -> String {
    let parsed = err
        .strip_prefix("line ")
        .and_then(|r| r.split_once(':'))
        .and_then(|(n, rest)| n.parse::<usize>().ok().map(|n| (n, rest)));
    match parsed {
        Some((n, rest)) => {
            let file = files
                .get(n / FILE_SPAN)
                .or(files.first())
                .map(String::as_str)
                .unwrap_or("");
            format!("{file}:{}:{rest}", n % FILE_SPAN)
        }
        None => format!("{}: {err}", files.first().map(String::as_str).unwrap_or("")),
    }
}

/// Everything the compiler refuses a whole program for, each pass on a
/// program the one before found nothing to say about.
pub fn verify(file: &mut ast::File) -> Vec<String> {
    let before = (!file.trials.is_empty()).then(|| file.clone());
    let mut errs = verify_as_written(file);
    if let (Some(before), true) = (before, errs.is_empty()) {
        errs = trial::check(file);
        // Each run has one or the other: the program is right with each.
        if errs.is_empty() {
            errs = trial::verified(&before, verify_as_written);
        }
    }
    errs
}

/// What every pass takes for done: the types the engine gives, the names
/// linked, what is said once for many steps written into each. One place, for
/// the compiler and for the analyzer, which reads a program that has errors.
/// What is refused on the way and leaves the rest readable goes to `aside`;
/// past what is given back, nothing else can be read.
pub(crate) fn prepared(file: &mut ast::File, aside: &mut Vec<String>) -> Vec<String> {
    // What each step is of the conversation its workflow shares, and then
    // what stands around steps: both are written in before anything is read.
    aside.extend(talk::settle(file));
    aside.extend(around::settle(file));
    // What carried work and shared notes read as, and which workflow reads
    // which shared notes.
    keep::item_types(file);
    // A sign-in with a name stands in each set that uses it.
    aside.extend(signs::settle(file));
    // What a package brings reaches what the program lets it, and no more.
    aside.extend(brings::check(file));
    aside.extend(span::settle(file));
    // The code a model writes acts where it works on the program's files;
    // a process a program starts is held as its program is.
    aside.extend(code::settle(file));
    // Which host a key goes to is for the program to say.
    hosts::settle(file);
    secrets::settle(file);
    // A schedule that names no zone keeps the program's clock: its
    // `cron "0 9 * * *"` is nine where the program's day is.
    // What begins at a shift's own moments is given them first.
    aside.extend(shift::settle(file));
    aside.extend(choice::check(file));
    if let Some((z, _)) = file.zone.clone().filter(|(z, _)| zone::parse(z).is_ok()) {
        for w in &mut file.workflows {
            for s in &mut w.body.schedules {
                s.zone.get_or_insert_with(|| z.clone());
            }
        }
    }
    // The type of a turn of each session, before anything reads a type.
    let mut errs = memory::derive_types(file);
    errs.extend(failure::derive_types(file));
    errs.extend(work::derive_types(file));
    errs.extend(staff::derive_types(file));
    errs.extend(endpoint::derive_types(file));
    errs.extend(others::derive_types(file));
    errs.extend(reply::derive_types(file));
    errs.extend(a2a::calls::derive_types(file));
    errs.extend(marks::derive_types(file));
    // Types that take types, and the methods of each type, are in place
    // before anything reads them.
    errs.extend(generic::prepare(file));
    // What a value is given to is settled before anything is checked.
    if errs.is_empty() {
        errs = link::link(file);
    }
    unrecorded::what_is_undone(file);
    // What a field is where nothing says it, before a value of the type is
    // read or made.
    if errs.is_empty() {
        errs = usual::settle(file);
    }
    // What each agent holds its tasks to is written into them before their
    // checks are read.
    if errs.is_empty() {
        errs = house::apply(file);
    }
    desks::apply(file);
    webhook::give_roles(file);
    staff::of_the_case(file);
    errs
}

fn verify_as_written(file: &mut ast::File) -> Vec<String> {
    let mut aside = vec![];
    let mut errs = prepared(file, &mut aside);
    if !aside.is_empty() {
        return aside;
    }
    if errs.is_empty() {
        about::begin();
        errs = check::check(file);
    }
    // Which question each `release`, `pass` and `restart` is of.
    if errs.is_empty() {
        errs = moves::aim(file);
    }
    // Types are worked out on a program whose names all resolve. They say
    // which `fn` each method call is a call of: after them, none is left
    // as a method.
    if errs.is_empty() {
        let next = generic::number(file);
        {
            let (said, settled) = types::settle(file, next);
            errs = said;
            if errs.is_empty() {
                errs = generic::settle(file, settled);
                link::lean(file);
            }
        }
    }
    // Where its agents go is followed in a program whose values all have
    // their types.
    if errs.is_empty() {
        errs = flow::analyze(file).errs;
    }
    // Where text that came from outside goes, in a program whose names all
    // have their types.
    if errs.is_empty() {
        errs = taint::analyze(file);
    }
    // Whether what its budgets limit is counted.
    if errs.is_empty() {
        errs = spending::check(file);
    }
    // Who its people are, in a program that is right but for their names.
    if errs.is_empty() {
        errs = staff::settle(file);
    }
    errs
}

/// The files of a program read and put together, before anything is checked.
pub(crate) struct Merged {
    pub file: ast::File,
    /// The files it was read from, the entry first.
    pub files: Vec<String>,
    /// Their texts, in the same order.
    pub sources: Vec<String>,
    /// The same, as the plan is made of them: without what a program and its
    /// steps say of themselves.
    pub planned: Vec<String>,
    pub text_sources: Vec<String>,
    pub root: PathBuf,
}

/// Texts that stand for files not saved yet: an editor's open documents.
static OVERLAY: std::sync::Mutex<Vec<(PathBuf, String)>> = std::sync::Mutex::new(Vec::new());

/// Says what a file holds for as long as it is open in an editor: the
/// loader reads this in place of the disk. `None` forgets it.
pub fn overlay(path: &Path, text: Option<String>) {
    let key = path.real().unwrap_or(path.to_path_buf());
    let mut all = OVERLAY.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(p, _)| p != &key);
    if let Some(text) = text {
        all.push((key, text));
    }
}

/// `import "prompts/brief.md" as brief(ticket: Text, team: Text)`: a text
/// kept in a file, with places for values. It is read as the `fn` it
/// stands for, `fn brief(ticket: Text, team: Text) -> Text = "..."`: each
/// `{name}` of the file is one of its inputs, and each input is read by
/// the file, or the program is refused. Gives the source as the parser
/// reads it (the same lines, so that every error points where it should)
/// and the files' texts.
fn with_texts(
    src: &str,
    dir: &Path,
    root: &Path,
    shown: &str,
) -> Result<(String, Vec<String>), Vec<String>> {
    use lexer::Tok;
    if !src.contains("import") {
        return Ok((src.to_string(), vec![]));
    }
    // A file that cannot be read is said by the parser, as it always was.
    let Ok(toks) = lexer::lex(src) else {
        return Ok((src.to_string(), vec![]));
    };
    let word =
        |i: usize, w: &str| matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Ident(x)) if x == w);
    let sym =
        |i: usize, s: &str| matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Sym(x)) if *x == s);
    let (mut out, mut from, mut read) = (String::new(), 0, vec![]);
    let mut i = 0;
    while i < toks.len() {
        let (Some(Tok::Str(path)), Some(Tok::Ident(name))) = (
            toks.get(i + 1).map(|t| &t.tok),
            toks.get(i + 3).map(|t| &t.tok),
        ) else {
            i += 1;
            continue;
        };
        if !(word(i, "import") && word(i + 2, "as") && sym(i + 4, "(")) {
            i += 1;
            continue;
        }
        let at = format!("{shown}:{}", toks[i].line);
        let (mut depth, mut j) = (0usize, i + 4);
        let mut inputs: Vec<&str> = vec![];
        loop {
            match toks.get(j).map(|t| &t.tok) {
                Some(Tok::Sym("(")) => depth += 1,
                Some(Tok::Sym(")")) => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Some(Tok::Ident(n))
                    if depth == 1 && sym(j + 1, ":") && (sym(j - 1, "(") || sym(j - 1, ",")) =>
                {
                    inputs.push(n)
                }
                None | Some(Tok::Eof) => {
                    return Err(vec![format!(
                        "{at}: `import \"{path}\" as {name}(` is not closed"
                    )])
                }
                _ => {}
            }
            j += 1;
        }
        let path = path.replace([lexer::OPEN, lexer::CLOSE], "");
        if path.ends_with(".leash") {
            return Err(vec![format!(
                "{at}: `as {name}(...)` is for text files; a `.leash` file is imported whole"
            )]);
        }
        let target = dir.join(&path);
        if target.exists() && !target.real().is_ok_and(|t| t.starts_with(root)) {
            return Err(vec![format!(
                "{at}: import \"{path}\" is outside the program's directory"
            )]);
        }
        let content =
            documents::named(&path, dir).map_err(|e| vec![format!("{at}: import: {e}")])?;
        let text = content.trim_end();
        // The text, written as the program would write it between quotes.
        // What stands between its braces is code and is left as it is.
        let mut said = String::new();
        let mut names: Vec<String> = vec![];
        let mut read_names: Vec<String> = vec![];
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            match c {
                '\\' if rest[1..].starts_with(['{', '}']) => {
                    said.push_str(&rest[..2]);
                    rest = &rest[2..];
                    continue;
                }
                '{' => {
                    if let Some(end) = parser::closing(rest) {
                        let inner = &rest[1..end];
                        let read = lexer::lex(inner);
                        // A style, a script: said where it stands, in the
                        // file it is written in.
                        let odd = inner.contains([';', ':', '\n', '#']);
                        let json = inner.trim_start().starts_with('"') || inner.trim().is_empty();
                        if odd
                            && !json
                            && (read.is_err() || parser::parse_condition(inner).is_err())
                        {
                            let before = &text[..text.len() - rest.len()];
                            let line = before.matches('\n').count() + 1;
                            return Err(vec![format!(
                                "{}:{line}: {}. A style or a script is easier kept in a file of its own, imported without brackets (`import \"style.css\" as style`): its braces are its own",
                                target.display(),
                                "what stands between `{` and `}` in a text is a value, and this is none: a brace meant as itself is written `\\{`"
                            )]);
                        }
                        let toks = read.unwrap_or_default();
                        let items: Vec<&str> = toks
                            .windows(2)
                            .filter_map(|w| match (&w[0].tok, &w[1].tok) {
                                (Tok::Ident(n), Tok::Sym("=>")) => Some(n.as_str()),
                                _ => None,
                            })
                            .collect();
                        for (k, t) in toks.iter().enumerate() {
                            if let Tok::Ident(n) = &t.tok {
                                let first = n.split('.').next().unwrap_or("").to_string();
                                // A name read, not a function called, a
                                // method asked or the item of `x => ...`.
                                let called = matches!(
                                    toks.get(k + 1).map(|t| &t.tok),
                                    Some(Tok::Sym("(" | "=>"))
                                );
                                let asked =
                                    k > 0 && matches!(toks[k - 1].tok, Tok::Sym("." | "?."));
                                if !called && !asked && !items.contains(&first.as_str()) {
                                    read_names.push(first.clone());
                                }
                                names.push(first);
                            }
                        }
                        said.push_str(&rest[..=end]);
                        rest = &rest[end + 1..];
                        continue;
                    }
                    said.push('{');
                }
                '\\' => said.push_str("\\\\"),
                '"' => said.push_str("\\\""),
                '\n' => said.push_str("\\n"),
                '\r' => {}
                c => said.push(c),
            }
            rest = &rest[c.len_utf8()..];
        }
        // A name the file reads is one it is given: it sees nothing else.
        if let Some(unknown) = read_names.iter().find(|n| {
            !inputs.contains(&n.as_str())
                && !matches!(
                    n.as_str(),
                    "today" | "started" | "none" | "true" | "false" | ""
                )
                && !n.chars().next().is_some_and(char::is_uppercase)
        }) {
            let given = if inputs.is_empty() {
                "nothing".to_string()
            } else {
                inputs
                    .iter()
                    .map(|i| format!("`{i}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            return Err(vec![format!(
                "{at}: `{path}` reads `{{{unknown}}}`, and is given only {given}: a text with places for values sees what it is given and nothing else; add `{unknown}: Type` to `as {name}(...)` and give it where the text is used, or write `\\{{{unknown}\\}}` for the braces themselves"
            )]);
        }
        if let Some(unread) = inputs.iter().find(|n| !names.iter().any(|x| x == *n)) {
            return Err(vec![format!(
                "{at}: `{path}` is given `{unread}` and never reads it: write `{{{unread}}}` where it belongs in the file, or take the input away"
            )]);
        }
        // The same number of lines as the import took.
        let lines = src[toks[i].start..toks[i + 4].start].matches('\n').count();
        out.push_str(&src[from..toks[i].start]);
        out.push_str(&format!(
            "fn {name}{} -> Text = \"{said}\"{}",
            &src[toks[i + 4].start..toks[j].end],
            "\n".repeat(lines)
        ));
        from = toks[j].end;
        read.push(content);
        i = j + 1;
    }
    out.push_str(&src[from..]);
    Ok((out, read))
}

pub(crate) fn read_source(p: &Path) -> std::io::Result<String> {
    let key = p.real().unwrap_or(p.to_path_buf());
    let held = OVERLAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(o, _)| o == &key)
        .map(|(_, t)| t.clone());
    match held {
        Some(t) => Ok(t),
        None => std::fs::read_to_string(p),
    }
}

thread_local! {
    /// Whether the last `merge` stopped on a file that could not be read as
    /// Leash at all, rather than on what the files say of each other.
    static SYNTAX: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// For an editor: what each name of each file stands for, kept by the
    /// `merge` that runs while someone asks for it.
    static TRACE: std::cell::RefCell<Option<Vec<Vec<parser::Stretch>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f`, and gives with its answer what the last program it read says
/// of each name: one list for each file, in the order of the files.
pub(crate) fn traced<T>(f: impl FnOnce() -> T) -> (T, Vec<Vec<parser::Stretch>>) {
    TRACE.with(|t| *t.borrow_mut() = Some(vec![]));
    let out = f();
    (
        out,
        TRACE.with(|t| t.borrow_mut().take()).unwrap_or_default(),
    )
}

/// What is traced so far, taken out (the files of the last program read, in
/// order), when something is being traced.
pub(crate) fn trace_take() -> Option<Vec<Vec<parser::Stretch>>> {
    TRACE.with(|t| t.borrow_mut().as_mut().map(std::mem::take))
}

/// Puts back what is traced, when something is being traced.
pub(crate) fn trace_put(files: Vec<Vec<parser::Stretch>>) {
    TRACE.with(|t| {
        if let Some(kept) = t.borrow_mut().as_mut() {
            *kept = files;
        }
    });
}

/// `f` with nothing traced: a file read on the side (another member of a
/// workspace, read for what it declares) leaves the trace of the program
/// being read as it was.
pub(crate) fn untraced<T>(f: impl FnOnce() -> T) -> T {
    // Put back on the way out, a panic included: analyze's `pass` catches
    // one on an editor's thread, which then answers its next request.
    struct Back(Option<Vec<Vec<parser::Stretch>>>);
    impl Drop for Back {
        fn drop(&mut self) {
            let kept = self.0.take();
            TRACE.with(|t| *t.borrow_mut() = kept);
        }
    }
    let _back = Back(TRACE.with(|t| t.borrow_mut().take()));
    f()
}

/// `f`, run for a program read on the side (another member of a workspace,
/// read or checked for what it gives), with what the program being read
/// keeps on the thread as it was: its trace, the fields its checker read for
/// an editor, whether its files read as Leash, and the queues and rules its
/// files declare. Without it, a member's reads land in the editor data of
/// the program that takes from it, by that member's file numbers.
pub(crate) fn aside<T>(f: impl FnOnce() -> T) -> T {
    // Put back on the way out, a panic included, as `untraced` does.
    struct Back(bool, parser::Declares);
    impl Drop for Back {
        fn drop(&mut self) {
            parser::declared_elsewhere(std::mem::take(&mut self.1));
            SYNTAX.with(|s| s.set(self.0));
        }
    }
    let _back = Back(SYNTAX.with(|s| s.get()), parser::elsewhere_take());
    untraced(|| types::unrecorded(f))
}

/// The text an editor holds for a file, when it holds one.
pub(crate) fn overlaid(p: &Path) -> Option<String> {
    let key = p.real().unwrap_or(p.to_path_buf());
    OVERLAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(o, _)| o == &key)
        .map(|(_, t)| t.clone())
}

pub(crate) fn stopped_on_syntax() -> bool {
    SYNTAX.with(|s| s.get())
}

pub(crate) fn merge(path: &str, locking: bool) -> Result<Merged, Vec<String>> {
    merge_with(path, locking, true)
}

/// `uses` false: the program as its own files say it, with the names it
/// `use`s from other members of its workspace left out. What another member
/// reads of this one's interface is read so, which is what lets two members
/// use each other.
pub(crate) fn merge_with(path: &str, locking: bool, uses: bool) -> Result<Merged, Vec<String>> {
    SYNTAX.with(|s| s.set(false));
    // What the reader cannot read is said first and alone, of every file:
    // the rest is not known until it can.
    let mut unread = vec![];
    let merged = merge_read(path, locking, uses, &mut unread);
    if unread.is_empty() {
        return merged;
    }
    SYNTAX.with(|s| s.set(true));
    Err(unread)
}

/// `unread`: the syntax errors of the files, each a file left out of the rest.
fn merge_read(
    path: &str,
    locking: bool,
    uses: bool,
    unread: &mut Vec<String>,
) -> Result<Merged, Vec<String>> {
    let entry = if Path::new(path).is_dir() {
        let main = Path::new(path).join("main.leash");
        if !main.exists() && workspace::is_workspace(path) {
            return Err(vec![format!(
                "{path}: this is a workspace, not a program: `leash check`, `leash test`, `leash org` and `leash serve` take it, and each of its members is a program of its own"
            )]);
        }
        if !main.exists() {
            return Err(vec![format!(
                "{path}: no main.leash here, so this folder is not a program: a program is a folder whose entry is its `main.leash` (every `.leash` below it is part of it), or a single `.leash` file; a workspace is a folder with a `{}`",
                workspace::FILE
            )]);
        }
        main
    } else {
        PathBuf::from(path)
    };
    // A file that is not a `main.leash` is a program of its own: it and
    // what it imports, not the files beside it.
    let alone = entry.file_name().is_some_and(|n| n != "main.leash");
    // From the entry's full path: `main.leash` alone has the empty path
    // for its folder, which names no folder at all.
    let root = entry
        .real()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|d| d.join(&entry))
                .and_then(|e| e.parent().map(Path::to_path_buf))
        })
        .unwrap_or_default();
    // The packages it declares, and theirs: each a folder whose files are
    // read with the program's, under the package's name.
    let mounts = packages::resolve(&root, &entry).map_err(|e| vec![e])?;
    let _documents = documents::of(&root).map_err(|e| vec![e])?;
    let entry_canon = entry.real().unwrap_or(entry.clone());
    // The packages the program itself names: the only ones its files reach.
    let direct: Vec<String> = packages::declared(&read_source(&entry).unwrap_or_default())
        .into_iter()
        .map(|d| d.name)
        .collect();
    // The module of a file, and the package it is in: a package's files are
    // modules under its name (`support::tasks::classify`).
    let module_at = |canon: &Path| -> (String, Option<usize>) {
        let home = mounts
            .iter()
            .enumerate()
            .filter(|(_, m)| canon.starts_with(&m.dir))
            .max_by_key(|(_, m)| m.dir.as_os_str().len());
        match home {
            Some((i, m)) => {
                let inner = module_of(&m.dir, canon);
                let module = if inner.is_empty() {
                    m.name.clone()
                } else {
                    format!("{}::{inner}", m.name)
                };
                (module, Some(i))
            }
            None => (module_of(&root, canon), None),
        }
    };
    let package_files = || {
        let mut out = vec![];
        for m in &mounts {
            out.push(m.dir.join("main.leash"));
            leash_files(&m.dir, &mut out);
        }
        out
    };
    // What a package declares and does not bring: its agents, models and
    // tools, each by its full name, with what it is.
    let mut dropped: std::collections::HashMap<String, &'static str> = Default::default();
    // The notes, the queues and what is remembered are the whole program's: by
    // their plain names, and by the path of the file that declares them.
    let mut shared: std::collections::HashMap<String, String> = Default::default();
    // The program's own top: its first folders and the names its top
    // declares, which no package may be named like.
    let mut program_top: std::collections::HashSet<String> = Default::default();
    // First the files and the names they declare: the entry, what it
    // imports, and every `.leash` under the program's directory (a
    // folder with a `main.leash` of its own is another program).
    // `workflows/email.leash` is the module `workflows::email`.
    let mut order: Vec<(PathBuf, String, String, String, Option<usize>)> = vec![];
    // What the types each file reads from schemas were written out as.
    let mut held: std::collections::HashMap<PathBuf, openapi::held::Read> = Default::default();
    // What each gRPC service it names says of itself.
    let mut protos: std::collections::HashMap<(PathBuf, String), proto::Read> = Default::default();
    // And by the file and the name of the `api`: what its document says.
    let mut brokers = std::collections::HashMap::new();
    let mut documents: std::collections::HashMap<(PathBuf, String), openapi::called::Read> =
        Default::default();
    // The texts of the files imported with inputs (`as brief(ticket: Text)`).
    let mut given_texts: Vec<String> = vec![];
    let mut seen: Vec<PathBuf> = vec![];
    let mut declared: std::collections::HashSet<String> = Default::default();
    let mut found_files: Vec<String> = vec![];
    let mut public: std::collections::HashSet<String> = Default::default();
    // Each tool of a set that is not public: its name, its module, its set.
    let mut private_tools: Vec<(String, String, String)> = vec![];
    // What the program lets each package bring besides its code, by the full
    // names of its sets and agents: known once the program's own
    // `main.leash`, which comes first, is read.
    let mut brings: Vec<(Option<ast::Brings>, usize)> = vec![(None, 0); mounts.len()];
    // Those of their tools that the program calls otherwise.
    let renamed = |brings: &[(Option<ast::Brings>, usize)], pkg: Option<usize>| {
        let said = pkg.and_then(|i| brings[i].0.as_ref());
        let all = said.into_iter().flat_map(|b| &b.tools);
        all.flat_map(|(_, as_, _)| as_.clone()).collect::<Vec<_>>()
    };
    // The queues and rules of every file, before any is read: a step may
    // name a queue another file declares.
    struct Forget;
    impl Drop for Forget {
        fn drop(&mut self) {
            parser::declared_elsewhere(Default::default());
        }
    }
    let _forget = Forget;
    // Written for a later Leash: that is said, and nothing of what this one
    // cannot read of it.
    let mut too_new = None;
    {
        let mut files = vec![entry.clone()];
        if !alone {
            leash_files(&root, &mut files);
        }
        files.extend(package_files());
        let mut all = parser::Declares::default();
        for f in files {
            let Ok(src) = read_source(&f) else { continue };
            too_new = too_new.or_else(|| marks::too_new(&src).map(|w| (f.clone(), w)));
            let canon = f.real().unwrap_or(f.clone());
            let (module, _) = module_at(&canon);
            all.add(parser::Declares::of(&src), &module);
        }
        parser::declared_elsewhere(all);
    }
    // A file found under the program's folder is named from where the entry
    // was named, as the entry is: `shop/care/scratch.leash` beside
    // `shop/care/main.leash`, not one by its full path and one not.
    let shown_of = |p: &Path| -> String {
        let shown = match (p.strip_prefix(&root), entry.parent()) {
            (Ok(rel), Some(at)) if p.is_absolute() && !entry.is_absolute() => at.join(rel),
            _ => p.to_path_buf(),
        };
        real::shown(shown)
    };
    if let Some((file, (line, why))) = too_new {
        return Err(vec![format!("{}:{line}: {why}", shown_of(&file))]);
    }
    let mut queue = vec![(entry.clone(), String::new())];
    let mut walked = false;
    loop {
        let Some((p, from)) = queue.pop() else {
            if walked || (alone && mounts.is_empty()) {
                break;
            }
            walked = true;
            let mut found = vec![];
            if !alone {
                leash_files(&root, &mut found);
            }
            found.sort();
            let mut theirs = package_files();
            theirs.sort();
            for p in found.into_iter().chain(theirs).rev() {
                queue.push((p, String::new()));
            }
            continue;
        };
        let canon = p.real().unwrap_or(p.clone());
        if seen.contains(&canon) {
            continue;
        }
        seen.push(canon.clone());
        let shown = shown_of(&p);
        let p_dir = p.parent().unwrap_or(Path::new("."));
        let src = read_source(&p).map_err(|e| vec![format!("{from}{shown}: {e}")])?;
        let (module, pkg) = module_at(&canon);
        // A package's files reach no further than its own folder.
        let file_root = pkg.map(|i| mounts[i].dir.clone()).unwrap_or(root.clone());
        found_files.push(shown.clone());
        // As the parser reads it: a text imported with inputs is an `fn`.
        let (read_as, texts) = with_texts(
            &src,
            p.parent().unwrap_or(Path::new(".")),
            &file_root,
            &shown,
        )?;
        given_texts.extend(texts);
        // And a type kept in a schema is the type it stands for.
        let schemas =
            openapi::held::written_out(&read_as, p.parent().unwrap_or(Path::new(".")), &file_root)
                .map_err(|(line, why)| vec![format!("{shown}:{line}: {why}")])?;
        given_texts.extend(schemas.files.iter().map(|(_, text)| text.clone()));
        let read_as = schemas.text.clone();
        held.insert(p.clone(), schemas);
        let others = renamed(&brings, pkg);
        let f = brings::renaming(&others, || {
            parser::parse_whole(&read_as, (found_files.len() - 1) * FILE_SPAN, None)
        });
        let f = match f {
            Ok(f) => f,
            Err(errors) => {
                unread.extend(errors.iter().map(|e| locate(e, &found_files)));
                continue;
            }
        };
        // What a service that speaks gRPC says of itself is part of it.
        for of in f.tools.iter().filter_map(|e| e.proto.as_ref()) {
            let read = proto::read(&of.path, p_dir, &file_root).map_err(|why| {
                vec![format!(
                    "{shown}:{}: `proto: {:?}`: {why}",
                    of.line % FILE_SPAN,
                    of.path
                )]
            })?;
            given_texts.extend(read.files.iter().map(|(_, text)| text.clone()));
            protos.insert((p.clone(), of.path.clone()), read);
        }
        // And what a document says of the operations its tools name.
        for e in &f.tools {
            let Some(of) = &e.document else { continue };
            let asked: Vec<String> = (e.apis.iter())
                .filter(|t| t.method == ast::Operation::WORD)
                .map(|t| t.path.clone())
                .collect();
            let read =
                openapi::called::read(&of.path, p_dir, &file_root, &asked).map_err(|why| {
                    vec![format!(
                        "{shown}:{}: `openapi: {:?}`: {why}",
                        of.line % FILE_SPAN,
                        of.path
                    )]
                })?;
            given_texts.extend(read.files.iter().map(|(_, text)| text.clone()));
            documents.insert((p.clone(), e.name.clone()), read);
        }
        // And what one says of the broker an `events` block speaks to.
        for d in &f.events {
            let Some(of) = &d.document else { continue };
            let ears: Vec<&ast::Webhook> = f.webhooks.iter().filter(|h| h.of(&d.name)).collect();
            let read = asyncapi::read(d, &ears, p_dir, &file_root).and_then(|read| {
                let url = match (&d.url, &d.url_var) {
                    (None, None) => Some(read.address(d).map_err(|why| (None, why))?),
                    _ => None,
                };
                Ok((std::sync::Arc::new(read), url))
            });
            let (read, url) = read.map_err(|(line, why)| {
                vec![match line {
                    Some(l) => format!("{shown}:{}: events {}: {why}", l % FILE_SPAN, d.name),
                    None => format!(
                        "{shown}:{}: `asyncapi: {:?}`: {why}",
                        of.line % FILE_SPAN,
                        of.path
                    ),
                }]
            })?;
            given_texts.extend(read.files.iter().map(|(_, text)| text.clone()));
            brokers.insert((p.clone(), d.name.clone()), (read, url));
        }
        let full = |name: &str| {
            if module.is_empty() {
                name.to_string()
            } else {
                format!("{module}::{name}")
            }
        };
        // A package is declared by the program's main.leash, or by a
        // package's own.
        let an_entry =
            canon == entry_canon || pkg.is_some_and(|i| canon == mounts[i].dir.join("main.leash"));
        if let Some(d) = f.packages.first().filter(|_| !an_entry) {
            return Err(vec![format!(
                "{shown}:{}: `package {}` is declared in the program's main.leash, where every package it reads is listed",
                d.line % FILE_SPAN,
                d.name
            )]);
        }
        if canon == entry_canon {
            for d in &f.packages {
                if let Some(i) = mounts.iter().position(|m| m.name == d.name) {
                    let mut b = d.brings.clone();
                    if let Some(b) = &mut b {
                        let sets = b.tools.iter_mut().map(|(n, ..)| n);
                        for n in sets.chain(b.agents.iter_mut().map(|(n, _)| n)) {
                            *n = format!("{}::{n}", d.name);
                        }
                    }
                    brings[i] = (b, d.line);
                }
            }
        }
        if pkg.is_none() && !module.is_empty() {
            let notes = f.shared_notes.iter().map(|n| &n.name);
            let queues = f.queues.iter().map(|q| &q.name);
            for n in notes
                .chain(queues)
                .chain(f.memories.iter().map(|m| &m.name))
            {
                shared.insert(full(n), n.clone());
            }
        }
        // In a module, a name says one thing: its `public` is then the
        // declaration's, not the name's.
        let mut list = parser::declared_list(&f);
        if let Some(i) = pkg {
            // What a package keeps for itself: its agents, models and tools
            // apply to it alone, and are no names of the program, but for
            // what the program lets it bring. The models come with the agents.
            let let_in = brings[i].0.clone().unwrap_or_default();
            let mut own: Vec<(String, &'static str)> = vec![];
            own.extend(f.agents.iter().map(|a| (a.name.clone(), "an agent")));
            own.extend(f.models.iter().map(|m| (m.name.clone(), "a model")));
            own.extend(
                f.tools
                    .iter()
                    .chain(f.handler_sets.iter())
                    .filter(|e| !e.builtin && !e.hub)
                    .map(|e| (e.name.clone(), "a set of tools")),
            );
            for (n, kind) in own {
                let name = full(&n);
                let comes = match kind {
                    "an agent" => let_in.agents.iter().any(|(x, _)| *x == name),
                    "a model" => !let_in.agents.is_empty(),
                    _ => let_in.tools.iter().any(|(x, ..)| *x == name),
                };
                if !comes {
                    list.retain(|x| x != &n);
                    dropped.insert(name, kind);
                }
            }
        } else if module.is_empty() {
            program_top.extend(list.iter().cloned());
        } else {
            program_top.insert(module.split("::").next().unwrap_or("").to_string());
        }
        if !module.is_empty() {
            let mut sorted = list.clone();
            sorted.sort();
            if let Some(w) = sorted.windows(2).find(|w| w[0] == w[1]) {
                return Err(vec![format!(
                    "{shown}: two declarations are named `{}` in `{module}`: in a module, a name says one thing",
                    w[0]
                )]);
            }
            // A set of tools that is not public keeps its tools too.
            for e in f.tools.iter().filter(|e| !e.builtin && !e.hub) {
                if !f.public.contains(&e.name) && !dropped.contains_key(&full(&e.name)) {
                    for t in e.names.iter().filter(|n| *n != ast::EVERY) {
                        private_tools.push((t.clone(), module.clone(), full(&e.name)));
                    }
                }
            }
        }
        for n in list {
            if f.public.contains(&n) {
                public.insert(full(&n));
            }
            declared.insert(full(&n));
        }
        for import in f.imports.iter().rev() {
            let target = p.parent().unwrap_or(Path::new(".")).join(&import.path);
            let at = format!("{shown}:{}", import.line % FILE_SPAN);
            if documents::is_address(&import.path) && import.path.ends_with(".leash") {
                return Err(vec![format!(
                    "{at}: import \"{}\": the code of another program is a package, held to a commit: `package lib from \"https://...\" at \"v1.0.0\"`",
                    import.path
                )]);
            }
            // A program is its directory: it does not reach outside it.
            let inside = target.real().is_ok_and(|t| t.starts_with(&file_root));
            if target.exists() && !inside {
                return Err(vec![format!(
                    "{at}: import \"{}\" is outside the program's directory",
                    import.path
                )]);
            }
            if import.alias.is_none() && import.path.ends_with(".leash") {
                queue.push((target, format!("{at}: import: ")));
            }
        }
        order.push((p, src, module, read_as, pkg));
    }
    if !unread.is_empty() {
        return Err(vec![]);
    }
    // A package is not named like the program's own folders and names.
    for m in &mounts {
        if program_top.contains(&m.name) {
            return Err(vec![format!(
                "{}: the package `{}` is named like the program's own `{}` (a folder or a name at its top): give the package another name (`package {}_lib from ...`)",
                entry.display(),
                m.name,
                m.name,
                m.name
            )]);
        }
    }
    // Each file of a package that names a tool, where: a package brings no
    // tools, so the program must hold each one it uses.
    let mut package_tool_uses: Vec<(String, usize, String, usize)> = vec![];
    // The tools each package declares for itself.
    let mut package_tools: Vec<Vec<(String, String)>> = vec![vec![]; mounts.len()];
    // Where the `policy` of each stands.
    let mut package_policy: Vec<Option<String>> = vec![None; mounts.len()];
    // The workflows and tasks of the packages: each with where it is written.
    let mut package_flows: Vec<(String, String, usize, usize, usize)> = vec![];
    // A package's workflows left out, each with where it was and why; and
    // every name of a package each file reaches.
    let mut left_out: Vec<LeftOut> = vec![];
    let mut all_reached: Vec<(String, usize, String)> = vec![];

    let mut files: Vec<String> = vec![];
    let mut merged = ast::File::default();
    let mut sources: Vec<String> = vec![];
    let mut planned: Vec<String> = vec![];
    let mut text_sources: Vec<String> = given_texts;
    let tracing = TRACE.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(kept) = t.as_mut() {
            kept.clear();
        }
        t.is_some()
    });
    // The files that hold a policy with a name (`failures patient { ... }`)
    // are read once before the others: what it says is written in wherever
    // it is used.
    let mut rounds: Vec<(usize, bool, _)> = vec![];
    for (i, one) in order.iter().enumerate() {
        if !parser::Declares::of(&one.3).failures.is_empty() {
            rounds.push((i, true, one.clone()));
        }
    }
    rounds.extend(
        order
            .into_iter()
            .enumerate()
            .map(|(i, one)| (i, false, one)),
    );
    for (idx, ahead, (p, src, module, read_as, pkg)) in rounds {
        let shown = shown_of(&p);
        let file_root = pkg.map(|i| mounts[i].dir.clone()).unwrap_or(root.clone());
        // The packages this file reaches: the program's, or the package's own.
        let sees: Vec<String> = match pkg {
            Some(i) => {
                let mut v = mounts[i].deps.clone();
                v.push(mounts[i].name.clone());
                v
            }
            None => direct.clone(),
        };
        let package_name = pkg.map(|i| mounts[i].name.clone());
        // What is wrong in a package's file, each with whether it names
        // what the package keeps for itself.
        let package_errs = std::cell::RefCell::new(Vec::<(usize, String, Option<Names>)>::new());
        // Every name the file reaches, by line: a package's declaration left
        // out is named by none.
        let reached = std::cell::RefCell::new(Vec::<(usize, String)>::new());
        if !ahead {
            files.push(shown.clone());
        }
        // A name is looked for in the file's own module, then in each
        // folder above it, up to the program's top: a file deeper down
        // reads what is declared higher up, and reaches deeper with a
        // path (`workflows::email::Example`).
        let parts: Vec<&str> = if module.is_empty() {
            vec![]
        } else {
            module.split("::").collect()
        };
        // What is not `public` is seen by its own module and those below
        // it only: reached from elsewhere, it is named in an error.
        let hidden = std::cell::RefCell::new(Vec::<(usize, String)>::new());
        if tracing && !ahead {
            let plain = |name: &str, _: usize| -> Option<String> {
                (0..=parts.len()).rev().find_map(|k| {
                    let cand = if k == 0 {
                        name.to_string()
                    } else {
                        format!("{}::{name}", parts[..k].join("::"))
                    };
                    named_by_file(&cand, &declared)
                })
            };
            let seen = parser::mentions(&src, &plain);
            TRACE.with(|t| {
                if let Some(kept) = t.borrow_mut().as_mut() {
                    kept.push(seen);
                }
            });
        }
        // A package's names are looked for in the package, up to its own
        // top, and not in the program that reads it.
        let lowest = if pkg.is_some() { 1 } else { 0 };
        let first_of = |n: &str| n.split("::").next().unwrap_or("").to_string();
        let resolve = |name: &str, line: usize| -> Option<String> {
            let seen_as = |cand: String| -> String {
                let home = cand.rsplit_once("::").map(|(m, _)| m).unwrap_or("");
                let below =
                    home.is_empty() || module == home || module.starts_with(&format!("{home}::"));
                if !below && !public.contains(&cand) {
                    hidden.borrow_mut().push((line, cand.clone()));
                }
                // A name of a package this file does not declare.
                let top = first_of(&cand);
                if cand.contains("::")
                    && !sees.contains(&top)
                    && package_name.as_deref() != Some(top.as_str())
                    && mounts.iter().any(|m| m.name == top)
                {
                    let who = match &package_name {
                        Some(p) => format!("the package `{p}`"),
                        None => "this program".to_string(),
                    };
                    package_errs.borrow_mut().push((
                        line,
                        format!(
                            "`{name}` is in the package `{top}`, which {who} does not declare: a file reads the packages its own main.leash declares (`package {top} from ...`), not those of the packages it reads"
                        ),
                        None,
                    ));
                }
                if mounts.iter().any(|m| m.name == top) {
                    reached.borrow_mut().push((line, cand.clone()));
                }
                cand
            };
            let found = (lowest..=parts.len()).rev().find_map(|k| {
                let cand = if k == 0 {
                    name.to_string()
                } else {
                    format!("{}::{name}", parts[..k].join("::"))
                };
                if let (Some(kind), Some(p)) = (dropped.get(&cand), &package_name) {
                    package_errs.borrow_mut().push((
                        line,
                        format!(
                            "`{name}` is {kind} of the package `{p}`, which it keeps for itself: a package's agents, models, tools, roles and policy are not read with it. Its tasks run under the agent of the program's workflow that runs them, and its tools are the program's"
                        ),
                        Some((
                            format!("names `{name}`, {kind} of the package"),
                            match *kind {
                                "an agent" => ("agents", after_first(&cand).to_string()),
                                "a model" => ("agents", "...".to_string()),
                                _ => ("tools", after_first(&cand).to_string()),
                            },
                        )),
                    ));
                    return Some(cand);
                }
                named_by_file(&cand, &declared).map(seen_as)
            });
            if found.is_some() || pkg.is_none() {
                let path = |k: usize| match k {
                    0 => name.to_string(),
                    _ => format!("{}::{name}", parts[..k].join("::")),
                };
                return found.or_else(|| {
                    let mut at = (0..=parts.len()).rev().filter(|_| name.contains("::"));
                    at.find_map(|k| {
                        let cand = path(k);
                        let own = cand.rsplit("::").next().unwrap_or("");
                        (shared.get(&cand))
                            .or_else(|| shared.get(&format!("{cand}::{own}")))
                            .cloned()
                    })
                });
            }
            // In a package: a path that begins with a package it declares.
            let cand = named_by_file(name, &declared)?;
            if sees.contains(&first_of(name)) && name.contains("::") {
                return Some(seen_as(cand));
            }
            package_errs.borrow_mut().push((
                line,
                format!(
                    "`{name}` is not declared in the package `{}`: a package reads its own names and those of the packages it declares, never those of the program that reads it",
                    package_name.as_deref().unwrap_or("")
                ),
                None,
            ));
            Some(cand)
        };
        let others = renamed(&brings, pkg);
        let read = brings::renaming(&others, || {
            parser::parse_module(&read_as, idx * FILE_SPAN, Some(&resolve))
        });
        if ahead {
            // (What is wrong in it is said when it is read in its turn.)
            parser::failures_known(read.map(|f| f.failures).unwrap_or_default());
            continue;
        }
        let mut f = read.map_err(|e| {
            SYNTAX.with(|s| s.set(true));
            vec![locate(&e, &files)]
        })?;
        for of in f.tools.iter_mut().filter_map(|e| e.proto.as_mut()) {
            of.read = protos.get(&(p.clone(), of.path.clone())).cloned();
        }
        // A certificate is beside the file that names it, as any document is.
        for k in f.tls.iter_mut().flat_map(|t| [&mut t.cert, &mut t.ca]) {
            if let Some(tls::Kept::File(name)) = k {
                let at = p.parent().unwrap_or(Path::new(".")).join(&*name);
                if let Some(rel) = versions::relative(&root, &at) {
                    *name = rel;
                }
            }
        }
        for e in &mut f.tools {
            let signs: Vec<String> = hosts::of_sign_in(e).into_iter().map(String::from).collect();
            let Some(of) = &mut e.document else { continue };
            of.read = documents.get(&(p.clone(), e.name.clone())).cloned();
            let Some(read) = &of.read else { continue };
            if e.url.is_none() && e.url_var.is_none() {
                e.url = read.address.clone();
            }
            let of_url = hosts::parts(e.url.as_deref().unwrap_or(""));
            let of_url = of_url.into_iter().map(String::from);
            let where_to: Vec<String> = of_url.chain(signs).collect();
            (e.apis.iter_mut()).for_each(|t| read.resolve(t, &where_to));
        }
        for d in &mut f.events {
            let Some(of) = &mut d.document else { continue };
            let Some((read, url)) = brokers.get(&(p.clone(), d.name.clone())) else {
                continue;
            };
            of.read = Some(std::sync::Arc::clone(read));
            if d.url.is_none() && d.url_var.is_none() {
                d.url = url.clone();
            }
            // What names an operation goes where that is.
            for (line, place) in &read.places {
                let its = f.webhooks.iter_mut().filter(|h| h.of(&d.name));
                match (line, place) {
                    (asyncapi::Line::Send(i), place) => d.sends[*i].to = Some(place.clone()),
                    (asyncapi::Line::Hear(i), ast::Expr::Lit(serde_json::Value::String(place))) => {
                        let heard = its.skip(*i).find_map(|h| h.heard.as_mut());
                        heard.unwrap().topics.push(place.clone());
                    }
                    _ => {}
                }
            }
        }
        // What was written out of a schema is where the program names it.
        if let Some(read) = held.get(&p) {
            merged.looser.extend(read.put(&mut f, idx * FILE_SPAN));
        }
        let mut package_errs = package_errs.into_inner();
        // What the package keeps for itself may name what it likes: it is
        // not read with the program. A workflow or task of the package that
        // names one of its agents, models or tools is the package's to run
        // alone: it is left out, and nothing read may name it.
        let mut leave: Vec<(usize, usize, Names)> = vec![];
        let spans = if pkg.is_some() {
            packages::spans(&read_as)
        } else {
            vec![]
        };
        let span_of = |line: usize| spans.iter().find(|(a, b, _)| line >= *a && line <= *b);
        // But for the sets and the agents that the program lets it bring.
        let come: Vec<usize> = match pkg.and_then(|i| brings[i].0.as_ref()) {
            Some(b) => {
                let sets = (f.tools.iter().chain(&f.handler_sets))
                    .filter(|e| b.tools.iter().any(|(n, ..)| *n == e.name))
                    .map(|e| e.line);
                let agents = (f.agents.iter())
                    .filter(|a| b.agents.iter().any(|(n, _)| *n == a.name))
                    .map(|a| a.line);
                sets.chain(agents).map(|l| l % FILE_SPAN).collect()
            }
            None => vec![],
        };
        let comes = |a: usize, b: usize| come.iter().any(|l| *l >= a && *l <= b);
        let its_own = |line: usize| {
            span_of(line).is_some_and(|(a, b, kind)| {
                packages::OWN.contains(&kind.as_str()) && !comes(*a, *b)
            })
        };
        if let Some(i) = pkg {
            for (line, msg, why) in &mut package_errs {
                let inside = span_of(*line).is_some_and(|(a, b, _)| comes(*a, *b));
                if let (true, Some((why, (key, name)))) = (inside, why) {
                    *msg = format!(
                        "what the package `{0}` brings {why}, which the program does not let in: add `{name}` to the `{key}` after `package {0} from ...`",
                        mounts[i].name
                    );
                }
            }
            package_errs.retain(|(line, _, why)| match (span_of(*line), why) {
                (Some((a, b, kind)), _)
                    if packages::OWN.contains(&kind.as_str()) && !comes(*a, *b) =>
                {
                    false
                }
                (Some((a, b, kind)), Some(why))
                    if matches!(kind.as_str(), "workflow" | "task" | "main") =>
                {
                    leave.push((*a, *b, why.clone()));
                    false
                }
                _ => true,
            });
            for (a, b, why) in &leave {
                let mut out = vec![];
                f.workflows.retain(|w| {
                    let line = w.line % FILE_SPAN;
                    let gone = line >= *a && line <= *b;
                    if gone {
                        out.push(w.name.clone());
                    }
                    !gone
                });
                for name in out {
                    left_out.push(LeftOut {
                        name,
                        shown: shown.clone(),
                        lines: (*a, *b),
                        why: why.0.clone(),
                        say: lets_in(&mounts[i].name, why.1 .0, &why.1 .1),
                    });
                }
            }
        }
        if let Some(i) = pkg {
            for w in &f.workflows {
                if let Some((a, b, _)) = span_of(w.line % FILE_SPAN) {
                    package_flows.push((w.name.clone(), shown.clone(), *a, *b, i));
                }
            }
        }
        for (line, cand) in reached.into_inner() {
            if !its_own(line) {
                all_reached.push((shown.clone(), line, cand));
            }
        }
        package_errs.sort();
        if let Some((line, msg, _)) = package_errs.first() {
            return Err(vec![format!("{shown}:{line}: {msg}")]);
        }
        let mut hidden = hidden.into_inner();
        hidden.sort();
        hidden.dedup();
        let here = if module.is_empty() {
            "the program's top".to_string()
        } else {
            format!("`{module}`")
        };
        if let Some((line, name)) = hidden.first() {
            let (home, _) = name.rsplit_once("::").unwrap_or(("", name));
            return Err(vec![format!(
                "{shown}:{line}: `{name}` is private to `{home}`: write `public` before its declaration to use it from {here}"
            )]);
        }
        // The tools of a set that is not public, named from outside its
        // module: the same refusal.
        let below = |home: &str| module == home || module.starts_with(&format!("{home}::"));
        // Only where a tool is named: after `call` and `check`, in a
        // test's `calls` and `tool ... returns`, and in a list of tools
        // (`tools: [...]`, `requires: [...]`, `use: [...]`, `answer:
        // [...]`). An input or a field that shares its name is not it.
        let toks = crate::lexer::lex(&src).unwrap_or_default();
        // What a package may bring is said by the names it has there.
        let grants: Vec<(usize, usize)> = match module.is_empty() && !mounts.is_empty() {
            true => (packages::spans(&src).into_iter())
                .filter(|(_, _, kind)| kind == "package")
                .map(|(a, b, _)| (a, b))
                .collect(),
            false => vec![],
        };
        let mut in_list = false;
        for (i, t) in toks.iter().enumerate() {
            let word = |j: usize| match toks.get(j).map(|t| &t.tok) {
                Some(lexer::Tok::Ident(w)) => Some(w.as_str()),
                _ => None,
            };
            let is = |j: usize, s: &str| matches!(toks.get(j).map(|t| &t.tok), Some(lexer::Tok::Sym(x)) if *x == s);
            if is(i, "[") {
                in_list = i >= 2
                    && is(i - 1, ":")
                    && matches!(word(i - 2), Some("tools" | "requires" | "use" | "answer"));
            } else if is(i, "]") {
                in_list = false;
            }
            // A check written inside a string (`"{check page(...)}"`) is
            // a check all the same. Only what is between braces is code,
            // and it is read as code (comments and all); the words around
            // it are words, whatever they say.
            if let lexer::Tok::Str(text) = &t.tok {
                for code in interpolations(text) {
                    let inner = crate::lexer::lex(&code).unwrap_or_default();
                    for w in inner.windows(2) {
                        let (lexer::Tok::Ident(kw), lexer::Tok::Ident(name)) =
                            (&w[0].tok, &w[1].tok)
                        else {
                            continue;
                        };
                        if kw != "check" {
                            continue;
                        }
                        if let Some((_, home, set)) = private_tools
                            .iter()
                            .find(|(tool, home, _)| tool == name && !below(home))
                        {
                            return Err(vec![format!(
                                "{shown}:{}: the tool `{name}` is in `{set}`, which is private to `{home}`: write `public` before that set to use it from {here}",
                                t.line
                            )]);
                        }
                    }
                }
            }
            // A test's `calls page(...)` and `tool page returns ...` stand
            // in for the tool and reach nothing: a test may name any.
            let named_as_tool = in_list || (i > 0 && matches!(word(i - 1), Some("call" | "check")));
            if !named_as_tool || grants.iter().any(|(a, b)| t.line >= *a && t.line <= *b) {
                continue;
            }
            if let (Some(i), lexer::Tok::Ident(n)) = (pkg, &t.tok) {
                let left = leave.iter().any(|(a, b, _)| t.line >= *a && t.line <= *b);
                if !left && !its_own(t.line) {
                    let n = others.iter().find(|(o, _)| o == n).map_or(n, |(_, n)| n);
                    package_tool_uses.push((shown.clone(), t.line, n.clone(), i));
                }
            }
            if let lexer::Tok::Ident(n) = &t.tok {
                let n = others.iter().find(|(o, _)| o == n).map_or(n, |(_, n)| n);
                if let Some((_, home, set)) = private_tools
                    .iter()
                    .find(|(tool, home, _)| tool == n && !below(home))
                {
                    return Err(vec![format!(
                        "{shown}:{}: the tool `{n}` is in `{set}`, which is private to `{home}`: write `public` before that set to use it from {here}",
                        t.line
                    )]);
                }
            }
        }
        if let Some(i) = pkg {
            let let_in = brings[i].0.as_ref();
            if let Some((a, ..)) = spans.iter().find(|(_, _, kind)| kind == "policy") {
                package_policy[i].get_or_insert(format!("{shown}:{a}"));
            }
            package_file(
                &mut f,
                &mounts[i].name,
                &shown,
                &mut package_tools[i],
                let_in,
            )?;
        }
        for import in &f.imports {
            let target = p.parent().unwrap_or(Path::new(".")).join(&import.path);
            let at = format!("{shown}:{}", import.line % FILE_SPAN);
            match &import.alias {
                // A text file: its words, under a name.
                Some(name) => {
                    if import.path.ends_with(".leash") {
                        return Err(vec![format!(
                            "{at}: `as {name}` is for text files; a `.leash` file is imported whole"
                        )]);
                    }
                    let dir = p.parent().unwrap_or(Path::new("."));
                    let content = documents::named(&import.path, dir)
                        .map_err(|e| vec![format!("{at}: import: {e}")])?;
                    text_sources.push(content.clone());
                    let content = content.trim_end().to_string();
                    let value = match &import.ty {
                        None => Value::String(content.clone()),
                        Some(_) => serde_json::from_str(&content).map_err(|e| {
                            vec![format!(
                                "{at}: import: {}: it is given a type, and is no JSON: {e}",
                                match documents::is_address(&import.path) {
                                    true => import.path.clone(),
                                    false => target.display().to_string(),
                                }
                            )]
                        })?,
                    };
                    merged.texts.push(ast::TextFile {
                        name: name.clone(),
                        content,
                        ty: import.ty.clone(),
                        value,
                        line: import.line,
                    });
                }
                None if !import.path.ends_with(".leash") => {
                    return Err(vec![format!(
                        "{at}: a text file is imported under a name: import \"{}\" as some_name",
                        import.path
                    )]);
                }
                None => {}
            }
        }
        // The skills it declares: each folder is read now, whole, and is
        // part of the program from here on.
        for skill in f.skills {
            let at = format!("{shown}:{}", skill.line % FILE_SPAN);
            let mut read = skills::load(
                &skill.name,
                &skill.dir,
                p.parent().unwrap_or(Path::new(".")),
                &file_root,
                &at,
            )
            .map_err(|e| vec![e])?;
            read.line = skill.line;
            read.package = package_name.clone();
            // What the plan's fingerprint reads of it: the name the program
            // gives it, and each file by its path and its hash.
            let mut said = format!("skill {}\0", skill.name);
            for file in &read.files {
                said.push_str(&format!("{}\0{}\0", file.path, file.sha));
            }
            text_sources.push(said);
            merged.skills.push(read);
        }
        // The knowledge it declares from files: each file is read now, whole,
        // and is part of the program from here on.
        let mut knowledge = f.knowledge;
        for k in &mut knowledge {
            if k.from.is_empty() {
                continue;
            }
            let at = format!("{shown}:{}", k.line % FILE_SPAN);
            let base = p.parent().unwrap_or(Path::new("."));
            k.files = knowledge::load(k, base, &file_root, &at).map_err(|e| vec![e])?;
            text_sources.push(knowledge::fingerprint(k));
        }
        for k in knowledge.iter().filter(|k| k.from.is_empty()) {
            text_sources.push(knowledge::fingerprint(k));
        }
        merged.knowledge.extend(knowledge);
        merged.memories.extend(f.memories);
        merged.sessions.extend(f.sessions);
        merged.asked.extend(f.asked);
        merged.used_failures.extend(f.used_failures);
        planned.push(marks::left_out(&src, &f.aside));
        sources.push(src);
        merged.uses.extend(f.uses);
        merged.packages.extend(f.packages);
        merged.models.extend(f.models);
        merged.agents.extend(f.agents);
        merged.tools.extend(f.tools);
        merged.handler_sets.extend(f.handler_sets);
        merged.handlers.extend(f.handlers);
        merged.roles.extend(f.roles);
        merged.context.extend(f.context);
        merged.context_types.extend(f.context_types);
        merged.types.extend(f.types);
        merged.applied.extend(f.applied);
        merged.traits.extend(f.traits);
        merged.impls.extend(f.impls);
        merged.rules.extend(f.rules);
        merged.rule_sets.extend(f.rule_sets);
        merged.rubrics.extend(f.rubrics);
        merged.failures.extend(f.failures);
        merged.arounds.extend(f.arounds);
        merged.tls.extend(f.tls);
        merged.sign_ins.extend(f.sign_ins);
        merged.screens.extend(f.screens);
        merged.fns.extend(f.fns);
        merged.policy.extend(f.policy);
        merged.signals.extend(f.signals);
        merged.webhooks.extend(f.webhooks);
        merged.events.extend(f.events);
        merged.wires.extend(f.wires);
        merged.queues.extend(f.queues);
        merged.locks.extend(f.locks);
        merged.shared_notes.extend(f.shared_notes);
        merged.shifts.extend(f.shifts);
        for (mine, theirs, what) in [
            (
                merged.tenant.is_some(),
                f.tenant.is_some(),
                "`tenant` profile",
            ),
            (merged.quota.is_some(), f.quota.is_some(), "`quota`"),
            (
                merged.program.is_some(),
                f.program.is_some() && pkg.is_none(),
                "`program`",
            ),
        ] {
            if mine && theirs {
                return Err(vec![format!(
                    "a program has one {what}: two of its files declare one"
                )]);
            }
        }
        if f.tenant.is_some() {
            merged.tenant = f.tenant;
        }
        if f.quota.is_some() {
            merged.quota = f.quota;
        }
        // What a package says of itself is not said of the program.
        if f.program.is_some() && pkg.is_none() {
            merged.program = f.program;
        }
        if let Some(sb) = f.sandbox {
            if merged.sandbox.is_some() {
                return Err(vec![format!(
                    "line {}: a program has one `sandbox`: two of its files declare one",
                    sb.line
                )]);
            }
            merged.sandbox = Some(sb);
        }
        if let Some((z, line)) = f.zone {
            if let Some((first, _)) = &merged.zone {
                return Err(vec![format!(
                    "line {line}: a program has one `zone`: two of its files declare one (`{first}` and `{z}`)"
                )]);
            }
            merged.zone = Some((z, line));
        }
        if let Some(p) = f.people {
            if merged.people.is_some() {
                return Err(vec![format!(
                    "line {}: a program says once who its people are (`people: ...`): two of its files do",
                    p.line
                )]);
            }
            merged.people = Some(p);
        }
        if f.team.is_some() {
            if merged.team.is_some() {
                return Err(vec![
                    "a program has one `team`: two of its files declare one".to_string(),
                ]);
            }
            merged.team = f.team;
        }
        merged.autonomy_rules.extend(f.autonomy_rules);
        merged.agent_policies.extend(f.agent_policies);
        merged.data_lines.extend(f.data_lines);
        merged.egress.extend(f.egress);
        merged.policy_gates.extend(f.policy_gates);
        merged.policy_gate_lines.extend(f.policy_gate_lines);
        merged.workflows.extend(f.workflows);
        merged.tests.extend(f.tests);
        merged.evals.extend(f.evals);
        merged.eval_templates.extend(f.eval_templates);
        merged.live_evals.extend(f.live_evals);
        merged.trials.extend(f.trials);
    }
    // Each file may ask for some of the engine's own tools: one set.
    let own: Vec<ast::Endpoint> = merged.tools.iter().filter(|e| e.builtin).cloned().collect();
    if own.len() > 1 {
        let asked: Vec<String> = own.iter().flat_map(|e| e.names.clone()).collect();
        merged.tools.retain(|e| !e.builtin);
        merged
            .tools
            .push(builtin::endpoint(&asked, own[0].line).map_err(|e| vec![e])?);
    }
    // What the program lets a package bring is there, under those names.
    for (m, (b, _)) in mounts.iter().zip(&brings) {
        let Some(b) = b else { continue };
        let sets = || merged.tools.iter().chain(&merged.handler_sets);
        for (set, other, line) in &b.tools {
            let at = format!("{}:{line}", entry.display());
            let short = after_first(set);
            let Some(e) = sets().find(|e| e.name == *set) else {
                let theirs: Vec<String> = (dropped.iter())
                    .filter(|(n, kind)| **kind == "a set of tools" && first_part(n) == m.name)
                    .map(|(n, _)| after_first(n).to_string())
                    .collect();
                return Err(vec![format!(
                    "{at}: `{short}` is no set of tools of the package `{}`{}",
                    m.name,
                    has_these(short, theirs)
                )]);
            };
            for (its, new) in other {
                if !e.names.contains(new) {
                    return Err(vec![format!(
                        "{at}: `{its}` is no tool of the set `{short}` of the package `{}`{}",
                        m.name,
                        has_these(its, e.names.clone())
                    )]);
                }
            }
        }
        for (agent, line) in &b.agents {
            let at = format!("{}:{line}", entry.display());
            if !merged.agents.iter().any(|a| a.name == *agent) {
                let theirs: Vec<String> = (dropped.iter())
                    .filter(|(n, kind)| **kind == "an agent" && first_part(n) == m.name)
                    .map(|(n, _)| after_first(n).to_string())
                    .collect();
                let short = after_first(agent);
                return Err(vec![format!(
                    "{at}: `{short}` is no agent of the package `{}`{}",
                    m.name,
                    has_these(short, theirs)
                )]);
            }
        }
    }
    // A package brings no tools but those the program lets in: a workflow of
    // its own that uses another, which the program does not declare either,
    // is left out too, and so is one that runs a workflow left out.
    if !mounts.is_empty() {
        let held: std::collections::HashSet<&str> = (merged.tools.iter())
            .chain(merged.handler_sets.iter())
            .flat_map(|e| e.names.iter().map(String::as_str))
            .collect();
        for (shown, line, tool, i) in &package_tool_uses {
            let set = (package_tools[*i].iter()).find(|(t, _)| t == tool);
            let Some((_, set)) = set.filter(|_| !held.contains(tool.as_str())) else {
                continue;
            };
            let flow = (package_flows.iter())
                .find(|(_, file, a, b, _)| file == shown && line >= a && line <= b);
            let Some((name, _, a, b, _)) = flow else {
                continue;
            };
            if left_out.iter().any(|l| l.name == *name) {
                continue;
            }
            let (why, say) = match set.as_str() {
                builtin::SET => (
                    format!("uses the engine's tool `{tool}` ({shown}:{line}), which the program does not have"),
                    format!("write `use tools {{ {tool} }}` at the program's top"),
                ),
                _ => (
                    format!(
                        "uses the tool `{tool}` of the package's own `{}` ({shown}:{line})",
                        after_first(set)
                    ),
                    lets_in(&mounts[*i].name, "tools", after_first(set)),
                ),
            };
            left_out.push(LeftOut {
                name: name.clone(),
                shown: shown.clone(),
                lines: (*a, *b),
                why,
                say,
            });
        }
        loop {
            let mut more: Vec<LeftOut> = vec![];
            for (shown, line, cand) in &all_reached {
                let Some(of) = left_out.iter().find(|l| l.name == *cand) else {
                    continue;
                };
                let from = (package_flows.iter())
                    .find(|(_, file, a, b, _)| file == shown && line >= a && line <= b);
                let Some((name, _, a, b, _)) = from else {
                    continue;
                };
                let there = |all: &[LeftOut]| all.iter().any(|l| l.name == *name);
                if !there(&left_out) && !there(&more) {
                    more.push(LeftOut {
                        name: name.clone(),
                        shown: shown.clone(),
                        lines: (*a, *b),
                        // Of a chain, what the last one names is what counts.
                        why: match of.why.strip_prefix("runs `") {
                            Some(_) => of.why.clone(),
                            None => format!("runs `{cand}`, which {}", of.why),
                        },
                        say: of.say.clone(),
                    });
                }
            }
            if more.is_empty() {
                break;
            }
            left_out.extend(more);
        }
        (merged.workflows).retain(|w| !left_out.iter().any(|l| l.name == w.name));
    }
    // A package's workflow left out is named by nothing that is read.
    for (shown, line, cand) in &all_reached {
        if left_out.iter().any(|l| l.holds(shown, *line)) {
            continue;
        }
        if let Some(of) = left_out.iter().find(|l| l.name == *cand) {
            return Err(vec![format!(
                "{shown}:{line}: `{cand}` is not read with the program: it {}. A package keeps its agents, models and tools for itself, and what uses them, until the program has them too: {}, or reach a task or workflow of the package that names none and runs under the program's agents and tools",
                of.why, of.say
            )]);
        }
    }
    // And each tool that something else of it names is one the program has.
    if !mounts.is_empty() {
        let held: std::collections::HashSet<&str> = merged
            .tools
            .iter()
            .chain(merged.handler_sets.iter())
            .flat_map(|e| e.names.iter().map(String::as_str))
            .collect();
        for (shown, line, tool, i) in &package_tool_uses {
            let out = left_out.iter().any(|l| l.holds(shown, *line));
            let set = (package_tools[*i].iter()).find(|(t, _)| t == tool);
            if let (false, false, Some((_, set))) = (out, held.contains(tool.as_str()), set) {
                if set == builtin::SET {
                    return Err(vec![format!(
                        "{shown}:{line}: the package `{}` uses the engine's tool `{tool}`: declare it in the program too, `use tools {{ {tool} }}`, where the program's policy holds it",
                        mounts[*i].name
                    )]);
                }
                return Err(vec![format!(
                    "{shown}:{line}: the package `{0}` uses the tool `{tool}`, which it declares for itself: {1}, or declare `{tool}` in the program (a `tools` or `api` set)",
                    mounts[*i].name,
                    lets_in(&mounts[*i].name, "tools", after_first(set))
                )]);
            }
        }
    }
    merged.packages_used = mounts
        .iter()
        .enumerate()
        .map(|(i, m)| ast::PackageUsed {
            name: m.name.clone(),
            source: m.source.clone(),
            at: m.at.clone(),
            commit: m.commit.clone(),
            dir: m.dir.clone(),
            brings: brings[i].0.clone(),
            policy: package_policy[i].clone(),
            line: brings[i].1,
        })
        .collect();
    // What the plan's fingerprint reads of each package, besides its
    // files: its name, where it comes from, and its commit.
    for m in &mounts {
        text_sources.push(format!(
            "package {}\0{}\0{}\0",
            m.name,
            m.source,
            m.commit.as_deref().unwrap_or("folder")
        ));
    }
    // What this program takes from the other members of its workspace is
    // put among its own declarations, and is part of what its plan is.
    if uses && !merged.uses.is_empty() {
        let root = root.clone();
        let taken = workspace::bring_in(&mut merged, &root, !alone)
            .map_err(|errs| errs.iter().map(|e| locate(e, &files)).collect::<Vec<_>>())?;
        text_sources.extend(taken);
    }
    if uses && merged.locks.iter().any(|l| l.public) {
        workspace::whose_locks(&mut merged, &root).map_err(|e| vec![e])?;
    }
    keep::item_types(&mut merged);
    deploy::declare(&mut merged, &sources);
    merged.roles_written = vec![];
    for r in &merged.roles {
        if !merged.roles_written.contains(r) {
            merged.roles_written.push(r.clone());
        }
    }
    merged.roles.sort();
    merged.roles.dedup();
    merged.context.sort();
    merged.context.dedup();
    let unknown: Vec<String> = name_models(&mut merged)
        .iter()
        .map(|e| locate(e, &files))
        .collect();
    if !unknown.is_empty() {
        return Err(unknown);
    }
    merged.locking = locking;
    // From here on `public` is the program's: every name opened to it,
    // by its full path.
    merged.public = public.into_iter().collect();
    merged.public.sort();
    merged.root = Some(root.clone());
    merged.lock = tools_lock::read(&root).map_err(|e| vec![e])?;
    // A source that says `lock` is the files `knowledge.lock` pinned.
    if !locking {
        let wrong = knowledge::lock_problems(&merged, &root);
        if !wrong.is_empty() {
            return Err(wrong);
        }
    }
    Ok(Merged {
        file: merged,
        files,
        sources,
        planned,
        text_sources,
        root,
    })
}

/// What a file of a package names that is the package's own, in words, and
/// the list of the program (`agents`, `tools`) that lets it in, by its name.
type Names = (String, (&'static str, String));

/// A workflow or a task of a package that is not read with the program, for
/// what it names is the package's own.
struct LeftOut {
    name: String,
    /// Its file, and the lines it stands on.
    shown: String,
    lines: (usize, usize),
    why: String,
    /// What the program writes to have it.
    say: String,
}

impl LeftOut {
    fn holds(&self, shown: &str, line: usize) -> bool {
        self.shown == shown && line >= self.lines.0 && line <= self.lines.1
    }
}

/// What a program writes to let a package bring that.
fn lets_in(package: &str, key: &str, name: &str) -> String {
    format!("write `package {package} from ... {{ {key}: [{name}] }}`")
}

/// The package a path begins with, and what follows it.
fn first_part(name: &str) -> &str {
    name.split("::").next().unwrap_or(name)
}

fn after_first(name: &str) -> &str {
    name.split_once("::").map_or(name, |(_, rest)| rest)
}

/// `: it has `store` and `crm`` (`: did you mean ...`), after a name that is none.
fn has_these(name: &str, mut all: Vec<String>) -> String {
    all.sort();
    let near = check::near(name, all.iter().map(String::as_str));
    match (near.is_empty(), all.is_empty()) {
        (false, _) => near,
        (_, true) => ": it has none".into(),
        _ => format!(": it has `{}`", all.join("`, `")),
    }
}

/// A file of a package, as the program reads it: what the package keeps for
/// itself (its agents, models, tools, roles, policy, tests) is set aside,
/// and what a package cannot hold yet is refused. `tools` gets the tools it
/// declares for itself.
fn package_file(
    f: &mut ast::File,
    name: &str,
    shown: &str,
    tools: &mut Vec<(String, String)>,
    let_in: Option<&ast::Brings>,
) -> Result<(), Vec<String>> {
    let at = |line: usize| format!("{shown}:{}", line % FILE_SPAN);
    if let Some(u) = f.uses.first() {
        return Err(vec![format!(
            "{}: the package `{name}` takes `use {}` from a workspace: a package is read by programs of any workspace, and takes nothing from one",
            at(u.line),
            u.member
        )]);
    }
    let held: Option<(usize, &str)> = f
        .memories
        .first()
        .map(|m| (m.line, "a `memory`"))
        .or(f.sessions.first().map(|s| (s.line, "a `session`")))
        .or(f.queues.first().map(|q| (q.line, "a `queue`")))
        .or(f.locks.first().map(|l| (l.line, "a `lock`")))
        .or(f.shared_notes.first().map(|n| (n.line, "shared `notes`")))
        .or(f.knowledge.first().map(|k| (k.line, "`knowledge`")));
    if let Some((line, what)) = held {
        return Err(vec![format!(
            "{}: the package `{name}` declares {what}: a package holds no state and no knowledge of its own yet; the program declares it, and hands it to the package's workflows",
            at(line)
        )]);
    }
    for w in &f.workflows {
        let begins = !w.body.schedules.is_empty()
            || !w.body.listens.is_empty()
            || !w.body.ready_listens.is_empty()
            || !w.body.when_listens.is_empty()
            || !w.body.exposes.is_empty()
            || !w.body.routes.is_empty();
        if begins {
            return Err(vec![format!(
                "{}: the workflow `{}` of the package `{name}` begins on its own (a schedule, a signal, an `expose`, a `route`): a package's workflow begins only when the program runs it",
                at(w.line),
                w.name
            )]);
        }
    }
    for e in f.tools.iter().chain(f.handler_sets.iter()) {
        tools.extend(e.names.iter().map(|n| (n.clone(), e.name.clone())));
    }
    // But for what the program lets it bring.
    let none = ast::Brings::default();
    let let_in = let_in.unwrap_or(&none);
    let set = |e: &ast::Endpoint| let_in.tools.iter().any(|(n, ..)| *n == e.name);
    let agent = |a: &ast::AgentDecl| let_in.agents.iter().any(|(n, _)| *n == a.name);
    f.agents.retain(agent);
    if f.agents.is_empty() && let_in.agents.is_empty() {
        f.models.clear();
    }
    f.tools.retain(set);
    f.handler_sets.retain(set);
    let called: Vec<String> = f
        .handler_sets
        .iter()
        .flat_map(|e| e.names.clone())
        .collect();
    f.handlers.retain(|h| called.contains(h));
    f.roles.clear();
    f.context.clear();
    f.context_types.clear();
    f.policy.clear();
    f.arounds.clear();
    f.autonomy_rules.clear();
    f.agent_policies.clear();
    f.data_lines.clear();
    f.egress.clear();
    f.policy_gates.clear();
    f.policy_gate_lines.clear();
    f.screens.clear();
    f.tls.clear();
    f.tests.clear();
    f.evals.clear();
    f.eval_templates.clear();
    f.live_evals.clear();
    f.trials.clear();
    f.packages.clear();
    f.zone = None;
    f.people = None;
    f.shifts.clear();
    f.webhooks.clear();
    f.events.clear();
    f.sandbox = None;
    f.team = None;
    f.tenant = None;
    f.quota = None;
    Ok(())
}

/// `agent qwen35 from small { ... }`: each agent that starts from another is
/// given what the other says, base first, so that a chain of them is read
/// from its root. Answers what is wrong: a base that is not there, or a
/// chain that comes back to itself.
fn inherit_agents(file: &mut ast::File) -> Vec<String> {
    let mut wrong = vec![];
    // 0: not yet read, 1: being read, 2: settled.
    let mut state = vec![0u8; file.agents.len()];
    fn settle(
        file: &mut ast::File,
        state: &mut [u8],
        i: usize,
        wrong: &mut Vec<String>,
        chain: &mut Vec<String>,
    ) {
        if state[i] == 2 {
            return;
        }
        let Some((base, at)) = file.agents[i].base.clone() else {
            state[i] = 2;
            return;
        };
        let name = file.agents[i].name.clone();
        state[i] = 1;
        chain.push(name.clone());
        match file.agents.iter().position(|a| a.name == base) {
            None => wrong.push(format!(
                "line {at}: agent `{name}` starts from `{base}`, and there is no agent of that name{}",
                crate::check::near(&base, file.agents.iter().map(|a| a.name.as_str()))
            )),
            Some(b) if state[b] == 1 => wrong.push(format!(
                "line {at}: agent `{name}` starts from `{base}`, which starts from `{name}` again: {} -> {base}",
                chain.join(" -> ")
            )),
            Some(b) => {
                settle(file, state, b, wrong, chain);
                let base = file.agents[b].clone();
                let child = &mut file.agents[i];
                let own: Vec<String> = child.params.iter().map(|p| p.name.clone()).collect();
                if let Some(twice) = own.iter().find(|n| base.params.iter().any(|p| &&p.name == n)) {
                    wrong.push(format!(
                        "line {at}: agent `{name}` takes the input `{twice}` again: it already has it from `{}`",
                        base.name
                    ));
                }
                child.inherit(&base);
            }
        }
        chain.pop();
        state[i] = 2;
    }
    for i in 0..file.agents.len() {
        settle(file, &mut state, i, &mut wrong, &mut vec![]);
    }
    wrong
}

/// `eval "on Haiku" = desk(care)`: each eval made of a template is written
/// out, the template's inputs given the values it is played with. Answers
/// what is wrong: a template that is not there, a value missing or given
/// twice, a name that is not an input.
fn expand_evals(file: &mut ast::File) -> Vec<String> {
    let mut wrong = vec![];
    let mut seen: Vec<&str> = vec![];
    for t in &file.eval_templates {
        if seen.contains(&t.name.as_str()) {
            wrong.push(format!(
                "line {}: eval `{}` is declared twice",
                t.line, t.name
            ));
        }
        seen.push(&t.name);
    }
    let templates = file.eval_templates.clone();
    for ev in &mut file.evals {
        let Some(used) = ev.made_of.take() else {
            continue;
        };
        let at = ev.line;
        let Some(t) = templates.iter().find(|t| t.name == used.template) else {
            wrong.push(format!(
                "line {at}: eval \"{}\" is made of `{}`, and there is no eval of that name to make it of{}",
                ev.name,
                used.template,
                crate::check::near(&used.template, templates.iter().map(|t| t.name.as_str()))
            ));
            continue;
        };
        // What each input stands for here: given in order or by name, else
        // its default.
        let mut values: Vec<(String, Option<ast::Expr>)> =
            t.params.iter().map(|p| (p.name.clone(), None)).collect();
        let mut ok = true;
        for (i, arg) in used.args.iter().enumerate() {
            let slot = match used.names.get(i).and_then(|n| n.as_deref()) {
                Some(n) => match values.iter().position(|(k, _)| k == n) {
                    Some(k) => k,
                    None => {
                        wrong.push(format!(
                            "line {at}: eval \"{}\": `{}` has no input `{n}`{} (it takes {})",
                            ev.name,
                            t.name,
                            crate::check::near(n, t.params.iter().map(|p| p.name.as_str())),
                            inputs_of(t)
                        ));
                        ok = false;
                        continue;
                    }
                },
                None if i < values.len() => i,
                None => {
                    wrong.push(format!(
                        "line {at}: eval \"{}\": `{}` takes {}, and is given {} value(s)",
                        ev.name,
                        t.name,
                        inputs_of(t),
                        used.args.len()
                    ));
                    ok = false;
                    break;
                }
            };
            if values[slot].1.replace(arg.clone()).is_some() {
                wrong.push(format!(
                    "line {at}: eval \"{}\" gives `{}` twice",
                    ev.name, values[slot].0
                ));
                ok = false;
            }
        }
        for ((name, value), p) in values.iter_mut().zip(&t.params) {
            if value.is_none() {
                match &p.default {
                    Some(d) => *value = Some(d.clone()),
                    None if ok => {
                        wrong.push(format!(
                            "line {at}: eval \"{}\" is made of `{}`, which needs `{name}` (it takes {})",
                            ev.name,
                            t.name,
                            inputs_of(t)
                        ));
                        ok = false;
                    }
                    None => {}
                }
            }
        }
        if !ok {
            continue;
        }
        let with: Vec<(String, ast::Expr)> = values
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k, v)))
            .collect();
        let mut made = t.body.clone();
        made.name = ev.name.clone();
        made.line = at;
        for (_, e) in &mut made.args {
            e.substitute(&with);
        }
        for (_, _, v) in &mut made.answers {
            if let Some(e) = v {
                e.substitute(&with);
            }
        }
        for m in &mut made.measures {
            for (_, e) in &mut m.args {
                e.substitute(&with);
            }
        }
        for sc in &mut made.scores {
            sc.cond.substitute(&with);
            if let Some(e) = &mut sc.because {
                e.substitute(&with);
            }
        }
        match &mut made.cases {
            ast::EvalCases::List(e) => e.substitute(&with),
            ast::EvalCases::Run(m) => m.args.iter_mut().for_each(|(_, e)| e.substitute(&with)),
            ast::EvalCases::File(_) => {}
        }
        let value = |name: &Option<String>| {
            name.as_ref()
                .and_then(|n| with.iter().find(|(k, _)| k == n))
                .map(|(_, v)| v.clone())
        };
        if let Some(v) = value(&made.cases_input) {
            match v {
                ast::Expr::Lit(serde_json::Value::String(path)) => {
                    made.cases = ast::EvalCases::File(path);
                }
                ast::Expr::Str(parts) if parts.iter().all(|p| matches!(p, ast::Part::Lit(_))) => {
                    let path: String = parts
                        .iter()
                        .map(|p| match p {
                            ast::Part::Lit(s) => s.as_str(),
                            ast::Part::Expr(_) => "",
                        })
                        .collect();
                    made.cases = ast::EvalCases::File(path);
                }
                _ => {
                    wrong.push(format!(
                        "line {at}: eval \"{}\": `cases from {}` takes the path of a file, written out: `\"evals/cases.json\"`",
                        ev.name,
                        made.cases_input.clone().unwrap_or_default()
                    ));
                    continue;
                }
            }
        }
        if let Some(v) = value(&made.times_input) {
            match v {
                ast::Expr::Lit(serde_json::Value::Number(n))
                    if n.as_u64().is_some_and(|n| (1..=10_000).contains(&n)) =>
                {
                    made.times = n.as_u64().unwrap_or(1) as u32;
                }
                _ => {
                    wrong.push(format!(
                        "line {at}: eval \"{}\": `times {}` takes a whole number, 1 or more, written out",
                        ev.name,
                        made.times_input.clone().unwrap_or_default()
                    ));
                    continue;
                }
            }
        }
        made.made_of = None;
        *ev = made;
    }
    wrong
}

/// `(brain, emails = ...)`: what a template takes, for an error.
fn inputs_of(t: &ast::EvalTemplate) -> String {
    if t.params.is_empty() {
        return "nothing".into();
    }
    let names: Vec<String> = t
        .params
        .iter()
        .map(|p| {
            if p.default.is_some() {
                format!("{}?", p.name)
            } else {
                p.name.clone()
            }
        })
        .collect();
    format!("({}; `?` has a default)", names.join(", "))
}

/// `model: qwen`: each agent that names a model of the top of a file is
/// given it. Answers what is wrong: a model named twice, or not at all.
fn name_models(file: &mut ast::File) -> Vec<String> {
    let mut wrong = inherit_agents(file);
    wrong.extend(house::settle(file));
    wrong.extend(expand_evals(file));
    for (i, m) in file.models.iter().enumerate() {
        if file.models[..i].iter().any(|o| o.name == m.name) {
            wrong.push(format!(
                "line {}: the model `{}` is named twice",
                m.line, m.name
            ));
        }
    }
    for a in &mut file.agents {
        if let Some(name) = &a.model_ref {
            match file.models.iter().find(|m| &m.name == name) {
                Some(m) => {
                    a.model = m.file.clone();
                    a.source = Some((m.repo.clone(), m.file.clone()));
                    if m.kind != catalogue::Kind::Text {
                        a.does = Some(m.kind);
                    }
                    a.with = m.with.clone();
                    a.served = m.serve.clone();
                }
                // An environment variable, by its looks.
                None if ast::is_variable(name) => match a.provider.as_str() {
                    "local" => wrong.push(format!(
                        "line {}: agent `{}`: the model it is served from is named in the program, `model: hub::text::qwen_0_5b`, and not by a variable: a variable names a model of a provider (`anthropic`, `openai`)",
                        a.line, a.name
                    )),
                    _ => {
                        a.model = name.clone();
                        a.model_var = Some(name.clone());
                    }
                },
                None => wrong.push(format!(
                    "line {}: agent `{}`: no model `{name}`; name one at the top of a file: `let {name} = await hub::text::qwen_0_5b`",
                    a.line, a.name
                )),
            }
        }
    }
    wrong
}

impl Program {
    /// One source, no imports.
    pub fn parse(src: &str) -> Result<Program, Vec<String>> {
        if let Some((line, why)) = marks::too_new(src) {
            return Err(vec![format!("line {line}: {why}")]);
        }
        let schemas = openapi::held::written_here(src)
            .map_err(|(line, why)| vec![format!("line {line}: {why}")])?;
        let mut file = parser::parse_file(&schemas.text).map_err(|e| vec![e])?;
        file.looser = schemas.put(&mut file, 0);
        if let Some(i) = file.imports.first() {
            return Err(vec![format!(
                "line {}: `import` needs files: load the program from disk",
                i.line
            )]);
        }
        if let Some(s) = file.skills.first() {
            return Err(vec![format!(
                "line {}: `skill` needs files: load the program from disk",
                s.line
            )]);
        }
        if let Some(p) = file.packages.first() {
            return Err(vec![format!(
                "line {}: `package` needs files: load the program from disk",
                p.line
            )]);
        }
        if let Some(k) = file.knowledge.iter().find(|k| !k.from.is_empty()) {
            return Err(vec![format!(
                "line {}: `knowledge ... from: \"files\"` needs files: load the program from disk",
                k.line
            )]);
        }
        let wrong = name_models(&mut file);
        if !wrong.is_empty() {
            return Err(wrong);
        }
        let base = made::asked(&file).then(|| std::sync::Arc::new(file.clone()));
        let errs = verify(&mut file);
        if !errs.is_empty() {
            return Err(errs);
        }
        migrate::seal(&mut file);
        file.made_base = base;
        Ok(Program {
            plan: plan::plan_hash(&marks::left_out(src, &file.aside)),
            file: std::sync::Arc::new(file),
            files: vec![],
            root: PathBuf::new(),
            on_model: None,
        })
    }

    /// A file, or a directory holding a `main.leash`, with everything it imports.
    pub fn load(path: &str) -> Result<Program, Vec<String>> {
        Program::load_with(path, false, false)
    }

    /// An earlier version, for the runs that are on it. Its tests are of no
    /// use to a run: one this engine refuses, being stricter than the engine
    /// it was written for, does not leave the runs with no program.
    pub(crate) fn load_earlier(path: &str) -> Result<Program, Vec<String>> {
        Program::load(path).or_else(|_| Program::load_with(path, false, true))
    }

    /// The same, for writing `tools.lock`: `tools verified only` does not
    /// ask for the lock that is about to be written.
    pub fn load_locking(path: &str) -> Result<Program, Vec<String>> {
        Program::load_with(path, true, false)
    }

    fn load_with(path: &str, locking: bool, untested: bool) -> Result<Program, Vec<String>> {
        let Merged {
            file: mut merged,
            files,
            planned,
            text_sources,
            root,
            ..
        } = merge(path, locking)?;
        if untested {
            merged.tests.clear();
            merged.evals.clear();
        }
        let base = made::asked(&merged).then(|| std::sync::Arc::new(merged.clone()));
        let errs = verify(&mut merged);
        if !errs.is_empty() {
            return Err(errs.iter().map(|e| locate(e, &files)).collect());
        }
        for a in &mut merged.agents {
            if let Some(name) = &a.system_ref {
                a.system = merged
                    .texts
                    .iter()
                    .find(|t| &t.name == name)
                    .map(|t| t.content.clone());
            }
        }
        migrate::seal(&mut merged);
        merged.made_base = base;
        merged.places = files.iter().map(|f| from_folder(f, &root)).collect();
        Ok(Program {
            file: std::sync::Arc::new(merged),
            plan: plan::plan_hash_of(
                &planned.iter().map(String::as_str).collect::<Vec<_>>(),
                &text_sources.iter().map(String::as_str).collect::<Vec<_>>(),
            ),
            files,
            root,
            on_model: None,
        })
    }

    /// The named workflow, or the one called `main`, or the first. A name
    /// from outside may have hyphens where the program's has `_`, as other
    /// systems write theirs: `send-reminder` for `send_reminder`.
    pub fn workflow(&self, name: Option<&str>) -> Result<&ast::Workflow, String> {
        match name {
            Some(n) => self
                .file
                .workflow(n)
                .or_else(|| self.file.workflow(&n.replace('-', "_")))
                .ok_or_else(|| {
                    let known: Vec<&str> = self
                        .file
                        .workflows
                        .iter()
                        .map(|w| w.name.as_str())
                        .collect();
                    format!("no workflow `{n}`. This program has: {}", known.join(", "))
                }),
            // The same one a start without a name picks, for `plan`, an
            // audit and a run begun in code alike.
            None => self.startable(None),
        }
    }

    /// The workflow someone outside the program asks to start: the command
    /// line or the server. A module's workflow is started from outside only
    /// if it is `public`: what is private to a module is reached through it.
    /// Runs the program starts itself (a schedule, `spawn`, a signal) are not
    /// asked here.
    pub fn startable(&self, name: Option<&str>) -> Result<&ast::Workflow, String> {
        // Not named: `main`, else the first that may be started from here.
        let wf = match name {
            None => match self.file.workflow("main") {
                Some(w) => w,
                None => self
                    .file
                    .workflows
                    .iter()
                    .find(|w| {
                        w.not_startable().is_none()
                            && (!w.name.contains("::") || self.file.public.contains(&w.name))
                    })
                    .ok_or_else(|| {
                        "this program has no workflow to start from outside: write `main { ... }`, or `public` before a module's workflow".to_string()
                    })?,
            },
            Some(_) => self.workflow(name)?,
        };
        if let Some((home, _)) = wf.name.rsplit_once("::") {
            if !self.file.public.contains(&wf.name) {
                return Err(format!(
                    "`{}` is private to `{home}`: write `public` before it to start it from outside the program, or start a workflow that runs it",
                    wf.name
                ));
            }
        }
        Ok(wf)
    }

    /// The workflow that a new run is of. One that no name was given for is
    /// `main`, or the only one there is: which of several is not guessed.
    pub fn to_begin(&self, name: Option<&str>) -> Result<&ast::Workflow, String> {
        let first = self.startable(name)?;
        if name.is_some() || first.name == "main" {
            return Ok(first);
        }
        let all: Vec<&str> = (self.file.workflows.iter())
            .filter(|w| w.not_startable().is_none())
            .filter(|w| !w.name.contains("::") || self.file.public.contains(&w.name))
            .map(|w| w.name.as_str())
            .collect();
        match all.len() {
            0 | 1 => Ok(first),
            n => Err(format!(
                "which workflow? The program has no `main`, and {n} that could begin: `{}`",
                all.join("`, `")
            )),
        }
    }

    /// Every step with the address it keeps for the whole run.
    pub fn plan_text(&self, workflow: Option<&str>) -> Result<String, String> {
        Ok(plan::render(&self.file, self.workflow(workflow)?))
    }

    /// The plan as data, for `leash plan --format json`: the workflow named,
    /// or the one a start without a name picks and then every other
    /// workflow of the program, each as it would be played started on its
    /// own. Each step is a node with its address, kind, file and line, what
    /// its kind says (a task's agent and checks, an ask's role), and the
    /// steps it holds.
    pub fn plan_json(&self, workflow: Option<&str>) -> Result<serde_json::Value, String> {
        let first = self.workflow(workflow)?;
        let mut all = vec![first];
        if workflow.is_none() {
            all.extend(self.file.workflows.iter().filter(|w| w.name != first.name));
        }
        let workflows: Vec<serde_json::Value> = all
            .iter()
            .enumerate()
            .map(|(i, w)| {
                // The workflow is the root of its tree: what it holds are
                // its steps.
                let mut tree = plan::tree(&self.file, w).json(&self.files);
                if let Some(m) = tree.as_object_mut() {
                    let steps = m.remove("children").unwrap_or_default();
                    m.insert("default".into(), (i == 0).into());
                    m.insert("steps".into(), steps);
                }
                tree
            })
            .collect();
        Ok(serde_json::json!({"plan": self.plan, "workflows": workflows}))
    }

    /// Reads a run's journal back against the plan: what was played, what is
    /// left, and anything that should not be there.
    pub fn audit(&self, journal: &str) -> Result<audit::Audit, String> {
        // A run is read against the version it is on.
        let on = versions::on_shared(self, journal)?;
        let me = on.as_deref().unwrap_or(self);
        let j = Journal::existing(journal)?;
        let name = j
            .events
            .first()
            .and_then(|e| e["data"]["workflow"].as_str());
        let wf = me.workflow(name)?;
        let mut a = audit::audit(&me.file, wf, &j.events);
        // Whose run it is: what the first line says and the folder it is in
        // are one tenant, or the journal was moved or edited.
        if let Some(first) = j.events.first() {
            let said = tenant::recorded(first);
            let place = tenant::of_journal(journal);
            if said != place {
                a.problems.insert(
                    0,
                    format!(
                        "this run says it is tenant `{said}`'s, and its journal is in the folder of tenant `{place}`"
                    ),
                );
            }
        }
        Ok(a)
    }

    /// Each place the program says untrusted text is safe where it may not
    /// go (`.vouch("...")`): where, and the reason given.
    pub fn vouches(&self) -> Vec<String> {
        taint::vouched(&self.file)
            .into_iter()
            .map(|(line, why)| locate(&format!("line {line}: vouched: {why}"), &self.files))
            .collect()
    }

    /// The `isolated` loops whose losses nothing reads: what `leash check`
    /// warns of.
    pub fn loss_warnings(&self) -> Vec<String> {
        losses::warnings(&self.file)
            .into_iter()
            .map(|(line, m)| locate(&format!("line {line}: warning: {m}"), &self.files))
            .collect()
    }

    /// Each package whose tools or agents the program takes while the
    /// package's own policy stays behind, one line each.
    pub fn package_warnings(&self) -> Vec<String> {
        brings::unheld(&self.file)
    }

    /// The calls that `autonomy: ask` does not hold: what `leash check` warns
    /// of.
    pub fn unasked_warnings(&self) -> Vec<String> {
        unasked::warnings(&self.file)
            .into_iter()
            .map(|(line, m)| locate(&format!("line {line}: warning: {m}"), &self.files))
            .collect()
    }

    /// The workflows whose `on fail` no failure reaches: what `leash check`
    /// warns of.
    pub fn deaf_warnings(&self) -> Vec<String> {
        unsaid::deaf(&self.file)
            .into_iter()
            .map(|(line, m)| locate(&format!("line {line}: warning: {m}"), &self.files))
            .collect()
    }

    /// Where a task that can be tried again is offered a tool that acts and
    /// is not `once`: what `leash check` warns of.
    pub fn retry_warnings(&self) -> Vec<String> {
        once::warnings(&self.file)
            .into_iter()
            .map(|(line, m)| locate(&format!("line {line}: warning: {m}"), &self.files))
            .collect()
    }

    /// Every call the run made to a tool that acts, with who said yes to it.
    pub fn actions(&self, journal: &str) -> Result<Vec<audit::Action>, String> {
        let on = versions::on_shared(self, journal)?;
        let me = on.as_deref().unwrap_or(self);
        let j = Journal::existing(journal)?;
        Ok(audit::actions(&me.file, &j.events))
    }

    /// Plays every `test` block. Nothing leaves the process.
    pub fn test(&self) -> Vec<TestReport> {
        self.test_where(&|_| true)
    }

    /// Plays the `test` blocks whose name `keep` says yes to.
    pub fn test_where(&self, keep: &dyn Fn(&str) -> bool) -> Vec<TestReport> {
        self.file
            .tests
            .iter()
            .filter(|t| keep(&t.name))
            .map(|t| {
                let mut r = testing::run_test(&self.file, &self.plan, t);
                r.failures = r.failures.iter().map(|f| locate(f, &self.files)).collect();
                r
            })
            .collect()
    }

    /// Plays each test again, its process ended at one line after the other:
    /// `leash test --crash`. A test that does not hold whole is an `Err`.
    pub fn crashed(
        &self,
        keep: &dyn Fn(&str) -> bool,
        each: &mut dyn FnMut(Result<crash::Crashed, Box<TestReport>>),
    ) {
        for t in self.file.tests.iter().filter(|t| keep(&t.name)) {
            let said = |all: &mut Vec<String>| {
                for f in all {
                    *f = locate(f, &self.files);
                }
            };
            each(match crash::each_line(&self.file, &self.plan, t) {
                Ok(mut c) => {
                    c.broken.iter_mut().for_each(|b| said(&mut b.failures));
                    Ok(c)
                }
                Err(mut r) => {
                    said(&mut r.failures);
                    Err(r)
                }
            });
        }
    }

    /// Plays each test again, what is side by side in other orders:
    /// `leash test --orders`. A test that does not hold as written is an `Err`.
    pub fn ordered(
        &self,
        keep: &dyn Fn(&str) -> bool,
        each: &mut dyn FnMut(Result<orders::Ordered, Box<TestReport>>),
    ) {
        for t in self.file.tests.iter().filter(|t| keep(&t.name)) {
            let said = |all: &mut Vec<String>| {
                for f in all {
                    *f = locate(f, &self.files);
                }
            };
            each(match orders::every_order(&self.file, &self.plan, t) {
                Ok(mut o) => {
                    o.broken.iter_mut().for_each(|b| said(&mut b.failures));
                    Ok(o)
                }
                Err(mut r) => {
                    said(&mut r.failures);
                    Err(r)
                }
            });
        }
    }

    /// Compares what the tests' `expect snapshot` took with the files of
    /// the program's `snapshots/`, and writes them under `accept`: what
    /// differs is put in the reports' failures.
    pub fn snapshots(&self, reports: &mut [TestReport], accept: bool) -> snapshot::Tally {
        let dir = snapshot::dir(&self.root, self.files.first().map(String::as_str));
        let shown = dir
            .strip_prefix(&self.root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| dir.to_string_lossy().to_string());
        let known: Vec<String> = snapshot::files(&self.file)
            .into_iter()
            .map(|(f, _, _)| f)
            .collect();
        let before: Vec<usize> = reports.iter().map(|r| r.failures.len()).collect();
        let tally = snapshot::settle(&dir, &shown, &self.plan, &known, reports, accept);
        for (r, n) in reports.iter_mut().zip(before) {
            for f in &mut r.failures[n..] {
                *f = locate(f, &self.files);
            }
        }
        tally
    }

    /// What of the plan the tests whose reports are given played.
    pub fn coverage(&self, reports: &[TestReport]) -> coverage::Coverage {
        coverage::of(&self.file, &self.files, reports)
    }
}

/// One run's outcome and what it still waits for.
#[derive(Debug)]
pub struct Run {
    pub outcome: Outcome,
    /// The `ask.waiting` events nobody has answered yet.
    pub pending: Vec<Value>,
    /// Events the journal already held when this process started.
    pub resumed_from: usize,
    /// The texts this run took as they were handed in: no check of their
    /// task read them (`unchecked: ok` aside). "Done" says nothing of them.
    pub unchecked: Vec<unchecked::Unchecked>,
    /// Handlers of the application that failed while the run went on, each
    /// with what it said.
    pub handlers_failed: Vec<(String, String)>,
    /// Where a run that failed began to: `main.leash:12, in main/pay`.
    pub broke: Option<String>,
    /// Why it is left where it is, neither over nor waiting for anything of
    /// its own: its journal, or what it shares with other runs, could not be
    /// written (a full disk). Nothing was done past what is on record, and
    /// played again it goes on from there. `outcome` is `Waiting` then.
    pub held: Option<String>,
}

/// Who is told of a run by its id.
type Told<'a> = std::sync::Arc<dyn Fn(&str) + Send + Sync + 'a>;

pub struct Engine<'a> {
    program: &'a Program,
    host: Box<dyn Host + 'a>,
    journal: Option<String>,
    print: bool,
    observers: Vec<Observer<'a>>,
    spawner: Option<runtime::Spawner<'a>>,
    board: Option<std::sync::Arc<dyn board::Board + 'a>>,
    meet: Option<meet::Meet>,
    inbox: Option<std::sync::Arc<dyn inbox::Inbox + 'a>>,
    on_signal: Option<runtime::SignalWatcher<'a>>,
    on_stopped: Option<Told<'a>>,
    beyond: Option<runtime::Beyond<'a>>,
    member: String,
    seen: Option<std::sync::Arc<dyn events::Seen + 'a>>,
    skew_ms: u64,
    origin: Value,
    halt: host::Halt,
    keep_version: bool,
    no_sleep: bool,
    who: Option<String>,
    stay_ms: Option<u64>,
    wanted: Option<&'a (dyn Fn() -> bool + Sync)>,
    trials: trial::Take,
    kept_results: bool,
    frozen: Option<u64>,
    /// The tenant the run is for, and its profile when the operator already
    /// read it (the server does, before it accepts a run).
    tenant: Option<String>,
    profile: Option<Value>,
    given_up: Option<String>,
    debug: Option<std::sync::Arc<dyn runtime::Debugger + 'a>>,
}

impl<'a> Engine<'a> {
    pub fn new(program: &'a Program, host: impl Host + 'a) -> Self {
        Engine {
            program,
            host: Box::new(host),
            journal: None,
            print: false,
            observers: vec![],
            spawner: None,
            board: None,
            meet: None,
            inbox: None,
            on_signal: None,
            on_stopped: None,
            beyond: None,
            member: String::new(),
            seen: None,
            skew_ms: 0,
            origin: Value::Null,
            halt: Default::default(),
            keep_version: true,
            no_sleep: false,
            who: None,
            stay_ms: None,
            wanted: None,
            trials: trial::Take::Drawn,
            kept_results: true,
            frozen: None,
            tenant: None,
            profile: None,
            given_up: None,
            debug: None,
        }
    }

    /// A debugger told of each step and event of the run, which may hold
    /// it where it stands (`leash dap`).
    pub fn debugger(mut self, d: std::sync::Arc<dyn runtime::Debugger + 'a>) -> Self {
        self.debug = Some(d);
        self
    }

    /// The client business the run is for. A tenant other than `default`
    /// keeps its runs in `<runs>/tenants/<id>/`: a journal elsewhere is
    /// refused, so that what the run keeps beside it (board, inbox, versions)
    /// is the tenant's own.
    pub fn tenant(mut self, id: &str) -> Self {
        self.tenant = Some(id.to_string());
        self
    }

    /// The profile of the tenant, already read and checked (`tenant::resolve`):
    /// the engine then reads none.
    pub fn tenant_profile(mut self, profile: Value) -> Self {
        self.profile = Some(profile);
        self
    }

    /// The run could not be begun, and is not tried again: it is written down
    /// as begun and failed, with this reason, and nothing of it is played.
    pub fn give_up(mut self, why: Option<String>) -> Self {
        self.given_up = why;
        self
    }

    /// The engine's clock stands at this moment (milliseconds since 1970) when
    /// the run begins, in place of the machine's: for a test or a simulation
    /// of a policy that reads the time of day.
    pub fn clock_at(mut self, ms: u64) -> Self {
        self.frozen = Some(ms);
        self
    }

    /// Which agent each `trial` of the program gives the run, in place of
    /// drawing it: the program's own for those not named.
    pub fn trials(mut self, take: trial::Take) -> Self {
        self.trials = take;
        self
    }

    /// `false`: a task that says `reuse:` is done again, and what it makes is
    /// not kept: for runs that measure how often a model gets it right.
    pub(crate) fn kept_results(mut self, on: bool) -> Self {
        self.kept_results = on;
        self
    }

    /// The person who starts the run, by name: what a policy that says `not
    /// starter` tells people apart by. Without one the person is the role.
    pub fn starter(mut self, who: Option<&str>) -> Self {
        self.who = who.filter(|w| !w.is_empty()).map(String::from);
        self
    }

    /// How long a run that waits for a lock (`hold`) stays in this process
    /// (an hour, unsaid). Past that it is parked on its journal, as one that
    /// waits for a person is, and goes on when it is played again.
    pub fn parked_after(mut self, ms: u64) -> Self {
        self.stay_ms = Some(ms);
        self
    }

    /// Whether another run waits for the place this one is played in. While
    /// it says yes, a run that waits for a lock is parked at once: a place
    /// is for a run that has something to do.
    pub fn parked_when(mut self, wanted: &'a (dyn Fn() -> bool + Sync)) -> Self {
        self.wanted = Some(wanted);
        self
    }

    /// A clock that is said, not spent: a `wait`, a hold before a retry and
    /// the engine's own pauses between tries return at once. For tests.
    pub fn without_sleeping(mut self) -> Self {
        self.no_sleep = true;
        self.host.no_sleep();
        self
    }

    /// Moves the clock forward by this many milliseconds, as time spent
    /// while a run was parked. For tests.
    pub fn skewed(mut self, ms: u64) -> Self {
        self.skew_ms = ms;
        self
    }

    /// The clock the run reads, moved on by this many milliseconds: for
    /// what a day does to deferred work, without waiting a day.
    pub fn clock_skew(mut self, ms: u64) -> Self {
        self.skew_ms = ms;
        self
    }

    /// Whether the version of the program is kept beside the journal when the
    /// run is played (the default). A run played to its end in one go, whose
    /// journal is thrown away (an eval's), has no use for it.
    pub fn keep_version(mut self, on: bool) -> Self {
        self.keep_version = on;
        self
    }

    /// The run ends `cancelled` at its next step once `stopper.stop(..)` is
    /// called, from any thread. A run with a journal on disk is also
    /// stopped by `leash::cancel`, from any process.
    pub fn stopper(mut self, stopper: &host::Stopper) -> Self {
        self.halt = self.halt.or(stopper.halt());
        self
    }

    /// With real models and tools, as the file declares them.
    pub fn live(program: &'a Program) -> Self {
        Engine::new(program, LiveHost::new(&program.file))
    }

    /// With real models and tools, keeping the model servers `shared` holds
    /// from one run to the next.
    pub fn live_sharing(program: &'a Program, shared: &live::Shared) -> Self {
        Engine::new(program, LiveHost::sharing(&program.file, shared))
    }

    /// The models' answers as they come, piece by piece, to `sink`.
    pub fn stream(mut self, sink: host::Sink) -> Self {
        self.host.stream_to(sink);
        self
    }

    /// Where the run is written. Running again on the same file resumes it.
    pub fn journal(mut self, path: &str) -> Self {
        self.journal = Some(path.to_string());
        self
    }

    /// Print each new event as a line, as the command line does.
    pub fn print_events(mut self, on: bool) -> Self {
        self.print = on;
        self
    }

    /// Sees every new event of the run as it is written: the live feed.
    pub fn on_event(mut self, f: impl FnMut(&Value) + Send + 'a) -> Self {
        self.observers.push(Box::new(f));
        self
    }

    /// What began this run, when it was not a person: a `Spawn::origin`, a
    /// schedule, a signal from outside. It goes on the run's first line, so
    /// a run can be traced back to what caused it.
    pub fn origin(mut self, o: Value) -> Self {
        self.origin = o;
        self
    }

    /// Where the team's figures live. The command line and the server keep
    /// them in a file beside the journals (`board::FileBoard`); without one,
    /// a run keeps them in memory and nobody else sees them.
    pub fn board(mut self, b: impl board::Board + 'a) -> Self {
        self.board = Some(std::sync::Arc::new(b));
        self
    }

    /// Where the locks of the workspace are held, which its other members
    /// look at too (`meet::Meet`). A run that is given a board and holds one
    /// of them is refused without it.
    pub fn meet(mut self, m: Option<meet::Meet>) -> Self {
        self.meet = m;
        self
    }

    /// Where signals for waiting runs are kept (`wait for signal`, and what
    /// `emit` leaves for them). The command line and the server keep them in
    /// a folder beside the journals; without one given, a run with a journal
    /// uses `signals/` beside it and a run with none keeps them in memory.
    pub fn inbox(mut self, i: impl inbox::Inbox + 'a) -> Self {
        self.inbox = Some(std::sync::Arc::new(i));
        self
    }

    /// Told when an `emit` step of the run leaves a signal in the inbox: the
    /// runs that wait for it can be played now, and the signals that are
    /// gathered looked at. The server does so, and the command line; without
    /// one, the runs take it when they are next played.
    pub fn on_signal(mut self, f: impl Fn(&inbox::Signal) + Send + Sync + 'a) -> Self {
        self.on_signal = Some(std::sync::Arc::new(f));
        self
    }

    /// Told the id of another run when this one has told it to stop (`cancel
    /// account(user)`): one that nobody plays now can be played, only to be
    /// wound up. The server does so, and the command line.
    pub fn on_stopped(mut self, f: impl Fn(&str) + Send + Sync + 'a) -> Self {
        self.on_stopped = Some(std::sync::Arc::new(f));
        self
    }

    /// Where an `emit` step also sends its signal: the other members of the
    /// workspace this program is in (`leash serve` on a workspace). It answers
    /// what the signal began or woke there, which goes on the journal's
    /// `signal.emitted` line as `to`.
    pub fn beyond(
        mut self,
        f: impl Fn(&inbox::Signal) -> Result<Vec<Value>, String> + Send + Sync + 'a,
    ) -> Self {
        self.beyond = Some(std::sync::Arc::new(f));
        self
    }

    /// The name of this program in its workspace: part of the ids that its
    /// signals go out under.
    pub fn member(mut self, name: &str) -> Self {
        self.member = name.to_string();
        self
    }

    /// The engine's clock runs this far ahead of the machine's: for a test
    /// or a simulation that plays a run as if days had gone by, with no one
    /// waiting for them.
    pub fn clock_ahead(mut self, ms: u64) -> Self {
        self.skew_ms = ms;
        self
    }

    /// Where what a `watch` has seen is kept: `watch/` beside the journal, or
    /// memory when the run has none.
    pub fn seen(mut self, s: impl events::Seen + 'a) -> Self {
        self.seen = Some(std::sync::Arc::new(s));
        self
    }

    /// How the runs asked for by `spawn` steps begin. The command line starts
    /// a process for each and the server a thread; an application gives its
    /// own. Without one, a `spawn` step fails, and says so.
    pub fn on_spawn(
        mut self,
        f: impl Fn(&runtime::Spawn) -> Result<(), String> + Send + Sync + 'a,
    ) -> Self {
        self.spawner = Some(std::sync::Arc::new(f));
        self
    }

    pub fn run(
        mut self,
        workflow: Option<&str>,
        inputs: &Value,
        context: &Value,
        role: &str,
    ) -> Result<Run, String> {
        let wf = self.program.workflow(workflow)?;
        if let Some(why) = wf.not_startable() {
            return Err(why);
        }
        // Asked before anything is played; told through the run's own record
        // once there is one, so that a run nobody watches does not vanish.
        // A run told to stop is only wound up: nothing outside is reached,
        // so nothing outside is asked about first.
        let told = self
            .journal
            .as_deref()
            .is_some_and(|p| stop_word(p).is_some());
        let refused = if self.given_up.is_some() {
            self.given_up.clone()
        } else if told {
            None
        } else {
            self.host.preflight().err()
        };
        // The version this run plays on is kept beside its journal, so that
        // it finishes on it however the program changes (`versions.rs`).
        // Not for a run that is on another version than this program's.
        if let Some(path) = self.journal.as_deref().filter(|_| self.keep_version) {
            let text = crate::journal::text(path).unwrap_or_default();
            let on = versions::plan_of(&text);
            if on.as_deref().is_none_or(|p| p == self.program.plan) {
                if let Err(e) = versions::keep(self.program, path) {
                    // A run that begins unkept could not be promised its
                    // version; one already begun is not stopped for it.
                    if on.is_none() {
                        return Err(format!("this version of the program cannot be kept beside the run, so the run is not begun: {e}"));
                    }
                }
            }
        }
        let journal = Journal::play_signed(
            self.journal.as_deref(),
            &self.program.plan,
            self.print,
            self.program.file.signing_var(),
        )?;
        if journal.first_plan().is_some() {
            let old = journal.plan_now();
            if old != self.program.plan {
                let kept = match self.journal.as_deref() {
                    Some(path) if versions::is_kept(path, &old) => {
                        "That version is kept: `leash run`, `leash serve` and the other commands read it back and play the run on it."
                    }
                    _ => "That version was not kept (the run began on a Leash that kept none).",
                };
                return Err(format!(
                    "this run is on plan {} and the program is now plan {}.\n\
                     A run finishes on the plan it started with. {kept}\n\
                     If the change only touches steps not played yet, `leash migrate <program> <journal>` carries the run over.",
                    old.get(..12).unwrap_or(&old),
                    &self.program.plan[..12]
                ));
            }
            if self.print {
                println!(
                    "-- resuming: {} event(s) already in the journal",
                    journal.loaded
                );
            }
        }
        let resumed_from = journal.loaded;
        // Whose run it is: said once, when it begins, and never changed. By
        // where the journal is (a tenant's folder), by what the engine was
        // told, and by what the first line says: all three agree or nothing
        // is played.
        let (tenant_id, profile) = {
            let place = self.journal.as_deref().map(tenant::of_journal);
            let id = match (&self.tenant, &place) {
                (Some(t), place) => {
                    tenant::check(t)?;
                    if let (Some(p), Some(j)) = (place, self.journal.as_deref()) {
                        if p != t {
                            return Err(format!(
                                "tenant `{t}`: its runs are kept in <runs>/tenants/{t}/, and {j} is not there{}",
                                if p == tenant::DEFAULT { String::new() } else { format!(" (it is tenant `{p}`'s)") }
                            ));
                        }
                    }
                    t.clone()
                }
                (None, Some(p)) => p.clone(),
                (None, None) => tenant::DEFAULT.to_string(),
            };
            // The tools that take a key per tenant take this one's, found in
            // its folder: the folder the journal is in.
            let folder = self
                .journal
                .as_deref()
                .and_then(|j| std::path::Path::new(j).parent())
                .map(std::path::Path::to_path_buf);
            self.host.act_for(&id, folder.as_deref());
            match journal.events.first() {
                Some(first) => {
                    let said = tenant::recorded(first);
                    if said != id {
                        return Err(format!(
                            "this run belongs to tenant `{said}`, not to `{id}`: a run keeps its tenant from its first line"
                        ));
                    }
                    (id, first["data"]["profile"].clone())
                }
                None => {
                    let profile = match (self.program.file.tenant.is_some(), self.profile.take()) {
                        (false, _) => Value::Null,
                        (true, Some(p)) => p,
                        (true, None) if self.given_up.is_some() => Value::Null,
                        (true, None) => {
                            match tenant::fetch(&self.program.file, &id, &mut *self.host) {
                                Ok(p) => p,
                                Err(m) => {
                                    // A run refused before it began leaves no
                                    // empty journal behind.
                                    if let Some(j) = self.journal.as_deref() {
                                        if std::fs::metadata(j).is_ok_and(|m| m.len() == 0) {
                                            let _ = std::fs::remove_file(j);
                                        }
                                    }
                                    return Err(m);
                                }
                            }
                        }
                    };
                    (id, profile)
                }
            }
        };
        // A run belongs to what it was started with. Resuming it under other
        // inputs or another role would play a different run on the same record.
        let recorded = journal
            .events
            .first()
            .map(|e| journal::as_it_was(e)["data"].clone());
        // What its tenant chose for the agents, kept beside its runs.
        let chosen = match (
            &recorded,
            self.journal
                .as_deref()
                .and_then(|j| std::path::Path::new(j).parent()),
        ) {
            (None, Some(folder)) => choice::kept(&self.program.file, folder)
                .unwrap_or_else(|m| {
                    // The program's own models are always a right answer.
                    eprintln!("leash: what the tenant chose for its agents cannot be read, the program's are used: {m}");
                    Value::Null
                }),
            _ => Value::Null,
        };
        // A secret it is given is put away before anything of it is written.
        let its = match &recorded {
            Some(d) => self.program.workflow(d["workflow"].as_str()).ok(),
            None => Some(wf),
        };
        let folder = self.journal.as_deref().map(std::path::Path::new);
        let run = folder.and_then(|j| j.file_stem()?.to_str()).unwrap_or("");
        let folder = folder.and_then(std::path::Path::parent);
        let secret = match its.filter(|_| self.host.live()) {
            Some(w) => secrets::inputs(&self.program.file, w, inputs, folder, run, true)?,
            None => inputs.clone(),
        };
        let inputs = &secret;
        let (wf, inputs, context, role) = match &recorded {
            Some(d) => {
                let same =
                    |given: &Value, kept: &Value| given == kept || given == &serde_json::json!({});
                if !same(inputs, &d["inputs"]) || !same(context, &d["context"]) {
                    return Err("this run was started with other inputs: resume it without any, or start a new run".into());
                }
                if d["by"] != role {
                    return Err(format!(
                        "this run was started by `{}`: resume it as that role",
                        d["by"].as_str().unwrap_or("")
                    ));
                }
                if workflow.is_some_and(|w| d["workflow"] != w) {
                    return Err(format!(
                        "this run is `{}`, not `{}`",
                        d["workflow"].as_str().unwrap_or(""),
                        workflow.unwrap_or("")
                    ));
                }
                (
                    self.program.workflow(d["workflow"].as_str())?,
                    &d["inputs"],
                    &d["context"],
                    d["by"].as_str().unwrap_or(role),
                )
            }
            None => (wf, inputs, context, role),
        };
        if let (Some(_), None, Some(l)) = (
            &self.board,
            &self.meet,
            lock::meets(&self.program.file).first(),
        ) {
            return Err(meet::unmet(&l.named(), None));
        }
        self.host.hold_long_waits(failure::program_handles(
            &self.program.file,
            failure::FailKind::Quota,
        ));
        // The sets whose server says which tools they have (`use: all`): what
        // this one lists now, or what the run was begun with.
        let mut refused = refused;
        let spelled = match whole::sets(&self.program.file).is_empty() {
            true => None,
            false => {
                let listed = match &recorded {
                    Some(d) => {
                        let listed = whole::read(&d["listed"]);
                        for (set, names) in &listed {
                            self.host.knows(set, names);
                        }
                        listed
                    }
                    None if refused.is_some() => vec![],
                    // The call a run queued is one of that run's tools.
                    None if self.origin["queued"]["listed"].is_object() => {
                        let listed = whole::read(&self.origin["queued"]["listed"]);
                        for (set, names) in &listed {
                            self.host.knows(set, names);
                        }
                        listed
                    }
                    None => {
                        let mut listed = vec![];
                        let reached = self.program.reached(&wf.name);
                        for set in whole::offered(&self.program.file, &reached) {
                            match self.host.every_tool(&set) {
                                Ok(names) => {
                                    self.host.knows(&set, &names);
                                    listed.push((set, names));
                                }
                                Err(m) => refused = Some(format!(
                                    "tools `{set}` (`use: all`): its server did not say which tools it has: {m}"
                                )),
                            }
                        }
                        refused = refused.or_else(|| whole::unheld(&self.program.file, &listed));
                        listed
                    }
                };
                Some((
                    whole::told(&self.program.file, &listed),
                    whole::said(&listed),
                ))
            }
        };
        let (file, listed) = match &spelled {
            Some((file, listed)) => (file, listed.clone()),
            None => (&*self.program.file, Value::Null),
        };
        let wf = file.workflow(&wf.name).unwrap_or(wf);
        let mut rt = Runtime::new(file, &mut *self.host, journal, self.observers);
        rt.listed = listed;
        rt.who = self.who.clone();
        if let Some(ms) = self.stay_ms {
            rt.stay_ms = ms;
        }
        rt.wanted = self.wanted;
        rt.tenant = tenant_id;
        rt.profile = profile;
        rt.chosen = chosen;
        rt.trials = self.trials;
        rt.kept_results = self.kept_results;
        rt.frozen = self.frozen;
        // A run is begun, and what the runs share is changed, by one whose own
        // record is on the disk (`on_disk.rs`).
        if let Some(begin) = self.spawner {
            let journal = rt.journal.clone();
            rt.spawner(std::sync::Arc::new(move |next: &runtime::Spawn| {
                journal.settle();
                begin(next)
            }));
        }
        if let Some(board) = self.board {
            let journal = rt.journal.clone();
            rt.board(std::sync::Arc::new(on_disk::Shown { board, journal }));
        }
        rt.meet = self.meet;
        match (self.inbox, &self.journal) {
            (Some(i), _) => rt.inbox(i),
            (None, Some(j)) => rt.inbox(std::sync::Arc::new(inbox::FileInbox::beside(j))),
            (None, None) => rt.inbox(std::sync::Arc::new(inbox::MemoryInbox::new())),
        }
        match (self.seen, &self.journal) {
            (Some(s), _) => rt.seen(s),
            (None, Some(j)) => rt.seen(std::sync::Arc::new(events::FileSeen::beside(j))),
            (None, None) => rt.seen(std::sync::Arc::new(events::MemorySeen::new())),
        }
        if let Some(f) = self.beyond {
            rt.beyond(f);
        }
        rt.member = self.member;
        if let Some(f) = self.on_signal {
            rt.on_signal(f);
        }
        if let Some(j) = &self.journal {
            let dir = std::path::Path::new(j)
                .parent()
                .map(|d| d.to_path_buf())
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or_else(|| PathBuf::from("."));
            let (program, told) = (self.program, self.on_stopped.clone());
            rt.reacher(std::sync::Arc::new(move |ask| {
                let heard = others::reach(program, &dir, ask)?;
                if let (true, None, Some(told)) = (heard, &ask.tell, &told) {
                    told(&ask.run);
                }
                Ok(heard)
            }));
        }
        rt.origin = self.origin;
        rt.no_sleep = self.no_sleep;
        rt.skew_ms = self.skew_ms;
        rt.refused = refused.clone();
        if let Some(d) = self.debug.take() {
            rt.debugger(d);
        }
        // From its first line on, the journal says which version it is on, and
        // nobody clears that version away: one cleared before is kept again.
        if let Some(path) = self.journal.clone().filter(|_| self.keep_version) {
            let program = self.program;
            rt.begun = Some(Box::new(move || {
                versions::hold(program, &path);
                // What it was begun with is on its first line now.
                let _ = std::fs::remove_file(format!("{path}.launch"));
            }));
        }
        // Told to stop by whoever embeds the engine, or by a word left
        // beside the journal (`cancel`), from this process or another.
        let word = self.journal.clone();
        let halt = match &word {
            Some(path) => {
                let path = path.clone();
                self.halt.or(host::Halt::when(move || stop_word(&path)))
            }
            None => self.halt,
        };
        rt.halt_on(halt);
        if let Some(path) = &word {
            rt.brake_on(pause::Brake::of(path, &wf.name));
            rt.hears(path);
        }
        rt.journal.with(|j| j.leaves = true);
        let played = journal::lane(|| rt.launch(wf, inputs, context, role));
        let held = rt.journal.with(|j| j.broken.clone());
        let outcome = match (&held, played) {
            (None, Some(outcome)) => outcome,
            _ => Outcome::Waiting,
        };
        // The word has been heard, or came too late: either way it is spent.
        if let (Some(path), false) = (&word, matches!(outcome, Outcome::Waiting)) {
            let _ = std::fs::remove_file(stop_path(path));
        }
        // A run that was under way is left as it stands; whoever asked for
        // it to be picked up is told why it was not.
        if let (Some(why), Outcome::Waiting) = (&refused, &outcome) {
            return Err(why.clone());
        }
        let unchecked = match outcome {
            Outcome::Done(_) => rt.journal.with(|j| unchecked::of(&j.events)),
            _ => vec![],
        };
        let handlers_failed = rt.journal.with(|j| unchecked::handlers_failed(&j.events));
        let broke = match outcome {
            Outcome::Failed(_) => rt.journal.with(|j| {
                let e = j.of_kind("run.failed").next_back()?;
                failure::place(&e["data"])
            }),
            _ => None,
        };
        Ok(Run {
            outcome,
            broke,
            pending: rt.journal.pending(),
            resumed_from,
            unchecked,
            handlers_failed,
            held,
        })
    }
}

/// The questions a run is waiting on, read from its journal alone.
pub fn pending(journal: &str) -> Result<Vec<Value>, String> {
    Ok(Journal::existing(journal)?.pending())
}

/// Records a human's answer in the journal. The run picks it up when it is
/// next resumed. `answer` is one of the choices the question offered.
pub fn answer(
    journal: &str,
    id: &str,
    answer: &str,
    value: Option<Value>,
    role: &str,
) -> Result<(), String> {
    answer_as(journal, id, answer, value, role, None)
}

/// As `answer`, by a person with a name of their own (`who`): a policy that
/// separates duties tells people apart by it, and by the role without one.
pub fn answer_as(
    journal: &str,
    id: &str,
    answer: &str,
    value: Option<Value>,
    role: &str,
    who: Option<&str>,
) -> Result<(), String> {
    // Reading what is open and writing the answer are one gesture: two
    // people answering the same question at once are served in turn, and
    // the second is told the question is no longer open.
    let _turn = journal::take_turn(journal)?;
    let out = (|| {
        let mut j = Journal::existing_for_writing(journal)?;
        if j.events.is_empty() {
            return Err(format!("{journal}: no run in this journal"));
        }
        j.record_answer_as(id, answer, value, role, who)
    })();
    out
}

/// What a person does with an open question besides answering it: `claim`,
/// `pass` (`to` somebody), `release`, `note`.
pub fn hand(
    journal: &str,
    id: &str,
    what: &str,
    me: &people::Person,
    with: &people::Doing,
) -> Result<(), String> {
    let _turn = journal::take_turn(journal)?;
    let mut j = Journal::existing_for_writing(journal)?;
    if j.events.is_empty() {
        return Err(format!("{journal}: no run in this journal"));
    }
    if let ("pass", Some(to)) = (what, with.to) {
        let board = board::FileBoard(beside_run(journal).join("board.json"));
        away::not_there(&away::all(&board, crate::inbox::now_ms()), to)?;
    }
    j.record_hand(id, what, me, with)?;
    let open = j.pending();
    let asked = open.iter().find(|q| q["data"]["id"] == id);
    if asked.is_some_and(|q| q["data"]["context"]["counted"].is_u64()) {
        let board = board::FileBoard(beside_run(journal).join("board.json"));
        staff::moved(&board, asked, crate::inbox::now_ms());
    }
    Ok(())
}

/// The folder a run's journal stands in.
fn beside_run(journal: &str) -> std::path::PathBuf {
    let of = std::path::Path::new(journal).parent();
    of.filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf()
}

/// As `answer_as`, with the program at hand: what is provided is held to the
/// type the question wants, a record's fields and an enum's variants
/// included, and whoever gave something else is told so now. `answer_as`
/// knows the plain types only, and takes the rest: the run then asks again.
/// `program`: the run's, or a later version of it (its own is read from
/// beside the journal; where it was not kept, nothing more is held).
pub fn answer_to(
    program: &Program,
    journal: &str,
    id: &str,
    answer: &str,
    value: Option<Value>,
    role: &str,
    who: Option<&str>,
) -> Result<(), String> {
    let mut given = None;
    if let (true, Some(v)) = (answer == "provide", &value) {
        let on = versions::on_shared(program, journal)?;
        let own = on.as_deref().unwrap_or(program);
        let its = || versions::plan_of(&crate::journal::text(journal).ok()?);
        if on.is_some() || its().is_some_and(|p| p == own.plan) {
            let open = pending(journal)?;
            let asked = open.iter().find(|q| q["data"]["id"] == id);
            let asked = asked.map_or(&Value::Null, |q| &q["data"]);
            let context = &asked["context"];
            // What is left out of a draft is there already.
            let whole = journal::on_the_draft(asked, asked, Some(v))?;
            let all = whole.as_ref().unwrap_or(v);
            // (What is wrong with a plain value, `answer_as` says shorter.)
            let ty = endpoint::answer_type(&own.file, context);
            let ty = ty.filter(|_| journal::fits_question(context, all).is_ok());
            if let Some(ty) = ty {
                // An enum's shape by its name alone, a record as JSON text.
                given = expr::read_as(all, &ty, &own.file);
                if let Err(why) = expr::conform(given.as_ref().unwrap_or(all), &ty, &own.file) {
                    let wants = context["wants"].as_str().unwrap_or("");
                    return Err(format!("the question wants {wants}: {why}"));
                }
                // What they gave stays what they gave: the rest is laid
                // under it as the answer is recorded.
                if let (Some(all), true) = (&mut given, whole.is_some()) {
                    journal::only_given(all, v, &context["draft"], &context["in_parts"], "");
                }
            }
        }
    }
    answer_as(journal, id, answer, given.or(value), role, who)
}

/// Approves a queued call with some of its inputs changed (`edits`: each
/// input changed with its value, `null` to drop an optional one). The edits
/// are held here to the tool's contract and to the policy, so whoever gave
/// them is told what is wrong with them; the run holds the call to all of it
/// again before it makes it. `program`: the run's, or a later version of it
/// (its own is read from beside the journal).
pub fn answer_edited(
    program: &Program,
    journal: &str,
    id: &str,
    answer: &str,
    edits: &Value,
    role: &str,
    who: Option<&str>,
) -> Result<(), String> {
    let on = versions::on_shared(program, journal)?;
    let file = &on.as_deref().unwrap_or(program).file;
    let spelled = match whole::sets(file).is_empty() {
        true => None,
        false => whole::of_run(file, Journal::existing(journal)?.events.first()),
    };
    let file = spelled.as_ref().unwrap_or(file);
    // The settings the rules were given, kept beside the runs.
    let beside = std::path::Path::new(journal)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let stored = autonomy::stored(&board::FileBoard(beside.join("board.json")));
    let _turn = journal::take_turn(journal)?;
    let mut j = Journal::existing_for_writing(journal)?;
    if j.events.is_empty() {
        return Err(format!("{journal}: no run in this journal"));
    }
    runtime::queued::check_edits(file, &j, id, edits, role, &stored)?;
    j.record_answer_edited(id, answer, None, Some(edits), role, who)
}

/// Where the word to stop a run is left: beside its journal.
fn stop_path(journal: &str) -> String {
    format!("{journal}.stop")
}

/// The word left for a run, if one was: who, and why.
fn stop_word(journal: &str) -> Option<host::Stopped> {
    let text = std::fs::read_to_string(stop_path(journal)).ok()?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Some(host::Stopped::read(&v))
}

/// Tells a run to stop: `role` says so, and why. The word is left beside the
/// journal; whoever plays the run, in this process or another, sees it
/// before its next step, model turn or tool call, plays the `on cancel` of
/// every workflow that was under way, and writes `run.cancelled`. A run
/// nobody is playing (it waits on a person) is wound up the next time it is
/// played: the server does so at once, and so does `leash cancel`.
///
/// Who may: whoever began the run, whoever may run its workflow, whoever
/// decides in it. Telling a run that is already cancelled, or already told,
/// changes nothing and is no error; one that ended `done` or `failed` did
/// end, and that is an error. Returns the run's status, with `cancelling`
/// set while the word has not been heard yet.
pub fn cancel(program: &Program, journal: &str, role: &str, reason: &str) -> Result<Value, String> {
    let said = host::Stopped {
        by: role.to_string(),
        reason: reason.to_string(),
        next: None,
        from: None,
    };
    stop(program, journal, &said)
}

/// As [`cancel`], for a run that another goes on in the place of, from a
/// point of it (`leash fork --instead`): what it did since is put right by its
/// `undo`, what it did before stays, and neither `on cancel` nor `on finalize`
/// is played, for what it is about goes on. The new run is written once this
/// one has ended ([`travel::told`] says how far it got).
pub fn stop_for(program: &Program, journal: &str, said: &host::Stopped) -> Result<Value, String> {
    let s = stop(program, journal, said)?;
    let now = stop_word(journal).or(Journal::existing(journal)?.cancelled());
    match now.map(|w| w.next.map(|n| n.run)) == Some(said.next.as_ref().map(|n| n.run.clone())) {
        true => Ok(s),
        false => Err(format!(
            "{journal}: the run was told to stop already, and no other goes on in its place"
        )),
    }
}

fn stop(program: &Program, journal: &str, said: &host::Stopped) -> Result<Value, String> {
    let role = said.by.as_str();
    // The run's own version says who may stop it.
    let on = versions::on_shared(program, journal)?;
    let program = on.as_deref().unwrap_or(program);
    // One at a time with whoever answers a question of this run.
    let _turn = journal::take_turn(journal)?;
    let j = Journal::existing(journal)?;
    if let Some(first) = j.events.first() {
        if first["kind"] != "run.started" {
            return Err(format!("{journal}: not the journal of a run"));
        }
        let wf = program.workflow(first["data"]["workflow"].as_str())?;
        runtime::may_cancel(wf, role, first["data"]["by"].as_str().unwrap_or(""))?;
        if j.cancelled().is_some() {
            drop(j);
            return status(journal);
        }
        match j.ended() {
            Some(Ok(_)) => {
                return Err(match j.goes_on() {
                    Some(next) => format!(
                        "the run has already ended: done, and run `{next}` goes on in its place"
                    ),
                    None => "the run has already ended: done".into(),
                })
            }
            Some(Err(why)) => return Err(format!("the run has already ended: failed ({why})")),
            None => {}
        }
    }
    drop(j);
    // The first word stands: a second one does not rewrite who and why.
    let next = said.next.as_ref();
    let mut said = said.data();
    said["at"] = serde_json::json!(inbox::now_ms());
    if let Some(n) = next {
        n.write(&mut said);
    }
    // As in the journal: no key of this machine is written down.
    crate::redact::value(&mut said);
    match crate::private::create_new(stop_path(journal)) {
        Ok(mut f) => {
            use std::io::Write;
            let path = stop_path(journal);
            let written = f.write_all(said.to_string().as_bytes());
            let path = std::path::Path::new(&path);
            let written = written.and_then(|()| crate::durable::appended(&f, path));
            written.map_err(|e| {
                // Half a word is none: the next one would think it was left.
                let _ = std::fs::remove_file(stop_path(journal));
                format!("cannot leave the word to stop the run: {e}")
            })?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("cannot leave the word to stop the run: {e}")),
    }
    status(journal)
}

/// Pauses a run: whoever plays it lets the model turn or the tool call under
/// way finish, and does nothing after it until `resume`. A question it asks
/// may be answered meanwhile. Who may: whoever may stop it (see `cancel`).
/// Pausing one that is paused changes nothing: the first word stands. Returns
/// the run's status, with what holds it in `paused`.
pub fn pause_run(
    program: &Program,
    journal: &str,
    role: &str,
    reason: &str,
) -> Result<Value, String> {
    let (dir, id) = may_pause(program, journal, role)?;
    pause::pause(&dir, &pause::Of::Run(id), role, reason)?;
    status(journal)
}

/// Says something to the agents at work in a run: to those of the task `step`
/// (its name or its address), or to all of them. Each reads it before its next
/// turn, and before a result it is handing in is taken; whoever plays the run
/// tells it, in this process or another. It is no answer and no permission:
/// the task's checks and the policy hold as they did. `role` must be one that
/// decides in the workflow, or, where none is said to, one that runs it.
/// Returns the run's status: `told` has each word, and who read it.
pub fn tell(
    program: &Program,
    journal: &str,
    role: &str,
    who: Option<&str>,
    step: Option<&str>,
    text: &str,
) -> Result<Value, String> {
    let on = versions::on(program, journal)?;
    let program = on.as_ref().unwrap_or(program);
    let j = Journal::existing(journal)?;
    let first = j.events.first().ok_or("the run has not begun yet")?;
    if first["kind"] != "run.started" {
        return Err(format!("{journal}: not the journal of a run"));
    }
    runtime::may_tell(program.workflow(first["data"]["workflow"].as_str())?, role)?;
    if j.cancelled().is_some() || j.ended().is_some() {
        return Err(match j.goes_on() {
            Some(next) => {
                format!("the run has already ended, and run `{next}` goes on in its place")
            }
            None => "the run has already ended".into(),
        });
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("nothing was said: the text is empty".into());
    }
    let long = text.chars().count();
    if long > tell::MOST {
        return Err(format!(
            "{long} characters are too many for a word on the way: {} at most",
            tell::MOST
        ));
    }
    let to = tell::meant(&tell::at_work(&j.events), step)?;
    tell::say(journal, &to, role, who, text)?;
    status(journal)
}

/// Lets a paused run go on: played again, it does from where it stopped. One
/// that something else holds too (its workflow, the program) stays paused,
/// and `paused` in the status returned says by what.
pub fn resume_run(program: &Program, journal: &str, role: &str) -> Result<Value, String> {
    let (dir, id) = may_pause(program, journal, role)?;
    pause::resume(&dir, &pause::Of::Run(id), role)?;
    status(journal)
}

/// Whether `role` may pause or resume a workflow: whoever may stop it, or whom it
/// names (`access { pause: … }`).
fn may_hold(wf: &ast::Workflow, role: &str, began: &str) -> Result<(), String> {
    runtime::may_stop(wf, "pause", role, began)
}

/// The folder and the name of a run that `role` may pause.
fn may_pause(
    program: &Program,
    journal: &str,
    role: &str,
) -> Result<(std::path::PathBuf, String), String> {
    let on = versions::on(program, journal)?;
    let program = on.as_ref().unwrap_or(program);
    let j = Journal::existing(journal)?;
    if let Some(first) = j.events.first() {
        if first["kind"] != "run.started" {
            return Err(format!("{journal}: not the journal of a run"));
        }
        let wf = program.workflow(first["data"]["workflow"].as_str())?;
        may_hold(wf, role, first["data"]["by"].as_str().unwrap_or(""))?;
        if j.cancelled().is_some() || j.ended().is_some() {
            return Err("the run has already ended".into());
        }
    }
    let path = std::path::Path::new(journal);
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    };
    let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    Ok((dir, id.to_string()))
}

/// Pauses every run of a folder, or those of one workflow, and those that
/// begin meanwhile: they begin, and wait at their first step. `role` must be
/// one that may stop them. `false`: it was paused already.
pub fn pause_all(
    program: &Program,
    runs: &std::path::Path,
    workflow: Option<&str>,
    role: &str,
    reason: &str,
) -> Result<bool, String> {
    pause::pause(runs, &may_pause_all(program, workflow, role)?, role, reason)
}

/// Lets go of what `pause_all` paused. `false`: it was not paused.
pub fn resume_all(
    program: &Program,
    runs: &std::path::Path,
    workflow: Option<&str>,
    role: &str,
) -> Result<bool, String> {
    pause::resume(runs, &may_pause_all(program, workflow, role)?, role)
}

/// Whether `role` may pause this workflow, or all of them.
pub fn may_pause_all(
    program: &Program,
    workflow: Option<&str>,
    role: &str,
) -> Result<pause::Of, String> {
    match workflow {
        Some(name) => {
            let wf = program.workflow(Some(name))?;
            may_hold(wf, role, "")?;
            Ok(pause::Of::Workflow(wf.name.clone()))
        }
        None => {
            for wf in &program.file.workflows {
                may_hold(wf, role, "")?;
            }
            Ok(pause::Of::All)
        }
    }
}

/// Whether a run was told to stop and has not been wound up yet.
pub fn cancelling(journal: &str) -> bool {
    stop_word(journal).is_some()
}

/// Winds up a run that was told to stop and that nobody is playing (it
/// waited on a person, or its player died): the plan is walked once, nothing
/// new is done, each workflow that was under way plays its `on cancel`, and
/// `run.cancelled` is written. A run another process is playing is left to
/// it, and waited for a little. Returns the run's status.
///
/// A run begun on an earlier version of the program is walked on that
/// version, kept beside its journal, and plays its hooks. One whose version
/// was not kept (it began on a Leash that kept none) is marked `cancelled`
/// all the same, and its hooks, which only that version could play, are not
/// played.
pub fn wind_up(program: &Program, journal: &str) -> Result<Value, String> {
    wind_up_by(program, journal, |engine| engine)
}

/// As [`wind_up`], with the engine that plays it made ready by `with`: what its
/// `undo` and its hooks may need of whoever stops it ([`Engine::on_spawn`],
/// [`Engine::on_signal`]).
pub fn wind_up_by(
    program: &Program,
    journal: &str,
    with: impl for<'e> FnOnce(Engine<'e>) -> Engine<'e>,
) -> Result<Value, String> {
    // Wound up by the version it began on, so that its hooks play.
    let on = versions::on_shared(program, journal)?;
    let program = on.as_deref().unwrap_or(program);
    let now = status(journal)?;
    if now["cancelling"] != true {
        return Ok(now);
    }
    let first = Journal::existing(journal)?
        .events
        .first()
        .map(|e| e["data"].clone());
    let Some(first) = first else {
        // Accepted and never begun: there is nothing to wind up but the word.
        return Ok(now);
    };
    let none = serde_json::json!({});
    let played = with(Engine::live(program).journal(journal)).run(
        first["workflow"].as_str(),
        &none,
        &none,
        first["by"].as_str().unwrap_or(""),
    );
    match played {
        Ok(_) => status(journal),
        Err(m) if m.contains("being played by another process") => {
            // Its player hears the word before its next step.
            for _ in 0..100 {
                if status(journal)?["cancelling"] != true {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            status(journal)
        }
        Err(m) if m.contains("this run is on plan") => {
            let _turn = journal::take_turn(journal)?;
            let mut j = Journal::existing_for_writing(journal)?;
            if j.ended().is_none() {
                let mut said = stop_word(journal).unwrap_or_default().data();
                said["hooks"] = "not played: the program has changed since the run began".into();
                let name = first["workflow"].as_str().unwrap_or("");
                j.emit("1", name, "run.cancelled", 0, said);
                j.written()?;
                let run = first["id"].as_str().unwrap_or("");
                // Nor does anybody play it to its end: what it took from the
                // queues, and the locks it held, are let go of here.
                let board = board::FileBoard(beside_run(journal).join("board.json"));
                let over = keep::Op::Release {
                    run: run.to_string(),
                    why: "the run was cancelled with it open".into(),
                    idle: false,
                    to: stop_word(journal).and_then(|s| s.next).map(Box::new),
                };
                if !run.is_empty() && board.0.exists() {
                    board::kept(&board, "", &over, inbox::now_ms())?;
                }
                contained::over(
                    &program.file,
                    run,
                    &contained::used(&program.file, &j.events),
                );
            }
            drop(j);
            let _ = std::fs::remove_file(stop_path(journal));
            status(journal)
        }
        Err(m) => Err(m),
    }
}

/// The runs a run began with `spawn`, by their ids: each is a run of its
/// own, with a journal of its own beside this one, and is stopped on its own
/// unless whoever stops this one asks for them too.
pub fn spawned(journal: &str) -> Result<Vec<String>, String> {
    Ok(Journal::existing(journal)?
        .events
        .iter()
        .filter(|e| e["kind"] == "run.spawned")
        .filter_map(|e| e["data"]["child"].as_str().map(String::from))
        .collect())
}

/// When time does something to an open question: its limit passes, or the one
/// after which somebody else is asked. None when it never does, or has.
fn question_due(j: &Journal, ask: &Value) -> Option<u64> {
    let mut its = j.placed(ask["addr"].as_str().unwrap_or(""));
    people::next_change(ask, its.any(|(_, e)| e["kind"] == "ask.timeout"))
}

/// Where a run stands, from its journal alone: its state, every step reached
/// with its own state, the questions open, and the output or the reason.
pub fn status(journal: &str) -> Result<Value, String> {
    standing(&Journal::existing(journal)?, journal)
}

/// The same, with the values the run has so far, whole and as data: what it was
/// given (`inputs`), and what each step that ended gave (`value`).
pub fn status_with_values(journal: &str) -> Result<Value, String> {
    let j = Journal::existing(journal)?;
    let mut s = standing(&j, journal)?;
    let mut gave: std::collections::HashMap<&str, &Value> = Default::default();
    for e in &j.events {
        let of = match e["kind"].as_str().unwrap_or("") {
            "run.started" => {
                s["inputs"] = e["data"]["inputs"].clone();
                continue;
            }
            "task.done" | "call.done" => "output",
            "ask.answered" | "signal.received" | "follow.done" => "value",
            _ => continue,
        };
        if let Some(v) = e["data"].get(of) {
            gave.insert(e["addr"].as_str().unwrap_or(""), v);
        }
    }
    for step in s["steps"].as_array_mut().into_iter().flatten() {
        let at = step["addr"].as_str().unwrap_or("").to_string();
        if let (Some(v), true) = (gave.get(at.as_str()), step["state"] == "done") {
            step["value"] = (*v).clone();
        }
    }
    Ok(s)
}

/// The same, from the journal itself: `journal` is where it is kept, or
/// nothing for one that is held in memory.
pub(crate) fn standing(j: &Journal, journal: &str) -> Result<Value, String> {
    use serde_json::json;
    // A run accepted a moment ago has a journal and nothing in it yet.
    if j.events.is_empty() {
        let mut s = json!({"state": "starting", "events": 0, "steps": [], "pending": []});
        // It will stop before its first step: whoever paused it is told so.
        if let Some(by) = pause::holding(journal, "")? {
            s["paused"] = by;
        }
        return Ok(s);
    }
    if j.events[0]["kind"] != "run.started" {
        return Err(format!("{journal}: not the journal of a run"));
    }
    let plan = j.plan_now();
    let mut order: Vec<String> = vec![];
    let mut state: std::collections::HashMap<String, (&str, String)> = Default::default();
    let mut failed_with: std::collections::HashMap<String, Value> = Default::default();
    let mut run_failure = Value::Null;
    let (mut run, mut output, mut reason) = ("running", Value::Null, Value::Null);
    // Held back by the host (a locked tool that changed) and not picked up
    // since: anything the run does afterwards means it is no longer held.
    let mut held = Value::Null;
    // Stopped at a pause, and not played since.
    let mut parked = Value::Null;
    let mut cancelled = Value::Null;
    // What a run that ended took as it was handed in.
    let mut unchecked = Value::Null;
    let mut times: std::collections::HashMap<String, (u64, Option<u64>)> = Default::default();
    // The `call` steps, which say that they ended and not that they began:
    // what they ask of a tool does.
    let mut asked: std::collections::HashSet<String> = Default::default();
    // The steps held back before another try: which one it will be, and when.
    let mut next_try: std::collections::HashMap<String, Value> = Default::default();
    for ev in &j.events {
        let p = ev["path"].as_str().unwrap_or("").to_string();
        // A `call` says that it failed before the hold that follows: it is
        // the hold that says it will be tried again.
        if ev["kind"] == "wait.started" && ev["data"]["why"] == "retry" {
            let at = ev["addr"].as_str().unwrap_or("");
            if let Some((step, nth)) = at.rsplit_once("#retry") {
                if let Some(s) = state.get_mut(step) {
                    s.0 = "retrying";
                    if let Some(t) = times.get_mut(step) {
                        t.1 = None;
                    }
                    let nth: u64 = nth.parse().unwrap_or(0);
                    next_try.insert(
                        step.to_string(),
                        json!({"attempt": nth + 1, "at": ev["data"]["until"]}),
                    );
                }
            }
        }
        match ev["kind"].as_str().unwrap_or("") {
            "run.held" if ev["data"]["released"] == true => held = Value::Null,
            "run.held" => held = ev["data"]["reason"].clone(),
            "notify.sent" => {}
            _ => held = Value::Null,
        }
        match ev["kind"].as_str().unwrap_or("") {
            "run.paused" => parked = ev["data"].clone(),
            // Its people may answer while it stands still, and what they said
            // is taken in: it goes on once it says so.
            "run.resumed" => parked = Value::Null,
            _ => {}
        }
        let s = match ev["kind"].as_str().unwrap_or("") {
            "run.done" => {
                run = "done";
                output = ev["data"]["output"].clone();
                unchecked = ev["data"]["unchecked"].clone();
                continue;
            }
            "run.failed" => {
                run = "failed";
                reason = ev["data"]["reason"].clone();
                run_failure = failure::said(&ev["data"]);
                continue;
            }
            "run.cancelled" => {
                run = "cancelled";
                reason = ev["data"]["reason"].clone();
                cancelled = json!({"by": ev["data"]["by"], "reason": ev["data"]["reason"]});
                if ev["data"]["from"].is_string() {
                    cancelled["from"] = ev["data"]["from"].clone();
                }
                continue;
            }
            "workflow.cancelled" => "cancelled",
            "workflow.started" | "task.started" | "task.handed" | "ask.answered" => "running",
            "task.attempt_failed" => "retrying",
            "workflow.done" | "task.done" | "ask.done" => "done",
            "workflow.failed" | "task.failed" | "ask.rejected" => "failed",
            "ask.waiting" | "signal.waiting" | "until.waiting" => "waiting",
            // A workflow it started as a tool waits on a person: so does
            // the task, until the answer is in and it goes on.
            "workflow.waiting" => "waiting",
            "task.attempt_resumed" => "running",
            "signal.received" | "signal.timeout" | "until.held" | "until.timeout"
            | "follow.done" | "watch.done" => "done",
            "call.done" => "done",
            "call.failed" => "failed",
            "tool.called" => {
                let at = ev["addr"].as_str().unwrap_or("");
                if state.contains_key(at) && !asked.contains(at) {
                    continue;
                }
                asked.insert(at.to_string());
                "running"
            }
            _ => continue,
        };
        // By address: two steps can share a name (the same workflow run
        // twice), never an address.
        let addr = ev["addr"].as_str().unwrap_or("").to_string();
        // The last failure of a step, with its kind (SPEC section 7).
        if matches!(s, "retrying" | "failed") {
            failed_with.insert(addr.clone(), failure::said(&ev["data"]));
        }
        if !state.contains_key(&addr) {
            order.push(addr.clone());
        }
        // When it began, and when it last ended: a step that goes on again
        // (an answer came) has not ended.
        if let Some(ts) = ev["ts"].as_u64() {
            let t = times.entry(addr.clone()).or_insert((ts, None));
            t.1 = matches!(s, "done" | "failed" | "cancelled").then_some(ts);
        }
        state.insert(addr, (s, p));
    }
    // What the end of a run found under way (a tool called to undo a step, a
    // call that was cut short) is no step that still runs.
    if matches!(run, "done" | "failed" | "cancelled") {
        order.retain(|a| !(asked.contains(a) && state.get(a).is_some_and(|s| s.0 == "running")));
    }
    let open = j.pending();
    let pending: Vec<Value> = open.iter().map(|e| e["data"].clone()).collect();
    // What each step did, by address: its attempts, the model that worked
    // and what it took, its checks and what it handed in.
    let mut more = played(&j.events);
    let mut busy = busy(&j.events);
    for e in &open {
        if let Some(a) = e["addr"].as_str() {
            let m = more.entry(a.to_string()).or_insert_with(|| json!({}));
            match m["asks"].as_array_mut() {
                Some(asks) => asks.push(e["data"].clone()),
                None => m["asks"] = json!([e["data"]]),
            }
        }
    }
    // Which branch each `if` took, where it was decided.
    let branches: Vec<Value> = j
        .events
        .iter()
        .filter(|e| e["kind"] == "branch.taken")
        .map(|e| json!({"addr": e["addr"], "seq": e["data"]["seq"], "taken": e["data"]["taken"]}))
        .collect();
    // What the losers of a race were waiting for wakes nobody.
    let behind = race::Behind::of(&j.events);
    // Where something ended, by what is said of its end: a run that went on
    // for a thousand rounds is read once, not once a round.
    let over = |kind: &str| -> std::collections::HashSet<&str> {
        let ends = j.events.iter().filter(|d| d["kind"] == kind);
        ends.filter_map(|d| d["addr"].as_str()).collect()
    };
    let waited = over("wait.done");
    let followed = over("follow.done");
    // Held until a limit has room (`else wait`): under which, until when.
    let waits_room: Vec<Value> = match run {
        "done" | "failed" | "cancelled" => vec![],
        _ => j
            .of_kind("wait.started")
            .filter(|e| e["data"]["limit"].is_string() && !behind.holds(e))
            .filter(|e| !waited.contains(e["addr"].as_str().unwrap_or("")))
            .map(|e| json!({"limit": e["data"]["limit"], "until": e["data"]["until"]}))
            .collect(),
    };
    // A long `wait` parks the run on the journal: it waits for a moment, not
    // for a person. The earliest such moment still ahead is when it goes on.
    let wakes_at = j
        .events
        .iter()
        .filter(|e| e["kind"] == "wait.started" && e["data"]["parked"] == true)
        .filter(|e| !behind.holds(e))
        .filter(|e| !waited.contains(e["addr"].as_str().unwrap_or("")))
        .filter_map(|e| e["data"]["until"].as_u64())
        .min();
    // A wait for a signal ends at the signal or at its time, whichever comes
    // first: the time is when it is looked at again if nothing came.
    let waits_for = inbox::open_waits(&j.events);
    let wakes_at = wakes_at
        .into_iter()
        .chain(waits_for.iter().filter_map(|w| w["until"].as_u64()))
        .min();
    // So does one until a condition holds.
    let waits_until = until::open_waits(&j.events);
    let wakes_at = wakes_at
        .into_iter()
        .chain(waits_until.iter().filter_map(|w| w["until"].as_u64()))
        .min();
    // So does a wait for a lock; the run goes on before that, when the lock
    // is let go of.
    let waits_lock = lock::open_waits(&j.events);
    let wakes_at = wakes_at
        .into_iter()
        .chain(waits_lock.iter().filter_map(|w| w["until"].as_u64()))
        .min();
    // And a question with a limit is looked at when it passes.
    let wakes_at = wakes_at
        .into_iter()
        .chain(open.iter().filter_map(|e| question_due(j, e)))
        .min();
    if run == "running" && (!pending.is_empty() || wakes_at.is_some()) {
        run = "waiting";
    }
    // What the run is following: each `follow` begun and not yet over.
    let ended_now = matches!(run, "done" | "failed" | "cancelled");
    let follows: Vec<Value> = if ended_now {
        vec![]
    } else {
        j.events
            .iter()
            .filter(|e| e["kind"] == "follow.started" && !behind.holds(e))
            .filter(|e| !followed.contains(e["addr"].as_str().unwrap_or("")))
            .map(|e| {
                let looks = j
                    .events
                    .iter()
                    .filter(|d| d["kind"] == "follow.looked" && d["path"] == e["path"])
                    .count();
                let next = waits_for.iter().find(|w| w["addr"] == e["addr"]);
                json!({
                    "step": e["path"], "addr": e["addr"], "tool": e["data"]["tool"],
                    "every": e["data"]["every"], "until": e["data"]["until"],
                    "deadline": e["data"]["deadline"], "wake": e["data"]["wake"],
                    "looks": looks, "next_look": next.map(|w| w["until"].clone()),
                })
            })
            .collect()
    };
    if !held.is_null() && run != "done" && run != "failed" && run != "cancelled" {
        run = "held";
        reason = held;
    }
    // What holds it now: lifted, a run that stands still at a pause is only
    // waiting to be played again.
    let paused = if matches!(run, "done" | "failed" | "cancelled") {
        None
    } else {
        pause::holding(
            journal,
            j.events[0]["data"]["workflow"].as_str().unwrap_or(""),
        )?
    };
    if !parked.is_null() && matches!(run, "running" | "waiting") {
        run = "paused";
        reason = parked["reason"].clone();
    }
    // Told to stop, and whoever plays it has not got there yet.
    let ended = matches!(run, "done" | "failed" | "cancelled");
    let cancelling = !ended && stop_word(journal).is_some();
    // Nothing of a run that was stopped is still under way or waiting, nor of
    // a way that lost its race; and one that has ended waits for nothing.
    let rests = |s: &'static str, addr: &str| match s {
        "running" | "waiting" | "retrying" if run == "cancelled" || behind.has(addr) => "cancelled",
        "waiting" if ended => "cancelled",
        s => s,
    };
    // The workflows agents started as tools: each one's line says so, by
    // whom, and whether it waits on a person.
    let calls = offered::calls(&j.events);
    let mut call_of = std::collections::HashMap::new();
    for c in &calls {
        call_of.entry(c.child.as_str()).or_insert(c);
    }
    let mut reused: std::collections::HashMap<&str, &Value> = Default::default();
    for e in j.events.iter().filter(|e| e["kind"] == "task.reused") {
        reused.entry(e["addr"].as_str().unwrap_or("")).or_insert(e);
    }
    let steps: Vec<Value> = order
        .iter()
        .map(|a| {
            let call = call_of.get(a.as_str()).copied();
            let now = match call.map(|c| c.state.as_str()) {
                Some("waiting") if state[a].0 == "running" => "waiting",
                _ => state[a].0,
            };
            let mut step = json!({"addr": a, "path": state[a].1, "state": rests(now, a)});
            if let Some((began, ended)) = times.get(a) {
                step["started_at"] = json!(began);
                if let Some(ended) = ended {
                    step["ended_at"] = json!(ended);
                }
            }
            if let (Some(f), "retrying" | "failed") = (failed_with.get(a), state[a].0) {
                step["failure"] = f.clone();
            }
            if let (Some(n), "retrying") = (next_try.get(a), rests(now, a)) {
                step["next_try"] = n.clone();
            }
            // What it has asked and not been answered yet.
            if let (Some(b), "running") = (busy.remove(a), rests(now, a)) {
                step["busy"] = b;
            }
            // Its result is one an earlier run had: which.
            if let Some(e) = reused.get(a.as_str()) {
                step["reused"] = json!({"run": e["data"]["run"], "at": e["data"]["at"]});
            }
            if let Some(c) = call {
                step["call"] = json!({"workflow": c.workflow, "key": c.key, "task": c.task,
                                      "task_addr": c.task_addr, "agent": c.agent, "tool": c.tool,
                                      "made": c.made});
            }
            if let Some(Value::Object(m)) = more.remove(a) {
                for (k, v) in m {
                    step[k] = v;
                }
            }
            step
        })
        .collect();
    let calls: Vec<Value> = calls.iter().map(|c| c.json()).collect();
    let queued = queued_of(journal, &j.events);
    // What the run has cost so far, counted from its own record.
    let sum = |kind: &str, field: &str| -> u64 {
        j.events
            .iter()
            .filter(|e| e["kind"] == kind)
            .map(|e| e["data"][field].as_u64().unwrap_or(0))
            .sum()
    };
    let count = |kind: &str| j.events.iter().filter(|e| e["kind"] == kind).count();
    // Money, per currency, for the agents that have a price.
    let mut money: std::collections::BTreeMap<String, i64> = Default::default();
    for e in j.events.iter().filter(|e| e["kind"] == "agent.turn") {
        if let (Some(c), Some(m)) = (
            e["data"]["money"]["currency"].as_str(),
            e["data"]["money"]["micros"].as_i64(),
        ) {
            *money.entry(c.to_string()).or_default() += m;
        }
    }
    let money: serde_json::Map<String, Value> = money
        .into_iter()
        .map(|(c, micros)| {
            (
                c,
                json!(format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000)),
            )
        })
        .collect();
    let failures = {
        let mut by: std::collections::BTreeMap<String, usize> = Default::default();
        for e in j
            .events
            .iter()
            .filter(|e| e["kind"] == "task.attempt_failed")
        {
            *by.entry(e["data"]["kind"].as_str().unwrap_or("other").to_string())
                .or_default() += 1;
        }
        json!(by)
    };
    let cost = json!({
        "money": money,
        // Those that were asked: a turn read back when a step is played again
        // was counted when it was had.
        "model_turns": j
            .events
            .iter()
            .filter(|e| e["kind"] == "agent.turn" && e["data"]["replayed"] != true)
            .count(),
        "input_tokens": sum("agent.turn", "input_tokens"),
        "output_tokens": sum("agent.turn", "output_tokens"),
        "cache_read": sum("agent.turn", "cache_read"),
        "cache_write": sum("agent.turn", "cache_write"),
        // Calls, not sendings: a call the engine asked again is one.
        "tool_calls": j
            .events
            .iter()
            .filter(|e| e["kind"] == "tool.called" && e["data"]["again"] != true)
            .filter(|e| e["data"]["replayed"] != true)
            .count(),
        "attempts_refused": count("task.attempt_failed"),
        // The same, by the kind of failure (SPEC section 7).
        "failures": failures,
        // Tools given up on for this run: not connected, not called again.
        "tools_broken": j.events.iter()
            .filter(|e| e["kind"] == "tool.broken")
            .map(|e| e["data"]["tool"].clone())
            .collect::<Vec<_>>(),
        "busy_ms": sum("agent.turn", "ms") + sum("tool.returned", "ms"),
        // The time the models took, and so how fast they wrote: tokens a
        // second over the turns that were really asked (a turn played again
        // from the journal took none).
        "model_ms": sum("agent.turn", "ms"),
    });
    // The tasks an agent is at: those a person can say something to.
    let at_work: Vec<Value> = tell::at_work(&j.events)
        .into_iter()
        .map(|(addr, path)| json!({"addr": addr, "path": path, "step": tell::name(&path)}))
        .collect();
    // When it began and, once it ended, when: the first event's time and the last one's, in
    // milliseconds, for a host that shows the runs beside its own (nooticr-server's runs page).
    let started_at = j.events[0]["ts"].clone();
    let ended_at = if matches!(run, "done" | "failed" | "cancelled") {
        j.events
            .last()
            .map(|e| e["ts"].clone())
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let mut shown = json!({
        "plan": plan, "kept": versions::is_kept(journal, &plan),
        "state": run, "events": j.events.len(), "cost": cost,
        "started_at": started_at, "ended_at": ended_at,
        "workflow": j.events[0]["data"]["workflow"], "steps": steps,
        "origin": j.events[0]["data"]["origin"],
        // Lines of the file that are not events: none, or what a crash cut.
        "unread_lines": j.unread,
        "pending": pending, "wakes_at": wakes_at, "waits_for": waits_for, "waits_lock": waits_lock, "waits_until": waits_until, "waits_room": waits_room,
        "follows": follows, "output": output, "reason": reason,
        "cancelled": cancelled, "cancelling": cancelling, "paused": paused,
        "at_work": at_work, "told": tell::shown(journal, &j.events),
        "unchecked": unchecked, "calls": calls, "branches": branches,
        "queued": queued,
    });
    if run == "failed" {
        shown["failure"] = run_failure;
    }
    // Which agent each `trial` gave it.
    let trials = j.events[0]["data"]["trials"].as_object();
    for (trial, took) in trials.into_iter().flatten() {
        shown["trials"][trial] = took["agent"].clone();
    }
    if let Some(next) = j.goes_on() {
        shown["goes_on"] = json!(next);
    }
    if let Some(v) = others::shown(&j.events) {
        shown["shown"] = v;
    }
    // The data of its case (`notes claim per run`), as it stands.
    let case = until::case(&j.events, None);
    for (set, notes) in case.as_object().into_iter().flatten() {
        for (name, n) in notes.as_object().into_iter().flatten() {
            shown["notes"][set][name] = n["value"].clone();
        }
    }
    // Of a workflow that is `one per` something: which.
    let of = &j.events[0]["data"]["of"];
    if !of.is_null() {
        shown["of"] = of.clone();
    }
    // What the program and the workflow said of themselves as it began.
    let marks = &j.events[0]["data"]["marks"];
    if !marks.is_null() {
        shown["marks"] = marks.clone();
    }
    Ok(shown)
}

/// The calls a run queued for a person's approval (`queued` in the policy):
/// each with the run it was handed to and where that run stands, read from
/// its journal beside this one: `waiting`, or what was decided (`made`,
/// `refused`, `skipped`, `failed`); `unknown` when its journal is not here.
pub fn queued_of(journal: &str, events: &[Value]) -> Vec<Value> {
    use serde_json::json;
    let dir = std::path::Path::new(journal)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let mut out: Vec<Value> = vec![];
    for e in events.iter().filter(|e| e["kind"] == "approval.queued") {
        let d = &e["data"];
        let child = d["child"].as_str().unwrap_or("");
        if out.iter().any(|q| q["child"] == child) {
            continue;
        }
        // What its approver changed before letting it through, by input.
        let mut edited = Value::Null;
        let state = match Journal::existing(&dir.join(format!("{child}.jsonl")).to_string_lossy()) {
            Ok(cj) => {
                edited = cj
                    .events
                    .iter()
                    .find(|e| e["kind"] == "approval.edited" && e["data"]["ok"] == true)
                    .map(|e| {
                        json!({"by": e["data"]["by"], "who": e["data"]["who"],
                        "changed": e["data"]["changed"], "args": e["data"]["args"]})
                    })
                    .unwrap_or(Value::Null);
                let decided = cj
                    .events
                    .iter()
                    .find(|e| e["kind"] == "approval.decided")
                    .and_then(|e| e["data"]["decision"].as_str().map(String::from));
                match decided {
                    Some(dd) => dd,
                    None if cj.events.iter().any(|e| e["kind"] == "run.cancelled") => {
                        "cancelled".to_string()
                    }
                    None => "waiting".to_string(),
                }
            }
            Err(_) => "unknown".to_string(),
        };
        let mut q = json!({"child": child, "tool": d["tool"], "args": d["args"], "roles": d["roles"],
            "task": d["task"], "collapsed": d["collapsed"] == true, "state": state});
        if !edited.is_null() {
            q["edited"] = edited;
        }
        out.push(q);
    }
    out
}

/// The plan of a run's workflow, each step with what the run did there
/// (`plan::played`): what `leash status --format json` gives as `graph`
/// when it knows the run's program. `program` is the version the run is on.
pub fn status_graph(journal: &str, status: &Value, program: &Program) -> Result<Value, String> {
    let j = Journal::existing(journal)?;
    let name = status["workflow"].as_str();
    let wf = program.workflow(name)?;
    let mut tree = plan::tree(&program.file, wf).json(&program.files);
    plan::played(&mut tree, status, &j.events);
    // As `leash plan --format json` gives a workflow: what it holds are its steps.
    if let Some(m) = tree.as_object_mut() {
        let steps = m.remove("children").unwrap_or_default();
        m.insert("steps".into(), steps);
    }
    Ok(tree)
}

/// The most of a step's output `leash status` shows, in characters.
const OUTPUT_SHOWN: usize = 500;

/// What each step has asked and waits to be answered: the model whose turn it
/// is, or the tool it called; and since when.
fn busy(events: &[Value]) -> std::collections::HashMap<String, Value> {
    use serde_json::json;
    let mut now: std::collections::HashMap<String, Value> = Default::default();
    for e in events {
        let Some(addr) = e["addr"].as_str() else {
            continue;
        };
        let d = &e["data"];
        let what = match e["kind"].as_str().unwrap_or("") {
            "turn.asked" => {
                let mut b = json!({"model": journal::asked_model(d), "agent": d["agent"], "since": e["ts"]});
                if d["turn"].is_u64() {
                    b["turn"] = d["turn"].clone();
                }
                b
            }
            "tool.called" => json!({"tool": d["tool"], "since": e["ts"]}),
            k if ["agent.", "turn.", "tool.", "task.", "call.", "file."]
                .iter()
                .any(|its| k.starts_with(its)) =>
            {
                now.remove(addr);
                continue;
            }
            _ => continue,
        };
        now.insert(addr.to_string(), what);
    }
    now
}

/// What each step of a run did, by its address, from the journal: how many
/// attempts, the agent and model that worked and what they took (turns,
/// tokens, milliseconds), each check with its verdict, and what the step
/// handed in, cut to `OUTPUT_SHOWN` characters. A step that did none of
/// these has no entry.
fn played(events: &[Value]) -> std::collections::HashMap<String, Value> {
    use serde_json::json;
    let mut by: std::collections::HashMap<String, Value> = Default::default();
    for e in events {
        let Some(addr) = e["addr"].as_str() else {
            continue;
        };
        let d = &e["data"];
        let kind = e["kind"].as_str().unwrap_or("");
        if !matches!(
            kind,
            "task.started"
                | "workflow.started"
                | "task.attempt_failed"
                | "task.handed"
                | "agent.turn"
                | "tool.returned"
                | "ensure.passed"
                | "ensure.failed"
                | "should.unmet"
                | "task.done"
                | "workflow.done"
                | "ask.answered"
                | "call.done"
                | "signal.received"
        ) {
            continue;
        }
        // Of a workflow, only what people call it.
        if kind == "workflow.started" && !d["label"].is_string() {
            continue;
        }
        let m = by.entry(addr.to_string()).or_insert_with(|| json!({}));
        let add = |m: &mut Value, k: &str, n: u64| {
            m[k] = json!(m[k].as_u64().unwrap_or(0) + n);
        };
        match kind {
            "workflow.started" => m["label"] = d["label"].clone(),
            // To whom it went, each time: those are no tries of it.
            "task.handed" => {
                let mut r = json!({"from": d["from"], "to": d["to"], "why": d["why"]});
                for k in ["person", "who", "back", "ends", "passes", "unanswered"] {
                    if !d[k].is_null() {
                        r[k] = d[k].clone();
                    }
                }
                match m["handed"].as_array_mut() {
                    Some(all) => all.push(r),
                    None => m["handed"] = json!([r]),
                }
            }
            "task.started" => {
                let all = m["handed"].as_array().into_iter().flatten();
                let went = all.filter(|h| h["person"] != true).count() as u64;
                let n = d["attempt"]
                    .as_u64()
                    .unwrap_or(1)
                    .saturating_sub(went)
                    .max(m["attempts"].as_u64().unwrap_or(0));
                m["attempts"] = json!(n);
                for k in ["agent", "model", "label"] {
                    if d[k].is_string() {
                        m[k] = d[k].clone();
                    }
                }
            }
            "task.attempt_failed" => {
                let all = m["handed"].as_array().into_iter().flatten();
                let went = all.filter(|h| h["person"] != true).count() as u64;
                let n = d["attempt"]
                    .as_u64()
                    .unwrap_or(1)
                    .saturating_sub(went)
                    .max(m["attempts"].as_u64().unwrap_or(0));
                m["attempts"] = json!(n);
            }
            "agent.turn" => {
                add(m, "turns", u64::from(d["replayed"] != true));
                add(m, "input_tokens", d["input_tokens"].as_u64().unwrap_or(0));
                add(m, "output_tokens", d["output_tokens"].as_u64().unwrap_or(0));
                add(m, "ms", d["ms"].as_u64().unwrap_or(0));
            }
            "tool.returned" => add(m, "ms", d["ms"].as_u64().unwrap_or(0)),
            // Kept though it was not met: listed by itself, for the step is done.
            "should.unmet" => {
                let r = json!({"should": d["should"], "why": d["why"]});
                match m["unmet"].as_array_mut() {
                    Some(all) => all.push(r),
                    None => m["unmet"] = json!([r]),
                }
            }
            "ensure.passed" | "ensure.failed" => {
                let mut r = json!({"ensure": d["ensure"], "passed": kind == "ensure.passed"});
                if let Some(why) = d["why"].as_str().filter(|w| !w.is_empty()) {
                    r["why"] = json!(why);
                }
                if let Some(n) = m["attempts"].as_u64() {
                    r["attempt"] = json!(n);
                }
                match m["ensures"].as_array_mut() {
                    Some(all) => all.push(r),
                    None => m["ensures"] = json!([r]),
                }
            }
            _ => {
                let out = if kind == "ask.answered" {
                    d.get("answer").or(d.get("choice")).or(d.get("value"))
                } else {
                    d.get("output").or(d.get("value"))
                };
                if let Some(v) = out.filter(|v| !v.is_null()) {
                    m["output"] = json!(expr::short(v, OUTPUT_SHOWN));
                }
            }
        }
    }
    by
}

/// The program a file belongs to: the nearest folder above it that holds a
/// `main.leash`, or the file alone, which is then a program of its own. A
/// `workspace.leash` is the workspace of its folder. (A folder of the
/// workspace that is no member's holds no program: a file there is read
/// alone.)
pub fn program_of(file: &Path) -> PathBuf {
    if file.file_name().is_some_and(|n| n == workspace::FILE) {
        if let Some(d) = file.parent() {
            return if d.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                d.to_path_buf()
            };
        }
    }
    // `../other/bad.leash`: what is above `..` is not this folder.
    let up = file
        .components()
        .any(|c| c == std::path::Component::ParentDir);
    let whole = up.then(|| file.real().ok()).flatten();
    let mut dir = whole.as_deref().unwrap_or(file).parent();
    while let Some(d) = dir {
        if d.join("main.leash").is_file() {
            return if d.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                d.to_path_buf()
            };
        }
        dir = d.parent();
    }
    file.to_path_buf()
}

/// An error with the line it points at shown under it.
pub fn with_source(err: &str) -> String {
    // (The first `:` of `C:\work\main.leash:3: …` is of the drive.)
    let drive = match err.as_bytes() {
        [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic() => 2,
        _ => 0,
    };
    let place = err[drive..].split_once(':').and_then(|(file, rest)| {
        let line = rest.split(':').next()?.trim().parse::<usize>().ok()?;
        Some((&err[..drive + file.len()], line))
    });
    let Some((file, line)) = place else {
        return err.to_string();
    };
    match std::fs::read_to_string(file)
        .ok()
        .and_then(|t| t.lines().nth(line.saturating_sub(1)).map(String::from))
    {
        Some(text) if !text.trim().is_empty() => {
            format!("{err}\n    {line:>4} | {}", text.trim_end())
        }
        _ => err.to_string(),
    }
}

/// Where each variable set from a file came from, for `leash doctor`.
static FROM_FILE: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Names a file given on the command line has spoken for, even to say "empty".
static DECIDED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Reads `NAME=value` lines into the process's environment. With `replace`
/// off, a variable the machine already has is left alone: the machine wins
/// over the file. Returns the names it set.
pub fn load_env(file: &str, replace: bool) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    // Some editors put an invisible mark at the very start of a file.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
    let mut set = vec![];
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            return Err(format!("{file}:{}: expected NAME=value", n + 1));
        };
        let name = name.trim();
        if value.contains('\0') {
            return Err(format!(
                "{file}:{}: a value cannot hold a NUL character",
                n + 1
            ));
        }
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(format!("{file}:{}: `{name}` is not a variable name", n + 1));
        }
        let value = value.trim();
        let value = match value.chars().next() {
            // Quoted: what is between the quotes, whatever follows them.
            Some(q @ ('"' | '\'')) => match value[1..].find(q) {
                Some(end) => &value[1..1 + end],
                None => return Err(format!("{file}:{}: a quote is never closed", n + 1)),
            },
            // Unquoted: a ` #` starts a comment.
            _ => value.split(" #").next().unwrap_or("").trim_end(),
        };
        // The machine wins over a `.env`, and a file named on the command
        // line wins over both, including when it says a key is empty.
        let decided = DECIDED.lock().unwrap().iter().any(|d| d == name);
        if !replace && (decided || std::env::var(name).is_ok_and(|v| !v.is_empty())) {
            continue;
        }
        if replace {
            DECIDED.lock().unwrap().push(name.to_string());
        }
        std::env::set_var(name, value);
        FROM_FILE
            .lock()
            .unwrap()
            .push((name.to_string(), file.to_string()));
        set.push(name.to_string());
    }
    Ok(set)
}

/// Loads the `.env` beside a program, if there is one. Returns its path.
pub fn load_dotenv(program: &str) -> Result<Option<String>, String> {
    let p = Path::new(program);
    let dir = if p.is_dir() {
        p
    } else {
        p.parent().unwrap_or(Path::new("."))
    };
    let file = dir.join(".env");
    if !file.is_file() {
        return Ok(None);
    }
    let shown = file.to_string_lossy().to_string();
    // Keys written where every account of the machine can read them.
    if private::readable_by_others(&file) {
        eprintln!(
            "leash: {shown} can be read by the other accounts of this machine, and what keys it holds with it: `chmod 600 {shown}`"
        );
    }
    load_env(&shown, false)?;
    Ok(Some(shown))
}

/// What a program needs from the machine it runs on.
pub struct Need {
    /// `agent redacteur`, `tools web`...
    pub what: String,
    pub var: String,
    pub set: bool,
    /// The file the value came from, when it was not the machine's own.
    pub from: Option<String>,
    /// Whether the program cannot work without it.
    pub required: bool,
}

/// The variables its workflows read as values, or seal and sign with: which
/// workflow, the name, and whether nothing stands in for it.
fn settings(f: &ast::File) -> Vec<(String, String, bool)> {
    fn walk(w: &str, steps: &[ast::Step], out: &mut Vec<(String, String, bool)>) {
        for s in steps {
            if let ast::Step::Made(u) = s {
                if let (ast::Making::Setting, Some(ast::Expr::Lit(v))) = (u.what, u.args.first()) {
                    let var = v.as_str().unwrap_or_default().to_string();
                    out.push((w.to_string(), var, u.args.len() == 1));
                }
                for k in &u.keys {
                    out.push((w.to_string(), k.var.clone(), !k.per_tenant));
                }
            }
            if let ast::Step::Workflow(inner) = s {
                walk(w, &inner.body.steps, out);
            }
            for b in s.blocks() {
                walk(w, b, out);
            }
        }
    }
    let mut out = vec![];
    for w in &f.workflows {
        walk(&w.name, &w.body.steps, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

/// What an agent's requests are made with: each variable, what it holds, and
/// whether nothing can be asked of the agent without it.
fn agent_needs(a: &ast::AgentDecl) -> Vec<(String, String, bool)> {
    // A model on this very machine may well ask for no key at all.
    // Where it is may be a variable's to say: until that is set,
    // only the address is known to be missing.
    let here = |u: &str| u.contains("://127.0.0.1") || u.contains("://localhost");
    let local = match &a.url_var {
        Some(var) => std::env::var(var).map_or(true, |u| u.is_empty() || here(&u)),
        None => a.url.as_deref().is_some_and(here),
    };
    let mut out = vec![];
    if let Some(var) = a.key_var() {
        let required = a.key.is_some() || !local;
        out.push((format!("agent {}", a.name), var.to_string(), required));
    }
    // Each tenant's own is asked for when it is needed.
    if let Some(e) = &a.door {
        let own = e.signs_in_with().filter(|k| !k.var.is_empty());
        for k in own {
            let must = !k.per_tenant && !e.may_lack(&k.var);
            out.push((format!("agent {}", a.name), k.var.clone(), must));
        }
        for var in e.oauth.iter().flat_map(|o| o.shared_vars()) {
            out.push((format!("agent {} (its sign-in)", a.name), var.clone(), true));
        }
    }
    // The model, and where the agent is, kept in variables.
    if let Some(var) = &a.model_var {
        out.push((format!("agent {} (its model)", a.name), var.clone(), true));
    }
    if let Some(var) = &a.url_var {
        out.push((format!("agent {} (its address)", a.name), var.clone(), true));
    }
    for h in &a.headers {
        if let Some(var) = &h.var {
            let what = format!("agent {} (its header {})", a.name, h.name);
            out.push((what, var.clone(), true));
        }
    }
    out
}

/// Why nothing can be asked of this agent here: a variable it needs is not
/// set. Its key is looked at only for one that is `chosen` in the run: of the
/// others it was asked before the run began, or the program's host lets them
/// go without.
pub(crate) fn agent_lacks(a: &ast::AgentDecl, chosen: bool) -> Option<String> {
    let set = |v: &str| std::env::var(v).is_ok_and(|x| !x.is_empty());
    let its_key = format!("agent {}", a.name);
    let (_, var, _) = agent_needs(a)
        .into_iter()
        .find(|(what, var, must)| *must && !set(var) && (chosen || *what != its_key))?;
    Some(format!(
        "`{var}` is not set, and this agent needs it: nothing was asked of it"
    ))
}

impl Program {
    /// Every key the program names, and whether this machine has it. Keys
    /// are never in the files: only the names of the variables that hold them.
    pub fn needs(&self) -> Vec<Need> {
        let has = |v: &str| std::env::var(v).is_ok_and(|x| !x.is_empty());
        let from = |v: &str| {
            FROM_FILE
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(n, _)| n == v)
                .map(|(_, f)| f.clone())
        };
        let mut out = vec![];
        // Of agents a run chooses among, the one it takes must be ready. With
        // none that is, no run could be played.
        let chosen = &self.file.agents_chosen;
        let mut all = self.file.agents.iter().filter(|a| chosen.contains(&a.name));
        let one_is_ready = all.any(|a| agent_needs(a).iter().all(|n| has(&n.1) || !n.2));
        for a in &self.file.agents {
            let may_wait = one_is_ready && chosen.contains(&a.name);
            for (what, var, required) in agent_needs(a) {
                out.push(Need {
                    what,
                    set: has(&var),
                    from: from(&var),
                    var,
                    required: required && !may_wait,
                });
            }
        }
        for (kind, sets) in [
            ("tools", &self.file.tools),
            ("handlers", &self.file.handler_sets),
        ] {
            for e in sets {
                for var in e.keys() {
                    out.push(Need {
                        what: format!("{kind} {}", e.name),
                        var: var.to_string(),
                        set: has(var),
                        from: from(var),
                        required: !e.may_lack(var),
                    });
                }
                let headers = e.headers.iter().filter_map(|h| {
                    let what = format!("its header {}", h.name);
                    Some((what, h.var.as_ref()?))
                });
                let address = e.url_var.iter().map(|v| ("its address".to_string(), v));
                let signs = e.oauth.iter().flat_map(|o| o.address_vars());
                let signs: Vec<_> = signs.map(String::from).collect();
                let signs = signs.iter().map(|v| ("its sign-in".to_string(), v));
                for (what, var) in address.chain(headers).chain(signs) {
                    out.push(Need {
                        what: format!("{kind} {} ({what})", e.name),
                        var: var.clone(),
                        set: has(var),
                        from: from(var),
                        required: true,
                    });
                }
            }
        }
        for t in &self.file.tls {
            for (what, var) in t.vars() {
                out.push(Need {
                    what: format!("tls {} ({what})", t.name),
                    var: var.to_string(),
                    set: has(var),
                    from: from(var),
                    required: true,
                });
            }
        }
        // What a program started here is given under a name of its own.
        for e in &self.file.tools {
            for var in e.env_set.iter().filter_map(|h| h.var.as_ref()) {
                out.push(Need {
                    what: format!("tools {} (`env`)", e.name),
                    var: var.clone(),
                    set: has(var),
                    from: from(var),
                    required: true,
                });
            }
        }
        // The image a set's programs run in, named by the machine.
        for e in &self.file.tools {
            if let Some(var) = e.image.as_ref().and_then(|i| i.var.as_ref()) {
                out.push(Need {
                    what: format!("tools {} (`image`)", e.name),
                    var: var.clone(),
                    set: has(var),
                    from: from(var),
                    required: true,
                });
            }
        }
        // What a program of the machine is given beside its arguments.
        for e in self.file.tools.iter().filter(|e| e.cli) {
            for var in &e.env {
                out.push(Need {
                    what: format!("tools {} (`env`)", e.name),
                    var: var.clone(),
                    set: has(var),
                    from: from(var),
                    required: true,
                });
            }
        }
        // What a workflow reads of the machine: `let b = env("BUCKET")`.
        for (w, var, required) in settings(&self.file) {
            out.push(Need {
                what: format!("env in {w}"),
                set: has(&var),
                from: from(&var),
                var,
                required,
            });
        }
        // The key that signs journals: a run is refused without it.
        if let Some(var) = self.file.signing_var() {
            out.push(Need {
                what: "the policy's `sign journals`".to_string(),
                var: var.to_string(),
                set: has(var),
                from: from(var),
                required: true,
            });
        }
        // Where the program's signals go, and the key they go with.
        for d in &self.file.events {
            let own = [&d.url_var, &d.key, &d.registry_var].into_iter().flatten();
            let door = d.door.iter().flat_map(|e| bus::signs_with(e));
            for var in own.map(String::as_str).chain(door) {
                out.push(Need {
                    what: format!("events {}", d.name),
                    var: var.to_string(),
                    set: has(var),
                    from: from(var),
                    required: false,
                });
            }
        }
        // What the calls of another service are signed with, the same way.
        for h in self.file.webhooks.iter().filter(|h| h.heard.is_none()) {
            out.push(Need {
                what: format!("webhook {}", h.path),
                var: h.key.clone(),
                set: has(&h.key),
                from: from(&h.key),
                required: false,
            });
            if let Some(var) = &h.verify {
                out.push(Need {
                    what: format!("webhook {} (`verify`)", h.path),
                    var: var.clone(),
                    set: has(var),
                    from: from(var),
                    required: false,
                });
            }
        }
        // What an endpoint's callers present: the server reads it as it
        // begins, and nothing else needs it.
        let exposed = endpoint::all(&self.file).into_iter().map(|(_, e)| e);
        let routed = endpoint::routes(&self.file)
            .into_iter()
            .map(|(_, r)| &r.door);
        for e in exposed.chain(routed) {
            if let Some(var) = &e.key {
                out.push(Need {
                    what: format!("endpoint {}", e.path),
                    var: var.clone(),
                    set: has(var),
                    from: from(var),
                    required: false,
                });
            }
            let told = e.signed_in.iter().flat_map(|s| [&s.issuer, &s.audience]);
            let told = told.chain(&e.opens.client).filter_map(|t| t.var());
            let asks = e.signed_in.iter().filter_map(|s| s.introspect.as_ref());
            let told = told.chain(asks.flat_map(|i| i.vars()));
            for var in told.chain(e.opens.secret.as_deref()) {
                out.push(Need {
                    what: format!("endpoint {} (`signed_in`)", e.path),
                    var: var.to_string(),
                    set: has(var),
                    from: from(var),
                    required: false,
                });
            }
        }
        out
    }

    /// Whether a run of this workflow may ask a model: it performs a task or
    /// a judge's check, or something it runs or begins does.
    fn asks_a_model(&self, workflow: &str) -> bool {
        fn walk(f: &ast::File, steps: &[ast::Step], seen: &mut Vec<String>) -> bool {
            use ast::{Ensure, KeepOp, Step};
            steps.iter().any(|s| {
                let here = match s {
                    Step::Task(_) | Step::Watch(_) => true,
                    Step::Ensure(Ensure::Judge(..), ..) => true,
                    Step::Workflow(w) => walk(f, &w.body.steps, seen),
                    Step::Run(r) => named(f, &r.target, seen),
                    Step::Keep(k) => !matches!(&k.op, KeepOp::Stand { .. }),
                    _ => false,
                };
                here || s.blocks().into_iter().any(|b| walk(f, b, seen))
            })
        }
        fn named(f: &ast::File, name: &str, seen: &mut Vec<String>) -> bool {
            if seen.iter().any(|n| n == name) {
                return false;
            }
            seen.push(name.to_string());
            f.workflow(name)
                .is_none_or(|w| walk(f, &w.body.steps, seen))
        }
        named(&self.file, workflow, &mut vec![])
    }

    /// The workflows a run of one may play or begin, itself among them.
    fn reached(&self, workflow: &str) -> Vec<String> {
        let mut met = match self.file.workflow(workflow) {
            Some(w) => spending::reached(&self.file, &w.body.steps, true),
            None => vec![],
        };
        if !met.iter().any(|n| n == workflow) {
            met.push(workflow.to_string());
        }
        met
    }

    /// What needs a key and that nothing names of what is played: an agent, a
    /// set of tools. `workflow`: of what a run of it plays or begins; none for
    /// a server, which may play all of them. None is left out where a run may
    /// be handed an agent.
    fn not_named(&self, workflow: Option<&str>) -> Vec<String> {
        let f = &self.file;
        // As the program is spelled out: whatever of it says the name (a
        // policy, another agent, a queue) counts as a use of it.
        let mut rest = ast::File::clone(f);
        if let Some(w) = workflow {
            let met = self.reached(w);
            rest.workflows.retain(|w| met.contains(&w.name));
            if rest.workflows.is_empty() {
                return vec![];
            }
        }
        let handed = |w: &ast::Workflow| {
            let mut inputs = w.params.iter();
            inputs.any(|p| expr::holds_agent(&p.ty, f))
        };
        if rest.workflows.iter().any(handed) {
            return vec![];
        }
        rest.tests.clear();
        rest.evals.clear();
        rest.agents.clear();
        rest.agents_chosen.clear();
        rest.tools.clear();
        let rest = format!("{rest:?}");
        let agents = f.agents.iter().map(|a| (&a.name, format!("{a:?}")));
        let tools = f.tools.iter().map(|t| (&t.name, format!("{t:?}")));
        let sets: Vec<(&String, String)> = agents.chain(tools).collect();
        // `"name"`, or `"name.` of a tool in full, by any but its own
        // declaration.
        let says = |said: &str, own: &str| {
            rest.contains(said)
                || sets
                    .iter()
                    .any(|(n, whole)| n.as_str() != own && whole.contains(said))
        };
        let idle_agents = f
            .agents
            .iter()
            .filter(|a| !says(&format!("{:?}", a.name), &a.name))
            .map(|a| format!("agent {}", a.name));
        let idle_tools = f.tools.iter().filter(|e| {
            let whole = format!("\"{}.", e.name);
            let mut names = e.names.iter().chain([&e.name]);
            // (A server that lists no tool of its own may be asked for any.)
            !e.names.is_empty()
                && !says(&whole, &e.name)
                && !names.any(|n| says(&format!("{n:?}"), &e.name))
        });
        let idle_tools = idle_tools.map(|e| format!("tools {}", e.name));
        idle_agents.chain(idle_tools).collect()
    }

    /// The keys that are named and missing, as one message, or nothing.
    pub fn missing_keys(&self) -> Option<String> {
        self.missing(true, None)
    }

    /// The same for a run of one workflow: one that asks no model needs no
    /// agent's key.
    pub fn missing_keys_of(&self, workflow: &str) -> Option<String> {
        self.missing(self.asks_a_model(workflow), Some(workflow))
    }

    /// The variables a run of this workflow needs and does not find, each
    /// once, with what needs it.
    pub fn unset_for(&self, workflow: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        for n in self.unset(self.asks_a_model(workflow), Some(workflow)) {
            if !out.iter().any(|(var, _)| *var == n.var) {
                out.push((n.var, n.what));
            }
        }
        out
    }

    /// `played`: the workflow of a run, whose own settings are asked for and
    /// not another's: one it begins says in its place what it does not find.
    fn unset(&self, agents: bool, played: Option<&str>) -> Vec<Need> {
        let mut needs = self.needs();
        let idle = match needs.iter().any(|n| n.required && !n.set) {
            true => self.not_named(played),
            false => vec![],
        };
        needs.retain(|n| {
            let its = |of: &String| {
                let rest = n.what.strip_prefix(of.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            };
            if idle.iter().any(its) {
                return false;
            }
            let other = match (n.what.strip_prefix("env in "), played) {
                (Some(of), Some(w)) => of != w,
                _ => false,
            };
            n.required && !n.set && !other && (agents || !n.what.starts_with("agent "))
        });
        needs
    }

    fn missing(&self, agents: bool, played: Option<&str>) -> Option<String> {
        let needs = self.unset(agents, played);
        let missing: Vec<String> = needs
            .iter()
            .map(|n| format!("  {} needs the variable {}", n.what, n.var))
            .collect();
        let first = needs.first().map(|n| n.var.clone());
        // Agents a run chooses among: with one of them ready, it can go.
        let chosen: Vec<&str> = (self.file.agents_chosen.iter())
            .filter(|a| {
                let its = format!("agent {a}");
                needs
                    .iter()
                    .any(|n| n.what == its || n.what.starts_with(&format!("{its} ")))
            })
            .map(String::as_str)
            .collect();
        let enough = match &chosen[..] {
            [] | [_] => String::new(),
            many => format!(
                "\nOf the agents {} it chooses one: what one of them needs is enough.",
                many.join(", ")
            ),
        };
        (!missing.is_empty()).then(|| {
            // Where the line goes: beside the program, which is not always
            // where the command is typed.
            let env = if self.root.as_os_str().is_empty() {
                ".env".to_string()
            } else {
                self.root.join(".env").to_string_lossy().to_string()
            };
            format!(
                "this machine is missing {} variable(s):\n{}{enough}\nSet them in the environment, in a `.env` file beside the program, or in a file given with --env-file. For instance:\n  echo '{}=...' >> {env}\n(`leash doctor` lists what a program needs and where each comes from; keep `.env` out of version control.)",
                missing.len(),
                missing.join("\n"),
                first.unwrap_or_default()
            )
        })
    }
}

/// For a `build.rs`: checks the program at `path` (a file, or a directory with
/// a `main.leash`) and plays its tests. The build fails on the first refusal,
/// so a Rust binary never ships a workflow the compiler or its tests reject.
pub fn build_check(path: &str) {
    println!("cargo:rerun-if-changed={path}");
    let program = Program::load(path).unwrap_or_else(|errs| panic!("\n{}\n", errs.join("\n")));
    let mut reports = program.test();
    program.snapshots(&mut reports, false);
    for r in reports {
        if !r.failures.is_empty() {
            panic!("\ntest \"{}\" failed:\n{}\n", r.name, r.failures.join("\n"));
        }
    }
}

/// Where a team stands: its goal, each figure as the board has it, whether
/// each target holds, what was spent today, and, given the directory of the
/// journals, every run with what began it. `board` is the board's file.
pub fn team_status(
    program: &Program,
    board: Option<&str>,
    runs: Option<&str>,
) -> Result<Value, String> {
    use board::Board;
    let posted = match board {
        Some(path) => board::FileBoard(PathBuf::from(path)).read()?,
        None => Default::default(),
    };
    let mut figures = serde_json::Map::new();
    let mut targets = vec![];
    let mut met = false;
    if let Some(team) = &program.file.team {
        for m in &team.metrics {
            figures.insert(
                m.name.clone(),
                posted
                    .get(&m.name)
                    .cloned()
                    .unwrap_or_else(|| m.start.clone()),
            );
        }
        let globals: std::collections::HashMap<String, Value> = figures
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let env = expr::Env {
            file: &program.file,
            globals: &globals,
            scopes: &[],
            agents: &[],
        };
        met = !team.targets.is_empty();
        for (e, src, _) in &team.targets {
            let holds = matches!(
                expr::eval(e, &env, &[], &mut host::NoHost),
                Ok(Value::Bool(true))
            );
            met &= holds;
            targets.push(serde_json::json!({"target": src, "met": holds}));
        }
    }
    // What every run together spent today, per currency.
    let mut spent = serde_json::Map::new();
    for rule in &program.file.policy {
        if let ast::Policy::LimitMoney(most, currency, text, true, _) = rule {
            let micros = posted
                .get(&board::spent_key(currency))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            spent.insert(
                currency.clone(),
                serde_json::json!({
                    "today": format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000),
                    "limit": text, "reached": micros >= *most,
                }),
            );
        }
    }
    let mut list = vec![];
    if let Some(dir) = runs {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| format!("{dir}: {e}"))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        files.sort();
        for path in files {
            let Ok(s) = status(&path.to_string_lossy()) else {
                continue;
            };
            list.push(serde_json::json!({
                "id": path.file_stem().and_then(|x| x.to_str()).unwrap_or(""),
                "workflow": s["workflow"], "state": s["state"], "origin": s["origin"],
            }));
        }
    }
    Ok(serde_json::json!({
        "goal": program.file.team.as_ref().and_then(|t| t.goal.clone()),
        "figures": figures, "targets": targets, "met": met, "spent": spent, "runs": list,
    }))
}

/// The runs a signal from outside begins: one for each workflow that
/// listens, as the role it listens as, with the value as its first input.
/// `by` is who says it happened. Nothing is begun here: the caller does,
/// the way it begins any spawned run.
pub fn signal_from_outside(
    program: &Program,
    signal: &str,
    value: &Value,
    by: &str,
) -> Result<Vec<runtime::Spawn>, String> {
    let sig = program.file.signal(signal).ok_or_else(|| {
        let known: Vec<&str> = program
            .file
            .signals
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        format!(
            "no signal `{signal}` (this program has: {})",
            known.join(", ")
        )
    })?;
    let value = &expr::whole(value.clone(), &sig.ty, &program.file);
    expr::conform(value, &sig.ty, &program.file).map_err(|m| format!("signal `{signal}`: {m}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    // Two signals in the same instant are two signals: the moment alone
    // does not tell them apart, in one process or in two.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = format!(
        "p{:x}n{:x}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    );
    let plain = |t: &str| -> String {
        t.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    let id = format!("{}-{stamp:x}{unique}", plain(signal));
    let mut said = inbox::Signal::told(signal, value, &id, stamp as u64, &Default::default());
    said.by = by.to_string();
    Ok(program
        .file
        .listeners(signal)
        .into_iter()
        // What gathers is begun from the inbox, and what skips is not begun.
        .filter(|(_, l)| !l.gathers())
        .filter(|(_, l)| {
            !l.skip.as_ref().is_some_and(|(bound, cond, src)| {
                events::skips(&program.file, bound, cond, src, &said).unwrap_or(false)
            })
        })
        .map(|(w, listen)| runtime::Spawn {
            id: format!("sig-{}-{stamp:x}{unique}-{}", plain(signal), plain(&w.name)),
            workflow: w.name.clone(),
            inputs: serde_json::json!({w.params[0].name.clone(): value}),
            context: serde_json::json!({}),
            role: listen.role.clone(),
            origin: serde_json::json!({"signal": signal, "from": "outside", "by": by,
                "signals": [said.brief()]}),
        })
        .collect())
}

/// Whether a run waits for a signal that is already in the inbox beside its
/// journal: it should be played now, not when its time comes.
pub fn signal_ready(journal: &str) -> bool {
    !signals_to_hear(journal).is_empty()
}

/// The questions of a run that were answered, and whose step has said nothing
/// since: nobody has read the answer yet, as far as the journal tells.
pub fn answers_unread(journal: &str) -> Vec<String> {
    let Ok(j) = Journal::existing(journal) else {
        return vec![];
    };
    let mut left: Vec<(&str, &str)> = vec![];
    let answered = |e: &Value| e["kind"] == "ask.answered";
    let first = j.events.iter().position(answered).unwrap_or(j.events.len());
    for e in &j.events[first..] {
        let addr = e["addr"].as_str().unwrap_or("");
        let kind = e["kind"].as_str().unwrap_or("");
        if answered(e) {
            left.push((addr, e["data"]["id"].as_str().unwrap_or("")));
        } else if !people::KINDS.contains(&kind) {
            left.retain(|(a, _)| *a != addr);
        }
    }
    left.into_iter().map(|(_, id)| id.to_string()).collect()
}

/// Which signals those are: a run played for them that still waits has
/// refused them, and is not played for them again.
pub fn signals_to_hear(journal: &str) -> Vec<String> {
    let Ok(j) = Journal::existing(journal) else {
        return vec![];
    };
    let beside = inbox::FileInbox::beside(journal);
    inbox::to_hear(&j.events, &beside, inbox::now_ms())
}

/// How the notes and figures that a run waits to see change stand, where that
/// is news to it (`until::news`): it should be played now.
pub fn changed_for(journal: &str, last: Option<&Value>) -> Option<Value> {
    let j = Journal::existing(journal).ok()?;
    let beside = std::path::Path::new(journal).with_file_name("board.json");
    until::news(&j.events, &board::FileBoard(beside), last)
}

/// What a signal from outside did when it arrived.
#[derive(Debug)]
pub struct Received {
    pub signal: inbox::Signal,
    /// A signal with this id had already arrived: this is a retry. Nothing
    /// new was kept, and what it began or woke is as it was.
    pub duplicate: bool,
    /// It came after the moment it says it ends: nobody hears it.
    pub expired: bool,
    /// The runs of the workflows that listen, to begin. Their ids come from
    /// the signal's id, so a retry names the same runs.
    pub begun: Vec<runtime::Spawn>,
    /// The workflows whose `skip` said this signal is not for them.
    pub skipped: Vec<String>,
    /// The workflows that gather: the signal waits in the inbox for their
    /// window, and `events::tick` begins the run.
    pub gathered: Vec<String>,
    /// Of those, the ones whose `urgent` holds for this signal: it is a batch
    /// of its own, begun at the next look, with no window to wait for.
    pub urgent: Vec<String>,
    /// The workflows whose run for what the signal is of lives already (`one
    /// per`), each with that run: it hears the signal, and none is begun.
    pub lives: Vec<(String, String)>,
    /// The workflows that cannot take this signal, each with why: what it is
    /// `one per` is empty in it. The others are begun all the same.
    pub refused: Vec<(String, String)>,
    /// The journals of runs that wait for this signal and have not taken it:
    /// each is to be played now.
    pub waiting: Vec<PathBuf>,
}

impl Received {
    /// Whether no workflow and no run takes it.
    pub fn nobody(&self) -> bool {
        self.begun.is_empty()
            && self.waiting.is_empty()
            && self.gathered.is_empty()
            && self.lives.is_empty()
    }
}

/// The id of the run a signal from outside begins: made from the signal's, so
/// that the same signal told twice names the same run.
pub(crate) fn run_of_signal(signal: &str, id: &str, workflow: &str) -> String {
    let plain = |t: &str| -> String {
        t.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    let hash = events::hash_of(&serde_json::json!(id));
    format!("sig-{}-{hash}-{}", plain(signal), plain(workflow))
}

/// A signal from outside, kept for the runs that wait for it and told to the
/// workflows that listen. `runs` is the folder of the journals: the signal is
/// written in `runs/signals/` before anything else happens, so that whatever
/// goes wrong next (the process dies, a run is busy), the signal is not lost
/// and the next play of a waiting run takes it. `id` is the sender's own name
/// for the event (a webhook's event id): the same id twice is one signal.
/// Nothing is begun or played here: the caller does.
pub fn receive_signal(
    program: &Program,
    runs: &Path,
    signal: &str,
    value: &Value,
    by: &str,
    id: Option<&str>,
) -> Result<Received, String> {
    receive_signal_at(program, runs, signal, value, by, id, inbox::now_ms())
}

/// The same, for a signal that says something of itself beside its value
/// (what it is about, until when it is for anybody).
pub fn receive_signal_with(
    program: &Program,
    runs: &Path,
    signal: &str,
    value: &Value,
    by: &str,
    id: Option<&str>,
    about: inbox::About,
) -> Result<Received, String> {
    received(program, runs, signal, value, by, id, inbox::now_ms(), about)
}

/// The same, for a signal that happened at a moment given: what another
/// member of a workspace hands over keeps the moment its sender said.
pub fn receive_signal_at(
    program: &Program,
    runs: &Path,
    signal: &str,
    value: &Value,
    by: &str,
    id: Option<&str>,
    at: u64,
) -> Result<Received, String> {
    received(program, runs, signal, value, by, id, at, Default::default())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn received(
    program: &Program,
    runs: &Path,
    signal: &str,
    value: &Value,
    by: &str,
    id: Option<&str>,
    at: u64,
    about: inbox::About,
) -> Result<Received, String> {
    about.check()?;
    let id = match id {
        Some(i) => inbox::id_ok(i).map(|()| i.to_string())?,
        None => inbox::fresh_id(signal),
    };
    let mut sig = inbox::signal_for(&program.file, signal, value, &id, by, at)?;
    sig.about = about;
    let turns = others::turns_of(&program.file, signal, value, runs)?;
    if !turns.is_empty() {
        // Those that are of one thing are in the order in which they came here.
        sig.at = inbox::now_ms();
    }
    use inbox::Inbox;
    let kept = inbox::FileInbox(runs.join("signals")).put(&sig)?;
    // The same delivery again is the same event: its moment is the first's.
    if !kept {
        if let Some(first) = inbox::FileInbox(runs.join("signals")).kept(&sig.id) {
            sig.at = first.at;
            sig.by = first.by;
            sig.about = first.about;
        }
    }
    // One that came too late is kept, so that it is known when it is sent
    // again, and is for nobody.
    if sig.gone(inbox::now_ms()) {
        return Ok(Received {
            signal: sig,
            duplicate: !kept,
            expired: true,
            begun: vec![],
            skipped: vec![],
            gathered: vec![],
            urgent: vec![],
            lives: vec![],
            refused: vec![],
            waiting: vec![],
        });
    }
    let (mut begun, mut skipped, mut gathered, mut urgent) = (vec![], vec![], vec![], vec![]);
    let (mut lives, mut refused) = (vec![], vec![]);
    let mut refuse = |w: &ast::Workflow, why: String| {
        eprintln!(
            "leash: signal `{signal}`: `{}` does not begin: {why}",
            w.name
        );
        refused.push((w.name.clone(), why));
    };
    for (w, listen) in program.file.listeners(signal) {
        if let Some((bound, cond, src)) = &listen.skip {
            match events::skips(&program.file, bound, cond, src, &sig) {
                Ok(false) => {}
                Ok(true) => {
                    skipped.push(w.name.clone());
                    continue;
                }
                Err(m) => {
                    refuse(w, m);
                    continue;
                }
            }
        }
        if !listen.and.is_empty() {
            // The last of several that are heard together: their run begins now.
            match events::join(&program.file, runs, w, listen, inbox::now_ms()) {
                // One that came before may have its run already.
                Ok(due) if due.is_empty() && !kept => {}
                Ok(due) if due.is_empty() => gathered.push(w.name.clone()),
                Ok(due) => begun.extend(due),
                Err(m) => refuse(w, m),
            }
            continue;
        }
        if listen.gather.is_some() {
            if let Some((bound, cond, src)) = &listen.urgent {
                match events::urgent(&program.file, bound, cond, src, &sig) {
                    Ok(true) => urgent.push(w.name.clone()),
                    Ok(false) => {}
                    // It waits with the others of its window.
                    Err(m) => eprintln!("leash: signal `{signal}`: `{}`: {m}", w.name),
                }
            }
            gathered.push(w.name.clone());
            continue;
        }
        let run = run_of_signal(signal, &id, &w.name);
        let inputs = serde_json::json!({w.params[0].name.clone(): value});
        if let Some(m) = required::refuses(&program.file, w, &inputs, inbox::now_ms()) {
            refuse(w, m);
            continue;
        }
        // One that lives for it hears the signal itself, or leaves it to the
        // run that comes after it.
        match others::begins(&program.file, &w.name, &inputs, runs, &run, inbox::now_ms()) {
            Ok(None) => {}
            Ok(Some(living)) => {
                lives.push((w.name.clone(), living));
                continue;
            }
            Err(m) => {
                refuse(w, m);
                continue;
            }
        }
        begun.push(runtime::Spawn {
            id: run,
            workflow: w.name.clone(),
            inputs,
            context: serde_json::json!({}),
            role: listen.role.clone(),
            origin: serde_json::json!({"signal": signal, "from": "outside", "by": by,
                "signals": [sig.brief()]}),
        });
    }
    drop(turns);
    Ok(Received {
        waiting: hearing::waiting_for(runs, &sig),
        lives,
        refused,
        signal: sig,
        duplicate: !kept,
        expired: false,
        begun,
        skipped,
        gathered,
        urgent,
    })
}

/// Every `.leash` file under `dir`, but not in a folder that is a program of
/// its own (it has a `main.leash`), nor in hidden or build folders.
fn leash_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if name.starts_with('.')
                || matches!(name.as_str(), "target" | "node_modules")
                || p.join("main.leash").exists()
                || p.join("SKILL.md").exists()
            {
                continue;
            }
            leash_files(&p, out);
        } else if t.is_file() && name.ends_with(".leash") {
            out.push(p);
        }
    }
}

/// The module a file is: empty at the program's top, else its folders and
/// its name (`workflows/email.leash` is `workflows::email`).
pub(crate) fn module_of(root: &Path, file: &Path) -> String {
    let Ok(rel) = file.strip_prefix(root) else {
        return String::new();
    };
    if rel.parent().is_none_or(|d| d.as_os_str().is_empty()) {
        return String::new();
    }
    let mut parts: Vec<String> = rel
        .parent()
        .into_iter()
        .flat_map(|d| d.components())
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if let Some(stem) = rel.file_stem() {
        parts.push(stem.to_string_lossy().to_string());
    }
    parts.join("::")
}

/// The code between the braces of a string, cut exactly as the parser cuts
/// it (`parser::parts`): from a `{` to the first `}` after it, with no
/// nesting. What is checked is then what runs. A brace written `\{` is not
/// one (the lexer has already turned it into another character).
fn interpolations(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else {
            break;
        };
        out.push(rest[i + 1..i + j].to_string());
        rest = &rest[i + j + 1..];
    }
    out
}

/// A name as declared, or, for a path that names a file whose declaration
/// has the file's own name, that declaration: `tasks::classify` is
/// `tasks::classify::classify` when `tasks/classify.leash` declares
/// `classify` and nothing is declared as `tasks::classify` itself. One task
/// or one workflow per file is then reached by the file's path alone.
pub(crate) fn named_by_file(
    cand: &str,
    declared: &std::collections::HashSet<String>,
) -> Option<String> {
    if declared.contains(cand) {
        return Some(cand.to_string());
    }
    let (_, last) = cand.rsplit_once("::")?;
    let longer = format!("{cand}::{last}");
    declared.contains(&longer).then_some(longer)
}

#[cfg(test)]
mod aside_tests {
    /// A panic in a program read on the side, caught by analyze's `pass` on
    /// an editor's thread, leaves the trace and the reads of the program
    /// being read where they were: the next request on that thread is not
    /// answered from a swapped-out state.
    #[test]
    fn a_panic_read_aside_leaves_the_thread_as_it_was() {
        let (((), _), _) = super::traced(|| {
            crate::types::reading(|| {
                let caught =
                    std::panic::catch_unwind(|| super::aside::<()>(|| panic!("on the side")));
                assert!(caught.is_err());
                assert!(
                    super::TRACE.with(|t| t.borrow().is_some()),
                    "the trace was left taken"
                );
                assert!(crate::types::recording(), "the reads were left taken");
            })
        });
    }
}
