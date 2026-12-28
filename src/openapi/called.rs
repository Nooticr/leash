//! A document that a program's `api` is held to: `openapi: "pets.yaml"`, and
//! `tool pet(id: Int) -> Pet operation "getPetById" "One pet."`.
//!
//! The document says how an operation is asked for: its method and its path,
//! which input goes in the path, the query, a header or the body, and what it
//! is called there. A program says what it wants of it, in its own names and
//! types. The two are put together when the program is read, so that what is
//! left is a tool like any other; and `leash check` holds what the program
//! says to what the document does.
use super::{address, operations, parse, snake, Op, LARGEST};
use crate::ast::{ApiTool, File, Operation, Place, Type, TypeDecl};
use crate::real::Real as _;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What the program needs of a document.
#[derive(Debug, Clone, Default)]
pub struct Read {
    /// The file and its text, which are part of the program.
    pub files: Vec<(PathBuf, String)>,
    /// Where the service is, as the document says it.
    pub address: Option<String>,
    /// Each operation the program names, as a tool with the types it needs.
    calls: HashMap<String, Result<Arc<File>, String>>,
}

/// Reads the document a program names, and of it the operations `asked` for.
/// `dir` is the folder of the file that names it, and nothing outside `root`
/// is read.
pub fn read(path: &str, dir: &Path, root: &Path, asked: &[String]) -> Result<Read, String> {
    let there = match crate::documents::is_address(path) {
        true => crate::documents::place(path)?,
        false => dir.join(path),
    };
    let real = (there.real()).map_err(|e| format!("{path}: {e}"))?;
    let root = root.real().unwrap_or_else(|_| root.to_path_buf());
    if !real.starts_with(&root) && !crate::documents::keeps(&real) {
        return Err(format!("{path} is outside the program's directory"));
    }
    let long = std::fs::metadata(&real).map(|m| m.len()).unwrap_or(0);
    if long > LARGEST as u64 {
        return Err(format!("{path} is longer than 64 MB"));
    }
    let text = crate::documents::text(&real)?;
    let doc = parse(&text).map_err(|why| format!("{path}: {why}"))?;
    let all = operations(&doc);
    let one = |id: &String| {
        let made = find(&all, id)
            .and_then(|o| super::answer_of(&doc, &format!("{} {}", o.method, o.path)));
        (id.clone(), made)
    };
    Ok(Read {
        address: address(
            &doc,
            crate::documents::base_of(&real).as_deref().unwrap_or(path),
        ),
        calls: asked.iter().map(one).collect(),
        files: vec![(real, text)],
    })
}

/// The operation a program means: by its id, or as `GET /pets/{id}` for one
/// that has none.
fn find<'a, 'd>(all: &'a [Op<'d>], id: &str) -> Result<&'a Op<'d>, String> {
    let whole = |o: &Op| format!("{} {}", o.method, o.path);
    let ways: [&dyn Fn(&&Op) -> bool; 3] = [
        &|o| o.id == id,
        &|o| whole(o).eq_ignore_ascii_case(id),
        &|o| o.id.is_empty() && o.name == id,
    ];
    for way in ways {
        let found: Vec<&Op> = all.iter().filter(|o| way(o)).collect();
        match found[..] {
            [] => {}
            [o] => return Ok(o),
            [a, b, ..] => {
                return Err(format!(
                    "the document has several operations of that name: say which, as `{}` or `{}`",
                    whole(a),
                    whole(b)
                ))
            }
        }
    }
    let known: Vec<String> = (all.iter())
        .map(|o| match o.id.is_empty() {
            true => whole(o),
            false => o.id.clone(),
        })
        .collect();
    let near = crate::check::near(id, known.iter().map(String::as_str));
    Err(match (known.is_empty(), near.is_empty()) {
        (true, _) => "the document describes no operation (`paths` is empty)".into(),
        (_, false) => format!("the document has no such operation{near}"),
        _ => format!(
            "the document has no such operation. It has {}{}",
            known[..known.len().min(10)].join(", "),
            if known.len() > 10 { ", …" } else { "" }
        ),
    })
}

