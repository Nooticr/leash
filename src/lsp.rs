//! `leash lsp`: the analyzer as a language server, on stdin and stdout.
//! An editor sends the files as they are typed; it is sent back what
//! `leash analyze` would say of them, and is answered when it asks what a
//! name is, where it is declared, where else it is written, what a file
//! holds, what could be written here (`offers.rs`), and how the file should
//! be laid out.
//! Asked to give a name another one, it answers with the changes to make
//! in every file of the program (`names.rs`).
//!
//! The protocol is the Language Server Protocol: JSON-RPC messages, each
//! behind a `Content-Length` header.

use crate::analyze::{self, Report, Severity};
use crate::ast;
use crate::expr::type_name;
use crate::real::Real as _;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

fn read_message(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let mut body = vec![0u8; length?];
    input.read_exact(&mut body).ok()?;
    // A message that is not JSON is answered by silence, not by the end.
    Some(serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn send(out: &mut impl Write, message: &Value) {
    let body = message.to_string();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
    let _ = out.flush();
}

/// `file:///home/ana/main.leash` as the path it names.
pub fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // What stands before the first `/` is a machine's name: this one's.
    let rest = &rest[rest.find('/')?..];
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    let path = String::from_utf8(out).ok()?;
    // `/C:/Users/...`: a drive, not a folder named `C:`.
    let b = path.as_bytes();
    let drive = b.len() > 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':';
    Some(PathBuf::from(if drive { &path[1..] } else { &path[..] }))
}

pub fn uri_of(path: &Path) -> String {
    let full = path.real().unwrap_or_else(|_| {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or(path.to_path_buf())
    });
    let text = full.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !text.starts_with('/') {
        out.push('/');
    }
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The program a file belongs to, as the command line finds it.
fn program_of(file: &Path) -> PathBuf {
    crate::program_of(file)
}

/// A column counted in characters, as an editor counts it: in the units
/// of UTF-16, from 0.
fn utf16(text: &str, column: usize) -> usize {
    text.chars()
        .take(column.saturating_sub(1))
        .map(char::len_utf16)
        .sum()
}

/// The name written at a place of a text, paths included.
fn word_at(text: &str, line: usize, character: usize) -> Option<String> {
    let row = text.lines().nth(line)?;
    let chars: Vec<char> = row.chars().collect();
    // From the editor's units back to characters.
    let mut units = 0;
    let mut at = chars.len();
    for (i, c) in chars.iter().enumerate() {
        if units >= character {
            at = i;
            break;
        }
        units += c.len_utf16();
    }
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
    let mut from = at.min(chars.len());
    if from == chars.len() || !part(chars[from]) {
        // Just past the end of a word is still that word.
        if from == 0 || !part(chars[from - 1]) {
            return None;
        }
        from -= 1;
    }
    let mut to = from;
    while from > 0 && part(chars[from - 1]) {
        from -= 1;
    }
    while to + 1 < chars.len() && part(chars[to + 1]) {
        to += 1;
    }
    let word: String = chars[from..=to].iter().collect();
    let word = word.trim_matches(':').to_string();
    (!word.is_empty()).then_some(word)
}

fn inputs(params: &[ast::Param]) -> String {
    params
        .iter()
        .map(|p| {
            let default = if p.default.is_some() { " = …" } else { "" };
            format!("{}: {}{default}", p.name, type_name(&p.ty))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// What a name declares: how it is written, and the line that declares it
/// (numbered as the compiler numbers lines).
fn declared(f: &ast::File, word: &str) -> Option<(String, usize)> {
    let is = |name: &str, exact: bool| {
        if exact {
            name == word
        } else {
            short(name) == short(word)
        }
    };
    for exact in [true, false] {
        for w in &f.workflows {
            if is(&w.name, exact) {
                let out = match &w.out_name {
                    Some(n) => format!("{n}: {}", type_name(&w.out_type)),
                    None => type_name(&w.out_type),
                };
                let kind = if w.from_task { "task" } else { "workflow" };
                // What it is for, and the tool it is to an agent offered it.
                let doc = w
                    .doc
                    .as_ref()
                    .map(|d| format!("/// {d}\n"))
                    .unwrap_or_default();
                let tool = crate::offered::offered(f)
                    .iter()
                    .find(|(_, full)| *full == w.name)
                    .map(|(n, _)| {
                        format!(
                            "\n// offered to agents as the tool `{}.{n}`",
                            crate::offered::SET
                        )
                    })
                    .unwrap_or_default();
                return Some((
                    format!(
                        "{doc}{kind} {}({}) -> {out}{tool}",
                        w.name,
                        inputs(&w.params)
                    ),
                    w.line,
                ));
            }
        }
        for d in &f.fns {
            if is(&d.name, exact) {
                return Some((
                    format!(
                        "fn {}({}) -> {}",
                        d.name,
                        inputs(&d.params),
                        type_name(&d.out)
                    ),
                    d.line,
                ));
            }
        }
        for d in &f.rules {
            if is(&d.name, exact) {
                return Some((
                    format!("rule {}({}) = {}", d.name, inputs(&d.params), d.src),
                    d.line,
                ));
            }
        }
        for a in &f.agents {
            if is(&a.name, exact) {
                let takes = if a.params.is_empty() {
                    String::new()
                } else {
                    format!("({})", inputs(&a.params))
                };
                let model = if a.model.is_empty() {
                    String::new()
                } else {
                    format!("  model: \"{}\"", a.model)
                };
                return Some((
                    format!(
                        "agent {}{takes} {{ provider: {}{model} }}",
                        a.name, a.provider
                    ),
                    a.line,
                ));
            }
        }
        for t in &f.types {
            let parts = |fields: &[(String, ast::Type)]| {
                fields
                    .iter()
                    .map(|(n, ty)| format!("{n}: {}", type_name(ty)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let shape = |v: &ast::Variant| {
                if v.fields.is_empty() {
                    v.tag().to_string()
                } else {
                    format!("{}({})", v.tag(), parts(&v.fields))
                }
            };
            if is(&t.name, exact) {
                let text = if !t.variants.is_empty() {
                    format!(
                        "enum {} {{ {} }}",
                        t.name,
                        t.variants.iter().map(shape).collect::<Vec<_>>().join("  ")
                    )
                } else if !t.choices.is_empty() {
                    format!(
                        "type {} = {}",
                        t.name,
                        t.choices
                            .iter()
                            .map(|c| format!("\"{c}\""))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )
                } else if !t.held.known.is_empty() {
                    let all = t.held.known.iter().map(|c| format!("\"{c}\" | "));
                    format!("type {} = {}Text", t.name, all.collect::<String>())
                } else if let Some(is) = &t.held.is {
                    let held = t.guards.iter().map(|g| format!("require {}", g.src));
                    let held = held.collect::<Vec<_>>().join("  ");
                    format!("type {} = {} {{ {held} }}", t.name, type_name(is))
                } else {
                    let typed = |(n, ty): &(String, ast::Type)| {
                        format!("{n}: {}", crate::usual::typed(ty, n, &t.held))
                    };
                    let fields: Vec<String> = t.fields.iter().map(typed).collect();
                    format!("type {} {{ {} }}", t.name, fields.join(", "))
                };
                return Some((text, t.line));
            }
            for v in &t.variants {
                if is(&v.name, exact) {
                    return Some((
                        format!("{}    // a shape of enum {}", shape(v), t.name),
                        v.line,
                    ));
                }
            }
        }
        for s in &f.signals {
            if is(&s.name, exact) {
                return Some((format!("signal {}: {}", s.name, type_name(&s.ty)), s.line));
            }
        }
        for l in &f.locks {
            if is(&l.name, exact) {
                return Some((format!("lock {}", l.shown()), l.line));
            }
        }
    }
    None
}

/// A place of a file, as an editor is told of it.
fn range(s: &crate::names::Spot) -> Value {
    json!({
        "start": {"line": s.line, "character": s.from},
        "end": {"line": s.line, "character": s.to},
    })
}

struct Server {
    /// What the editor holds open, by path.
    open: HashMap<PathBuf, String>,
    /// The files the editor was last told something about.
    told: HashSet<String>,
    asked_to_stop: bool,
}

impl Server {
    /// The report on the program a file belongs to.
    fn report(&self, file: &Path) -> Report {
        analyze::analyze(&program_of(file).to_string_lossy())
    }

    /// Says what there is to say about every file of a program, and takes
    /// back what was said of files that have nothing against them now.
    fn publish(&mut self, file: &Path, out: &mut impl Write) {
        let report = self.report(file);
        if report.file.is_some() {
            // Kept for what is asked while a line is half typed.
            crate::names::look(file);
        }
        let mut by_file: HashMap<String, Vec<Value>> = HashMap::new();
        let mut texts: HashMap<&str, &str> = HashMap::new();
        for (name, text) in report.files.iter().zip(&report.sources) {
            texts.insert(name, text);
            by_file.entry(uri_of(Path::new(name))).or_default();
        }
        by_file.entry(uri_of(file)).or_default();
        for d in &report.diagnostics {
            let row = d.line.saturating_sub(1);
            let held;
            let text = match texts.get(d.file.as_str()) {
                Some(t) => t.lines().nth(row).unwrap_or(""),
                None => {
                    held = crate::read_source(Path::new(&d.file)).unwrap_or_default();
                    held.lines().nth(row).unwrap_or("")
                }
            };
            let (from, to) = (utf16(text, d.column), utf16(text, d.end_column));
            by_file
                .entry(uri_of(Path::new(&d.file)))
                .or_default()
                .push(json!({
                    // An editor strikes these through.
                    "tags": if d.code == "deprecated" { json!([2]) } else { json!([]) },
                    "range": {
                        "start": {"line": row, "character": from},
                        "end": {"line": row, "character": to.max(from + 1)},
                    },
                    "severity": match d.severity {
                        Severity::Error => 1,
                        Severity::Warning => 2,
                        Severity::Hint => 4,
                    },
                    "code": d.code,
                    "source": "leash",
                    "message": d.message,
                }));
        }
        for uri in self
            .told
            .iter()
            .filter(|u| !by_file.contains_key(*u))
            .cloned()
            .collect::<Vec<_>>()
        {
            by_file.insert(uri, vec![]);
        }
        self.told = by_file
            .iter()
            .filter(|(_, d)| !d.is_empty())
            .map(|(u, _)| u.clone())
            .collect();
        let mut uris: Vec<&String> = by_file.keys().collect();
        uris.sort();
        for uri in uris {
            send(
                out,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "textDocument/publishDiagnostics",
                    "params": {"uri": uri, "diagnostics": by_file[uri]},
                }),
            );
        }
    }

    fn text_of(&self, path: &Path) -> Option<String> {
        self.open
            .get(path)
            .cloned()
            .or_else(|| std::fs::read_to_string(path).ok())
    }

    /// The answer to a question, or None when there is nothing to answer.
    fn answer(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        let path = params["textDocument"]["uri"].as_str().and_then(path_of);
        let place = |p: &Value| {
            (
                p["position"]["line"].as_u64().unwrap_or(0) as usize,
                p["position"]["character"].as_u64().unwrap_or(0) as usize,
            )
        };
        match method {
            "initialize" => Ok(json!({
                "capabilities": {
                    "positionEncoding": "utf-16",
                    "textDocumentSync": {"openClose": true, "change": 1, "save": {"includeText": false}},
                    "hoverProvider": true,
                    "definitionProvider": true,
                    "documentSymbolProvider": true,
                    "documentFormattingProvider": true,
                    "completionProvider": {"triggerCharacters": [".", ":"]},
                    "referencesProvider": true,
                    "renameProvider": {"prepareProvider": true},
                    "codeActionProvider": {"codeActionKinds": ["quickfix"]},
                },
                "serverInfo": {"name": "leash", "version": env!("CARGO_PKG_VERSION")},
            })),
            "shutdown" => {
                self.asked_to_stop = true;
                Ok(Value::Null)
            }
            "textDocument/hover" | "textDocument/definition" => {
                let Some(path) = path else {
                    return Ok(Value::Null);
                };
                let Some(text) = self.text_of(&path) else {
                    return Ok(Value::Null);
                };
                let (line, character) = place(params);
                let Some(word) = word_at(&text, line, character) else {
                    return Ok(Value::Null);
                };
                // A name an item binds (an input, a `let`, a task's
                // result) before a declaration of the same name.
                if method == "textDocument/hover" {
                    if let Some(shown) = crate::names::describe(&path, line, character) {
                        return Ok(json!({
                            "contents": {"kind": "markdown", "value": shown},
                        }));
                    }
                }
                let report = self.report(&path);
                let Some(file) = &report.file else {
                    return Ok(Value::Null);
                };
                let Some((shown, n)) = declared(file, &word) else {
                    // Not a declaration by its name alone: an input, a
                    // `let`, a method, a field. It is where its name is
                    // given.
                    if method == "textDocument/definition" {
                        let found = crate::names::references(&path, line, character);
                        if let Some(s) = found.iter().find(|s| s.declares) {
                            return Ok(json!({
                                "uri": uri_of(Path::new(&s.file)),
                                "range": range(s),
                            }));
                        }
                    }
                    return Ok(Value::Null);
                };
                if method == "textDocument/hover" {
                    return Ok(json!({
                        "contents": {"kind": "markdown", "value": format!("```leash\n{shown}\n```")},
                    }));
                }
                let (idx, row) = (
                    n / crate::FILE_SPAN,
                    (n % crate::FILE_SPAN).saturating_sub(1),
                );
                let Some(target) = report.files.get(idx) else {
                    return Ok(Value::Null);
                };
                let row_text = report
                    .sources
                    .get(idx)
                    .and_then(|t| t.lines().nth(row))
                    .unwrap_or("");
                let (from, to) = analyze::columns(row_text, &format!("`{}`", short(&word)));
                Ok(json!({
                    "uri": uri_of(Path::new(target)),
                    "range": {
                        "start": {"line": row, "character": utf16(row_text, from)},
                        "end": {"line": row, "character": utf16(row_text, to)},
                    },
                }))
            }
            "textDocument/references" => {
                let Some(path) = path else {
                    return Ok(json!([]));
                };
                let (line, character) = place(params);
                // Unless the editor says otherwise, where the name is
                // declared is one of the places it is written.
                let all = params["context"]["includeDeclaration"]
                    .as_bool()
                    .unwrap_or(true);
                let found: Vec<Value> = crate::names::references(&path, line, character)
                    .iter()
                    .filter(|s| all || !s.declares)
                    .map(|s| json!({"uri": uri_of(Path::new(&s.file)), "range": range(s)}))
                    .collect();
                Ok(json!(found))
            }
            "textDocument/prepareRename" => {
                let Some(path) = path else {
                    return Ok(Value::Null);
                };
                let (line, character) = place(params);
                // A name that cannot be changed is answered with why not:
                // the editor shows it in place of asking for a new name.
                let spot =
                    crate::names::renamable(&path, line, character).map_err(|why| (-32803, why))?;
                let text = self.text_of(&path).unwrap_or_default();
                let name = text.get(spot.start..spot.end).unwrap_or("");
                Ok(json!({"range": range(&spot), "placeholder": name}))
            }
            "textDocument/rename" => {
                let Some(path) = path else {
                    return Ok(Value::Null);
                };
                let (line, character) = place(params);
                let new = params["newName"].as_str().unwrap_or("");
                let edits = crate::names::rename(&path, line, character, new)
                    .map_err(|why| (-32803, why))?;
                let mut changes = serde_json::Map::new();
                for e in &edits {
                    let uri = uri_of(Path::new(&e.at.file));
                    if let Some(list) = changes
                        .entry(uri)
                        .or_insert_with(|| json!([]))
                        .as_array_mut()
                    {
                        list.push(json!({"range": range(&e.at), "newText": e.text}));
                    }
                }
                Ok(json!({"changes": changes}))
            }
            "textDocument/documentSymbol" => {
                let Some(text) = path.and_then(|p| self.text_of(&p)) else {
                    return Ok(json!([]));
                };
                let symbols: Vec<Value> = analyze::outline(&text)
                    .into_iter()
                    .map(|s| {
                        // The kinds an editor knows: a class for what holds
                        // settings, a function for what is called.
                        let kind = match s.kind.as_str() {
                            "workflow" | "task" | "fn" | "rule" => 12,
                            "type" => 23,
                            "enum" => 10,
                            "agent" | "tools" | "api" | "db" | "handlers" => 5,
                            "signal" => 24,
                            "test" => 6,
                            _ => 13,
                        };
                        let range = json!({
                            "start": {"line": s.line - 1, "character": 0},
                            "end": {"line": s.end_line, "character": 0},
                        });
                        let at = json!({
                            "start": {"line": s.line - 1, "character": 0},
                            "end": {"line": s.line - 1, "character": 0},
                        });
                        json!({
                            "name": s.name,
                            "detail": s.kind,
                            "kind": kind,
                            "range": range,
                            "selectionRange": at,
                        })
                    })
                    .collect();
                Ok(json!(symbols))
            }
            "textDocument/codeAction" => {
                // A remark that says `did you mean `x`?` comes with the fix:
                // the name it is about, put right.
                let Some(text) = path.as_ref().and_then(|p| self.text_of(p)) else {
                    return Ok(json!([]));
                };
                let uri = params["textDocument"]["uri"].clone();
                let lines: Vec<&str> = text.lines().collect();
                let mut actions = vec![];
                let diags = params["context"]["diagnostics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                for d in diags {
                    let message = d["message"].as_str().unwrap_or("");
                    let Some(rest) = message.split("did you mean `").nth(1) else {
                        continue;
                    };
                    let Some(better) = rest.split('`').next().filter(|b| !b.is_empty()) else {
                        continue;
                    };
                    let row = d["range"]["start"]["line"].as_u64().unwrap_or(0) as usize;
                    if d["range"]["end"]["line"].as_u64() != Some(row as u64) {
                        continue;
                    }
                    let Some(line) = lines.get(row) else { continue };
                    let from = d["range"]["start"]["character"].as_u64().unwrap_or(0) as usize;
                    let to = d["range"]["end"]["character"].as_u64().unwrap_or(0) as usize;
                    let units: Vec<u16> = line.encode_utf16().collect();
                    let Some(written) = units
                        .get(from..to.min(units.len()))
                        .map(String::from_utf16_lossy)
                    else {
                        continue;
                    };
                    // What stands before the name (`.` of a member, `a::` of
                    // a path) stays.
                    let keep = written
                        .rfind("::")
                        .map(|i| i + 2)
                        .or_else(|| written.rfind('.').map(|i| i + 1))
                        .unwrap_or(0);
                    let new_text = format!("{}{}", &written[..keep], better);
                    if written.trim().is_empty() || new_text == written {
                        continue;
                    }
                    actions.push(json!({
                        "title": format!("Change to `{better}`"),
                        "kind": "quickfix",
                        "isPreferred": true,
                        "diagnostics": [d.clone()],
                        "edit": {"changes": {uri.as_str().unwrap_or(""): [{
                            "range": d["range"].clone(),
                            "newText": new_text,
                        }]}},
                    }));
                }
                Ok(json!(actions))
            }
            "textDocument/formatting" => {
                let Some(text) = path.and_then(|p| self.text_of(&p)) else {
                    return Ok(json!([]));
                };
                match crate::format::format(&text) {
                    Ok(laid) if laid != text => Ok(json!([{
                        // The whole text, to its very last character.
                        "range": {
                            "start": {"line": 0, "character": 0},
                            "end": {
                                "line": text.matches('\n').count(),
                                "character": text
                                    .rsplit('\n')
                                    .next()
                                    .map_or(0, |l| l.encode_utf16().count()),
                            },
                        },
                        "newText": laid,
                    }])),
                    // A file that cannot be read is left as it is: the
                    // diagnostics say why.
                    _ => Ok(json!([])),
                }
            }
            "textDocument/completion" => {
                let Some(path) = path else {
                    return Ok(json!({"isIncomplete": false, "items": []}));
                };
                let (line, character) = place(params);
                let items: Vec<Value> = crate::offers::offers(&path, line, character)
                    .into_iter()
                    .enumerate()
                    .map(|(n, o)| {
                        // In the order they are given: what is nearest first.
                        let mut item =
                            json!({"label": o.label, "kind": o.kind, "sortText": format!("{n:04}")});
                        if !o.detail.is_empty() {
                            item["detail"] = json!(o.detail);
                        }
                        item
                    })
                    .collect();
                Ok(json!({"isIncomplete": false, "items": items}))
            }
            _ => Err((
                -32601,
                format!("`{method}` is not something this server answers"),
            )),
        }
    }
}

/// Serves an editor until it says `exit` or goes away. The error is the
/// way it left: with or without `shutdown` first.
pub fn serve() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut server = Server {
        open: HashMap::new(),
        told: HashSet::new(),
        asked_to_stop: false,
    };
    while let Some(message) = read_message(&mut input) {
        let method = message["method"].as_str().unwrap_or("").to_string();
        let params = &message["params"];
        // A message with an `id` is a question; without, something said.
        if let Some(id) = message.get("id").filter(|i| !i.is_null()) {
            if method.is_empty() {
                continue; // an answer to something we never asked
            }
            let reply = match server.answer(&method, params) {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err((code, why)) => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": why}})
                }
            };
            send(&mut out, &reply);
            continue;
        }
        let path = params["textDocument"]["uri"].as_str().and_then(path_of);
        match (method.as_str(), path) {
            ("exit", _) => {
                return if server.asked_to_stop {
                    Ok(())
                } else {
                    Err("the editor left without `shutdown`".into())
                };
            }
            ("textDocument/didOpen", Some(p)) => {
                let text = params["textDocument"]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                crate::overlay(&p, Some(text.clone()));
                server.open.insert(p.clone(), text);
                server.publish(&p, &mut out);
            }
            ("textDocument/didChange", Some(p)) => {
                // The whole text is sent each time: the last one stands.
                if let Some(text) = params["contentChanges"]
                    .as_array()
                    .and_then(|c| c.last())
                    .and_then(|c| c["text"].as_str())
                {
                    crate::overlay(&p, Some(text.to_string()));
                    server.open.insert(p.clone(), text.to_string());
                }
                server.publish(&p, &mut out);
            }
            ("textDocument/didSave", Some(p)) => server.publish(&p, &mut out),
            ("textDocument/didClose", Some(p)) => {
                crate::overlay(&p, None);
                server.open.remove(&p);
                server.publish(&p, &mut out);
            }
            _ => {}
        }
    }
    Ok(())
}