/// The tool of what was written for one operation.
fn tool(made: &File) -> &ApiTool {
    &made.tools[0].apis[0]
}

/// Where an input of an operation goes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Goes {
    Path,
    Query,
    Header,
    Cookie,
    /// A field of the body.
    Field,
    /// The whole of it.
    Body,
}

impl Goes {
    fn said(self) -> &'static str {
        match self {
            Goes::Path => "in its path",
            Goes::Query => "in its query",
            Goes::Header => "as a header",
            Goes::Cookie => "as a cookie",
            Goes::Field => "in its body",
            Goes::Body => "as its body",
        }
    }
}

fn goes(t: &ApiTool, name: &str) -> Goes {
    let in_path = t.holes().unwrap_or_default();
    match t.sent(name) {
        _ if in_path.iter().any(|h| h.name == name && h.in_query()) => Goes::Query,
        _ if in_path.iter().any(|h| h.name == name) => Goes::Path,
        Some((Place::Header | Place::Headers, _)) => Goes::Header,
        Some((Place::Query | Place::Queries, _)) => Goes::Query,
        Some((Place::Cookie, _)) => Goes::Cookie,
        _ if t.whole.as_deref() == Some(name) => Goes::Body,
        _ if t.whole.is_some() || t.bodiless() => Goes::Query,
        _ => Goes::Field,
    }
}

/// What the service calls it.
fn called<'a>(t: &'a ApiTool, name: &'a str) -> &'a str {
    t.sent(name).map_or(name, |(_, c)| c)
}

fn may_miss(t: &ApiTool, name: &str) -> bool {
    let ty = t.inputs.iter().find(|(n, _)| n == name).map(|(_, ty)| ty);
    matches!(ty, Some(Type::Optional(_))) || t.optional.iter().any(|n| n == name)
}

impl Read {
    /// Makes of a tool that names an operation the request it stands for.
    /// `where_to`: what the addresses of the service and of its sign-in are
    /// filled in with, which is none of the operation's.
    pub fn resolve(&self, t: &mut ApiTool, where_to: &[String]) {
        let of_url = |n: &String| where_to.contains(n) && t.sent(n).is_none();
        if t.method != Operation::WORD {
            return;
        }
        let id = t.path.clone();
        let mut op = Operation {
            id: id.clone(),
            ..Default::default()
        };
        let made = match self.calls.get(&id) {
            Some(Ok(made)) => made.clone(),
            Some(Err(why)) => {
                op.wrong.push(why.clone());
                t.operation = Some(Box::new(op));
                return;
            }
            None => return,
        };
        let its = tool(&made);
        if t.form.is_some() || t.parts {
            op.wrong.push(
                "the document says how its body is written: leave `as form` and `as parts` out"
                    .into(),
            );
        }
        // Whose is whose: first those of one name, then those the service
        // calls so, for an `id` may be in the path and another in the body.
        let fits = |n: &str, m: &str, way: usize| {
            let by = called(its, m);
            let (place, c) = match t.sent(n) {
                Some((place, c)) => (place, c),
                None => (Place::Own, n),
            };
            let there = match place {
                Place::Own => true,
                Place::Query => goes(its, m) == Goes::Query,
                Place::Header => goes(its, m) == Goes::Header,
                Place::Cookie => goes(its, m) == Goes::Cookie,
                // More than the document says.
                Place::Queries | Place::Headers => false,
            };
            there
                && match way {
                    0 => m == n && (m == c || by == c),
                    1 => by == c,
                    _ => m == c || snake(by) == c,
                }
        };
        for way in 0..3 {
            for (n, _) in &t.inputs {
                if t.whole.as_ref() == Some(n)
                    || of_url(n)
                    || t.told(n)
                    || op.pairs.iter().any(|(x, _)| x == n)
                {
                    continue;
                }
                let free = |m: &&(String, Type)| {
                    fits(n, &m.0, way) && !op.pairs.iter().any(|(_, x)| *x == m.0)
                };
                if let Some((m, _)) = its.inputs.iter().find(free) {
                    op.pairs.push((n.clone(), m.clone()));
                }
            }
        }
        let mut lost: Vec<&str> = vec![];
        for (n, _) in &t.inputs {
            if t.whole.as_ref() == Some(n)
                || of_url(n)
                || t.told(n)
                || op.pairs.iter().any(|(x, _)| x == n)
            {
                continue;
            }
            let of = its.inputs.iter().map(|(m, _)| m.as_str());
            match of.into_iter().find(|m| (0..3).any(|way| fits(n, m, way))) {
                Some(m) => op.wrong.push(format!(
                    "`{n}`: another of its inputs is the operation's `{}` already",
                    called(its, m)
                )),
                None => lost.push(n),
            }
        }
        // In the order the program has them.
        let place = |n: &str| t.inputs.iter().position(|(x, _)| x == n);
        op.pairs.sort_by_key(|(n, _)| place(n));
        let body = its.inputs.iter().map(|(m, _)| m.as_str());
        let body: Vec<&str> = body
            .filter(|m| matches!(goes(its, m), Goes::Field | Goes::Body))
            .collect();
        let mut whole = t.whole.clone();
        // A body that has one shape and no fields to name is the one input
        // that is nothing else.
        if let (None, Some(b), [one]) = (&whole, &its.whole, &lost[..]) {
            if !op.pairs.iter().any(|(_, m)| m == b) {
                whole = Some(one.to_string());
                lost.clear();
            }
        }
        if let (None, Some(b)) = (&whole, &its.whole) {
            whole = (op.pairs.iter().find(|(_, m)| m == b)).map(|(n, _)| n.clone());
        }
        for n in lost {
            let names = || its.inputs.iter().map(|(m, _)| called(its, m));
            let near = crate::check::near(n, names());
            let near = match (near.is_empty(), its.inputs.is_empty()) {
                (_, true) => ". It takes nothing".to_string(),
                (true, _) => format!(". It takes {}", names().collect::<Vec<_>>().join(", ")),
                _ => near,
            };
            op.wrong
                .push(format!("`{n}`: the operation takes no such input{near}"));
        }
        if let Some(b) = &whole {
            op.pairs.retain(|(n, _)| n != b);
            if body.is_empty() {
                op.wrong
                    .push(format!("`body {b}`: the operation is sent no body"));
            } else if its.parts {
                op.wrong.push(format!(
                    "`body {b}`: its body is a form in parts, and each part is an input: {}",
                    body.join(", ")
                ));
            }
        }
        for (m, ty) in &its.inputs {
            // `headers { "X-Run": "run-{id}" }` says a header of the operation.
            let says =
                |h: &String| goes(its, m) == Goes::Header && h.eq_ignore_ascii_case(called(its, m));
            let given = op.pairs.iter().any(|(_, x)| x == m)
                || t.made.iter().any(|h| h.header.as_ref().is_some_and(says))
                || (whole.is_some() && body.contains(&m.as_str()));
            if !given && !may_miss(its, m) {
                op.wrong.push(format!(
                    "the operation needs `{0}` {1}, and the tool has no such input: `{m}: {2}`, or one of its own that says so, `{3}: {2} as \"{0}\"`",
                    called(its, m),
                    goes(its, m).said(),
                    crate::expr::type_name(ty),
                    if m == "id" { "number" } else { "id" },
                ));
            }
        }
        // And how it is asked for.
        t.method = its.method.clone();
        t.path = its.path.clone();
        for (n, m) in &op.pairs {
            t.path = t.path.replace(&format!("{{{m}}}"), &format!("{{{n}}}"));
        }
        t.empty = its.empty;
        // (What a header written out says is text in quotes.)
        t.accept = (its.made.iter())
            .find(|m| m.header.as_deref() == Some("Accept"))
            .and_then(|m| serde_json::from_str(&m.src).ok());
        t.form = its.form;
        t.parts = its.parts;
        t.json = its.json;
        t.xml = its.xml.clone();
        t.media = its.media.clone();
        t.sent_as = (op.pairs.iter())
            .filter_map(|(n, m)| {
                let name = called(its, m);
                let own = (n != name).then_some(Place::Own);
                let place = match goes(its, m) {
                    Goes::Path => return None,
                    Goes::Header => Place::Header,
                    Goes::Cookie => Place::Cookie,
                    Goes::Query if whole.is_none() && !its.bodiless() => Place::Query,
                    _ => own?,
                };
                Some((n.clone(), place, name.to_string()))
            })
            .collect();
        t.whole = whole;
        op.made = Some(made);
        t.operation = Some(Box::new(op));
    }
}

/// Why a tool is not what its operation does. Each reason is one line.
pub fn misfits(f: &File, t: &ApiTool) -> Vec<String> {
    let Some(op) = &t.operation else {
        return vec![];
    };
    let mut out = op.wrong.clone();
    let Some(made) = &op.made else { return out };
    let its = tool(made);
    let new = |giving: bool, line: bool| Fits {
        f,
        made,
        giving,
        line,
        inside: vec![],
    };
    for (n, m) in &op.pairs {
        let find = |t: &ApiTool, n: &str| -> Option<Type> {
            let of = t.inputs.iter().find(|(x, _)| x == n);
            of.map(|(_, ty)| ty.clone())
        };
        let (Some(ty), Some(doc)) = (find(t, n), find(its, m)) else {
            continue;
        };
        let place = goes(its, m);
        if matches!(ty, Type::Optional(_)) && !may_miss(its, m) {
            out.push(format!(
                "`{n}` may be none, and the operation needs its `{}`",
                called(its, m)
            ));
        }
        let line = !matches!(place, Goes::Field | Goes::Body) || its.form.is_some() || its.parts;
        if let Err(why) = new(true, line).one(&ty, &doc) {
            // Several in one text, as a query may hold them.
            let joined = (its.about.iter().find(|(x, _)| x == m))
                .and_then(|(_, says)| says.split_once("Several, with "))
                .and_then(|(_, by)| by.split_once(" between them"))
                .map(|(by, _)| by)
                .filter(|_| matches!(f.solid(&ty), Type::List(_)) && *doc.solid() == Type::Text);
            out.push(match joined {
                Some(by) => format!(
                    "`{n}`: in the document it is one text, with {by} between the values: write it `{n}: Text`, and give it `{n}.join(\"{}\")`",
                    match by { "spaces" => " ", "commas" => ",", _ => "|" }
                ),
                None => format!("`{n}`: in the document it {why}"),
            });
        }
    }
    if let Some(b) = &t.whole {
        let ty = t.inputs.iter().find(|(n, _)| n == b).map(|(_, ty)| ty);
        let why = match (ty, &its.whole) {
            (None, _) => None,
            (Some(ty), Some(m)) => {
                let doc = its.inputs.iter().find(|(n, _)| n == m).map(|(_, ty)| ty);
                doc.and_then(|doc| new(true, false).one(ty, doc).err())
            }
            // Its fields, as the operation has them.
            (Some(ty), None) => {
                let fields: Vec<(String, Type)> = (its.inputs.iter())
                    .filter(|(m, _)| goes(its, m) == Goes::Field)
                    .map(|(m, ty)| {
                        let ty = match may_miss(its, m) {
                            true => Type::Optional(Box::new(ty.solid().clone())),
                            false => ty.clone(),
                        };
                        (called(its, m).to_string(), ty)
                    })
                    .collect();
                new(true, its.form.is_some())
                    .record(ty.solid(), &fields)
                    .err()
            }
        };
        out.extend(why.map(|why| format!("`{b}`: in the document it {why}")));
    }
    let read = crate::endpoint::gives_reply(t.output.as_ref());
    if let (Some(ty), Some(doc), false) = (&t.output, &its.output, read) {
        let solid = ty.solid();
        // An answer can always be read as it came, or kept in a file.
        if *solid != Type::Text && !crate::sent::is_file(solid) {
            if let Err(why) = new(false, false).one(ty, doc) {
                out.push(format!("what it answers {why}"));
            }
        }
    }
    out
}

/// Whether a type of the program is that of the one answer of `made`.
pub(crate) fn answer_fits(f: &File, made: &File, ty: &Type, giving: bool) -> Result<(), String> {
    let Some(doc) = &tool(made).output else {
        return Ok(());
    };
    let mut fits = Fits {
        f,
        made,
        giving,
        line: false,
        inside: vec![],
    };
    if giving && matches!(ty, Type::Optional(_)) && !matches!(doc, Type::Optional(_)) {
        return Err("is always there, and this may be none".into());
    }
    fits.one(ty, doc)
}

struct Fits<'a> {
    f: &'a File,
    made: &'a File,
    /// The program gives it; else it is given it.
    giving: bool,
    /// It is sent as one line of text: a number is as good as its digits.
    line: bool,
    /// The types that are being held to each other already.
    inside: Vec<(String, String)>,
}

fn decl<'a>(f: &'a File, ty: &Type) -> Option<&'a TypeDecl> {
    match f.under(ty) {
        Type::Named(n) => f.type_decl(n),
        _ => None,
    }
}

fn is_record(d: &TypeDecl) -> bool {
    d.choices.is_empty() && d.variants.is_empty() && d.held.is.is_none()
}

fn list_of(all: &[String]) -> String {
    let some: Vec<&str> = all.iter().take(12).map(String::as_str).collect();
    format!(
        "{}{}",
        some.join(", "),
        if all.len() > 12 { ", …" } else { "" }
    )
}

impl Fits<'_> {
    fn said(&self, doc: &Type) -> String {
        match decl(self.made, doc) {
            Some(d) if !d.choices.is_empty() => {
                let all: Vec<String> = d.choices.iter().map(|w| format!("\"{w}\"")).collect();
                format!("one of {}", list_of(&all))
            }
            Some(d) => {
                let all: Vec<String> = d.fields.iter().map(|(n, _)| n.clone()).collect();
                format!("a record of {}", list_of(&all))
            }
            None => match doc {
                Type::List(i) => format!("a list, of which each is {}", self.said(i.solid())),
                Type::Map(i) => format!("a map, of which each is {}", self.said(i.solid())),
                ty => format!("`{}`", crate::expr::type_name(ty)),
            },
        }
    }

    fn one(&mut self, ty: &Type, doc: &Type) -> Result<(), String> {
        let (ty, doc) = (self.f.solid(ty), self.made.solid(doc));
        if *ty == Type::Json || *doc == Type::Json {
            return Ok(());
        }
        let not = || {
            Err(format!(
                "is {}, not `{}`",
                self.said(doc),
                crate::expr::type_name(ty)
            ))
        };
        match (ty, doc) {
            (Type::List(a), Type::List(b)) => {
                return self
                    .one(a, b)
                    .map_err(|why| format!("is a list, of which each {why}"))
            }
            (Type::Map(a), Type::Map(b)) => {
                return self
                    .one(a, b)
                    .map_err(|why| format!("is a map, of which each {why}"))
            }
            _ => {}
        }
        let (own, its) = (decl(self.f, ty), decl(self.made, doc));
        if own.is_some_and(|d| !d.variants.is_empty()) {
            return Ok(());
        }
        let words = |d: Option<&TypeDecl>| d.map(|d| d.choices.clone()).filter(|c| !c.is_empty());
        match (words(own), words(its)) {
            (Some(own), Some(its)) => {
                let (few, many) = match self.giving {
                    true => (&own, &its),
                    false => (&its, &own),
                };
                let Some(odd) = few.iter().find(|w| !many.contains(w)) else {
                    return Ok(());
                };
                let name = crate::expr::type_name(ty);
                return Err(match self.giving {
                    true => format!("is {}, and `{name}` has \"{odd}\"", self.said(doc)),
                    false => format!("may be \"{odd}\" too, which `{name}` has not"),
                });
            }
            (Some(_), None) => return if *doc == Type::Text { Ok(()) } else { not() },
            (None, Some(its)) => {
                // A few words are a text to who reads them, and a text is not
                // one of a few to who is sent it.
                return match (ty, self.giving) {
                    (Type::Text, false) => Ok(()),
                    (Type::Text, true) => {
                        let all: Vec<String> = its.iter().map(|w| format!("\"{w}\"")).collect();
                        Err(format!(
                            "is {}, not any `Text`: a type of those words says it, `type Kind = {}`",
                            self.said(doc),
                            all.iter().take(3).cloned().collect::<Vec<_>>().join(" | ")
                        ))
                    }
                    _ => not(),
                };
            }
            _ => {}
        }
        if let Some(its) = its.filter(|d| is_record(d)) {
            if matches!(ty, Type::Map(_)) {
                return Ok(());
            }
            let Some(own) = own else { return not() };
            let here = (own.name.clone(), its.name.clone());
            if self.inside.contains(&here) {
                return Ok(());
            }
            self.inside.push(here);
            let said = self.record(ty, &its.fields);
            self.inside.pop();
            return said;
        }
        if let (Some(own), Type::Map(of)) = (own.filter(|d| is_record(d)), doc) {
            for (n, ty) in &own.fields {
                self.one(ty, of)
                    .map_err(|why| format!("is a map, and `{}.{n}` {why}", own.name))?;
            }
            return Ok(());
        }
        let file = crate::sent::is_file(ty);
        let fine = match doc {
            Type::Text | Type::Url => match ty {
                Type::Text | Type::Url | Type::Money | Type::Duration => true,
                Type::Int | Type::Number | Type::Bool => self.line && self.giving,
                _ => false,
            },
            Type::Int => *ty == Type::Int || (*ty == Type::Number && !self.giving),
            Type::Number => *ty == Type::Number || (*ty == Type::Int && self.giving),
            Type::Bool => *ty == Type::Bool,
            d if crate::sent::is_file(d) => file,
            _ => false,
        };
        if fine {
            return Ok(());
        }
        not()
    }

    /// A type of the program's against the fields the document has.
    fn record(&mut self, ty: &Type, fields: &[(String, Type)]) -> Result<(), String> {
        if matches!(ty, Type::Json | Type::Map(_)) {
            return Ok(());
        }
        let names: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
        let Some(d) = decl(self.f, ty).filter(|d| is_record(d)) else {
            return Err(format!(
                "is a record of {}, not `{}`",
                list_of(&names),
                crate::expr::type_name(ty)
            ));
        };
        let name = crate::expr::type_name(ty);
        for (n, own) in &d.fields {
            let Some((_, doc)) = fields.iter().find(|(x, _)| x == n) else {
                let near = crate::check::near(n, names.iter().map(String::as_str));
                let near = match near.is_empty() {
                    true => format!(". It has {}", list_of(&names)),
                    false => near,
                };
                return Err(format!("has no field `{n}`, and `{name}` does{near}"));
            };
            // What the program holds of a type always has what has a
            // default; an answer may leave it out.
            let must = !matches!(doc, Type::Optional(_));
            let usual = !self.giving && d.may_leave(n, own);
            if usual && !must && !matches!(own, Type::Optional(_)) {
                self.one(own, doc.solid())
                    .map_err(|why| format!("has a field `{n}` that {why}"))?;
                continue;
            }
            if self.giving && must && matches!(own, Type::Optional(_)) {
                return Err(format!("needs its `{n}`, and `{name}.{n}` may be none"));
            }
            self.one(own, doc)
                .map_err(|why| format!("has a field `{n}` that {why}"))?;
        }
        let needed = |(n, ty): &&(String, Type)| {
            !matches!(ty, Type::Optional(_)) && !d.fields.iter().any(|(x, _)| x == n)
        };
        if let Some((n, _)) = fields.iter().find(needed).filter(|_| self.giving) {
            return Err(format!("needs a field `{n}`, and `{name}` has none"));
        }
        Ok(())
    }
}
