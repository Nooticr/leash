//! What a service that speaks gRPC says of itself, in its `.proto`: which
//! calls there are, what each is given and what it answers.
//!
//! The file is read each time the program is, with those it imports, and is
//! part of its plan. A tool that is one of its calls is held to it before
//! anything runs (`fits`), and what a program gives and is given goes between
//! the program's values and the bytes of a message here (`encoded`, `read`).

use crate::ast::{File, Type};
use crate::real::Real as _;
use prost_reflect::prost::Message;
use prost_reflect::{
    Cardinality, DescriptorPool, DynamicMessage, FieldDescriptor, Kind, MessageDescriptor,
    MethodDescriptor,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub mod document;

/// A `.proto` that was read, with what it imports.
#[derive(Clone)]
pub struct Read {
    pool: DescriptorPool,
    /// The name the file has among them.
    main: String,
    /// The program's own files that were read, and what is in each.
    pub files: Vec<(PathBuf, String)>,
}

impl std::fmt::Debug for Read {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Read({})", self.main)
    }
}

/// How a call is made, by its `rpc` line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Streams {
    /// It is given several messages, one after another.
    pub sent: bool,
    /// It answers several.
    pub got: bool,
}

/// Finds the files an `import` names: from the folder the first one is in,
/// and from each above it, as far as the program's own.
struct Finder {
    main: (String, PathBuf),
    /// Where the first one was read, when that is an address.
    base: Option<String>,
    dirs: Vec<PathBuf>,
    root: PathBuf,
    found: Arc<Mutex<Vec<(String, PathBuf, String)>>>,
}

/// How long a `.proto` may be: none is written by hand that long.
const MOST: u64 = 8 * 1024 * 1024;

impl Finder {
    fn open(&self, name: &str, path: &Path) -> Result<protox::file::File, protox::Error> {
        let real = path
            .real()
            .ok()
            .filter(|p| p.starts_with(&self.root) || crate::documents::keeps(p))
            .filter(|p| p.is_file())
            .ok_or_else(|| protox::Error::file_not_found(name))?;
        let long = std::fs::metadata(&real).map(|m| m.len()).unwrap_or(0);
        if long > MOST {
            return Err(protox::Error::new(format!("{name} is longer than 8 MB")));
        }
        let text = crate::documents::text(&real).map_err(protox::Error::new)?;
        let mut found = self.found.lock().unwrap_or_else(|e| e.into_inner());
        if found.len() >= 500 {
            return Err(protox::Error::new("it imports more than 500 files"));
        }
        found.push((name.to_string(), real, text.clone()));
        protox::file::File::from_source(name, &text)
    }
}

impl protox::file::FileResolver for Finder {
    fn open_file(&self, name: &str) -> Result<protox::file::File, protox::Error> {
        if name == self.main.0 {
            return self.open(name, &self.main.1);
        }
        let fetched = self
            .base
            .iter()
            .flat_map(|b| crate::documents::above(b, name));
        for a in fetched {
            if let Ok(p) = crate::documents::place(&a) {
                return self.open(name, &p);
            }
        }
        for d in &self.dirs {
            match self.open(name, &d.join(name)) {
                Err(e) if e.is_file_not_found() => continue,
                other => return other,
            }
        }
        protox::file::GoogleFileResolver::new().open_file(name)
    }
}

/// What a `.proto` imports, but for what comes with every compiler.
pub fn imports(text: &str) -> Vec<String> {
    let Ok(f) = protox::file::File::from_source("x.proto", text) else {
        return vec![];
    };
    let all = f.file_descriptor_proto().dependency.iter();
    all.filter(|n| !n.starts_with("google/protobuf/"))
        .cloned()
        .collect()
}

/// Why a text is no `.proto`, if so.
pub fn wrong(text: &str) -> Option<String> {
    let read = protox::file::File::from_source("x.proto", text);
    read.err()
        .map(|e| crate::expr::short(&e.to_string().into(), 200).to_string())
}

/// Reads the `.proto` a program names. `dir` is the folder of the file that
/// names it, and nothing outside `root` is read.
pub fn read(path: &str, dir: &Path, root: &Path) -> Result<Read, String> {
    let far = crate::documents::is_address(path);
    let at = match far {
        true => crate::documents::place(path)?,
        false => dir.join(path),
    };
    let real = at.real().map_err(|e| format!("{path}: {e}"))?;
    let root = root.real().unwrap_or_else(|_| root.to_path_buf());
    if !real.starts_with(&root) && !far {
        return Err(format!("{path} is outside the program's directory"));
    }
    if !path.ends_with(".proto") {
        return Err(format!(
            "{path} is no `.proto`: that is the file in which a gRPC service says which calls it has"
        ));
    }
    let own = real.parent().unwrap_or(&root).to_path_buf();
    let dirs: Vec<PathBuf> = own
        .ancestors()
        .take_while(|d| d.starts_with(&root))
        .map(Path::to_path_buf)
        .collect();
    // By its path in the program, which no `import` of another can be taken
    // for by mistake but one that means it.
    let main = real.strip_prefix(&root).unwrap_or(&real);
    let main = match far {
        true => path.split_once("://").map_or(path, |(_, p)| p).to_string(),
        false => main.to_string_lossy().replace('\\', "/"),
    };
    let at_address = crate::documents::base_of(&real).filter(|_| far);
    let found = Arc::new(Mutex::new(vec![]));
    let mut all = protox::Compiler::with_file_resolver(Finder {
        main: (main.clone(), real),
        dirs: if far { vec![] } else { dirs },
        base: at_address,
        root,
        found: found.clone(),
    });
    // (With where everything stands in it: what its comments say is told.)
    all.include_source_info(true);
    let read = all.open_file(&main).map(|_| ()).map_err(|e| {
        let found = found.lock().unwrap_or_else(|e| e.into_inner());
        said(&e, &found)
    });
    read?;
    let files = std::mem::take(&mut *found.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(Read {
        pool: all.descriptor_pool(),
        main,
        files: files.into_iter().map(|(_, p, t)| (p, t)).collect(),
    })
}

/// What is wrong with a file, and where.
fn said(e: &protox::Error, found: &[(String, PathBuf, String)]) -> String {
    use miette::Diagnostic;
    let what = e.to_string();
    let file = e.file().unwrap_or_default();
    let text = found.iter().find(|(n, ..)| n == file).map(|(.., t)| t);
    let first = e.labels().and_then(|mut l| l.next());
    let line = match (text, first) {
        (Some(t), Some(l)) => t
            .get(..l.offset().min(t.len()))
            .map(|before| before.matches('\n').count() + 1),
        _ => None,
    };
    let missing = what
        .strip_prefix("import '")
        .and_then(|w| w.strip_suffix("' not found"));
    let what = match missing {
        Some(name) => format!(
            "it imports \"{name}\", which is not in the program's folder: put that file there under the same path, beside this one or in a folder above it{}",
            match name.starts_with("google/") {
                true => ". (Google's own are in the Python package `googleapis-common-protos`)",
                false => "",
            }
        ),
        // (It may repeat what it read, however long that is.)
        None if what.chars().count() > 300 => {
            format!("{}…", what.chars().take(300).collect::<String>())
        }
        None => what,
    };
    match line {
        Some(n) => format!("{file}:{n}: {what}"),
        None if file.is_empty() || what.contains(file) => what,
        None => format!("{file}: {what}"),
    }
}

impl Read {
    /// The calls of the services of the file itself, in order.
    pub fn methods(&self) -> Vec<MethodDescriptor> {
        let file = self.pool.get_file_by_name(&self.main);
        let own: Vec<_> = (file.iter().flat_map(|f| f.services()))
            .flat_map(|s| s.methods().collect::<Vec<_>>())
            .collect();
        match own.is_empty() {
            false => own,
            // One that only gathers others by `import`.
            true => (self.pool.services())
                .flat_map(|s| s.methods().collect::<Vec<_>>())
                .collect(),
        }
    }

    /// The call a tool names: `"shop.v1.Orders/GetOrder"`.
    pub fn method(&self, path: &str) -> Option<MethodDescriptor> {
        let (service, name) = path.trim_start_matches('/').split_once('/')?;
        let s = self.pool.get_service_by_name(service)?;
        let found = s.methods().find(|m| m.name() == name);
        found
    }

    /// Why there is no such call, and which one may be meant.
    fn none_such(&self, path: &str) -> String {
        let all: Vec<String> = self.methods().iter().map(path_of).collect();
        let own = path.trim_start_matches('/');
        // By the name of the call alone, or of its service without the package.
        let same: Vec<&String> = all
            .iter()
            .filter(|a| a.ends_with(&format!("/{own}")) || a.ends_with(&format!(".{own}")))
            .collect();
        if let [one] = same[..] {
            return format!("the call is \"{one}\", with its package and its service");
        }
        let near = crate::check::near(own, all.iter().map(String::as_str));
        match (all.is_empty(), near.is_empty()) {
            (true, _) => "it has no `service`".into(),
            (_, false) => format!("it has no such call{near}"),
            _ => {
                let some: Vec<&str> = all.iter().take(12).map(String::as_str).collect();
                let more = if all.len() > 12 { ", …" } else { "" };
                format!("it has no such call. It has {}{more}", some.join(", "))
            }
        }
    }

    /// Whether what a tool takes and answers is what the call does. Each
    /// reason why not is one line.
    /// `aside`: whether an input is none of the message's: it says where the
    /// call is signed in to.
    pub fn fits(
        &self,
        f: &File,
        t: &crate::ast::ApiTool,
        aside: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let Some(m) = self.method(&t.path) else {
            return vec![format!("rpc \"{}\": {}", t.path, self.none_such(&t.path))];
        };
        let mut out = vec![];
        let takes = m.input();
        let several = m.is_client_streaming();
        let one = takes.full_name().to_string();
        match &t.whole {
            None if several => out.push(format!(
                "the call is given several `{one}`, one after another: `body NAME`, where `NAME` is an input that is a list of them"
            )),
            Some(b) => {
                let ty = t.inputs.iter().find(|(n, _)| n == b).map(|(_, ty)| ty);
                let item = match (ty, several) {
                    (Some(Type::List(i)), true) => Some(&**i),
                    (Some(other), true) => {
                        out.push(format!(
                            "the call is given several `{one}`, one after another, so `{b}` is a list of them, not `{}`",
                            crate::expr::type_name(other)
                        ));
                        None
                    }
                    (ty, _) => ty,
                };
                if let Some(ty) = item {
                    let mut w = Fits { f, giving: true, inside: vec![] };
                    if let Err(why) = w.message(ty, &takes) {
                        out.push(format!("`{b}`: {why}"));
                    }
                }
            }
            None => {
                for (n, ty) in &t.inputs {
                    let called = match t.sent(n) {
                        Some((crate::ast::Place::Own, c)) => c,
                        Some(_) => continue,
                        None if aside(n) => continue,
                        None => n,
                    };
                    let Some(field) = takes.get_field_by_name(called) else {
                        out.push(format!("`{n}`: {}", no_field(&takes, called)));
                        continue;
                    };
                    let mut w = Fits { f, giving: true, inside: vec![] };
                    if let Err(why) = w.field(ty, &field) {
                        out.push(format!("`{n}`: {why}"));
                    }
                }
            }
        }
        let sent = |field: &FieldDescriptor| {
            t.whole.is_some()
                || (t.inputs.iter()).any(|(n, _)| match t.sent(n) {
                    Some((crate::ast::Place::Own, c)) => c == field.name(),
                    Some(_) => false,
                    None => n == field.name(),
                })
        };
        for field in takes
            .fields()
            .filter(|x| x.cardinality() == Cardinality::Required)
        {
            if !sent(&field) {
                out.push(format!(
                    "`{one}` must have a `{}` ({}), and the tool has no such input",
                    field.name(),
                    kind_said(&field.kind())
                ));
            }
        }
        if let Some(ty) = &t.output {
            let gives = m.output();
            let one = gives.full_name().to_string();
            let mut w = Fits {
                f,
                giving: false,
                inside: vec![],
            };
            let why = match (ty.solid(), m.is_server_streaming()) {
                (Type::Json, _) => None,
                (Type::List(i), true) => w.message(i, &gives).err(),
                (other, true) => Some(format!(
                    "the call answers several `{one}`, one after another: `-> List<...>`, not `{}`",
                    crate::expr::type_name(other)
                )),
                (Type::List(_), false) if gives.full_name() != "google.protobuf.ListValue" => Some(
                    format!("the call answers one `{one}`: a list it holds is a field of it"),
                ),
                (ty, false) => w.message(ty, &gives).err(),
            };
            out.extend(why.map(|why| format!("what it answers: {why}")));
        }
        out
    }
}

/// The name a tool calls it by.
pub fn path_of(m: &MethodDescriptor) -> String {
    format!("{}/{}", m.parent_service().full_name(), m.name())
}

pub fn streams(m: &MethodDescriptor) -> Streams {
    Streams {
        sent: m.is_client_streaming(),
        got: m.is_server_streaming(),
    }
}

fn no_field(m: &MessageDescriptor, name: &str) -> String {
    // The JSON of a message writes them another way.
    if let Some(f) = m.fields().find(|f| f.json_name() == name) {
        return format!("the field of `{}` is `{}`", m.full_name(), f.name());
    }
    let names: Vec<String> = m.fields().map(|f| f.name().to_string()).collect();
    let near = crate::check::near(name, names.iter().map(String::as_str));
    let has = match (names.is_empty(), near.is_empty()) {
        (true, _) => ". It has none".to_string(),
        (_, true) => {
            let some: Vec<&str> = names.iter().take(12).map(String::as_str).collect();
            format!(
                ". It has {}{}",
                some.join(", "),
                if names.len() > 12 { ", …" } else { "" }
            )
        }
        _ => near,
    };
    format!("`{}` has no field `{name}`{has}", m.full_name())
}

/// What stands in a `.proto`, in the words of a program.
fn kind_said(k: &Kind) -> String {
    match k {
        Kind::Double | Kind::Float => "`Number`".into(),
        Kind::Bool => "`Bool`".into(),
        Kind::String => "`Text`".into(),
        Kind::Bytes => "bytes: a `Text` in base64".into(),
        Kind::Enum(e) => {
            let words: Vec<String> = (e.values().take(8))
                .map(|v| format!("\"{}\"", v.name()))
                .collect();
            format!(
                "one of {}{}: a `Text`, or a type of those words",
                words.join(", "),
                if e.values().len() > 8 { ", …" } else { "" }
            )
        }
        Kind::Message(m) => match known(m) {
            Some(Known::Time) => "a time as a `Text`: \"2026-05-01T09:00:00Z\"".into(),
            Some(Known::Span) => "a `Duration`, or a `Text` that writes one: \"1.5s\"".into(),
            Some(Known::Mask) => "names of fields as a `Text`: \"name,address\"".into(),
            Some(Known::One(k)) => format!("{}, or none", kind_said(&k)),
            Some(Known::List) => "a list of anything: `List<Json>`".into(),
            Some(Known::Any | Known::Struct) => "anything: `Json`".into(),
            Some(Known::Empty) => "nothing".into(),
            None => format!("a `{}`: a record of its fields, or `Json`", m.full_name()),
        },
        _ => "`Int`".into(),
    }
}

/// The messages that every service shares, which JSON writes in a way of
/// their own.
enum Known {
    Time,
    Span,
    Mask,
    One(Kind),
    List,
    Any,
    Struct,
    Empty,
}

fn known(m: &MessageDescriptor) -> Option<Known> {
    Some(match m.full_name().strip_prefix("google.protobuf.")? {
        "Timestamp" => Known::Time,
        "Duration" => Known::Span,
        "FieldMask" => Known::Mask,
        "Struct" => Known::Struct,
        "Value" | "Any" => Known::Any,
        "ListValue" => Known::List,
        "Empty" => Known::Empty,
        "DoubleValue" | "FloatValue" | "Int64Value" | "UInt64Value" | "Int32Value"
        | "UInt32Value" | "BoolValue" | "StringValue" | "BytesValue" => {
            Known::One(m.get_field_by_name("value")?.kind())
        }
        _ => return None,
    })
}

struct Fits<'a> {
    f: &'a File,
    /// The program gives it; else it is given it.
    giving: bool,
    /// The types that are being held to a message already.
    inside: Vec<(String, String)>,
}

impl Fits<'_> {
    fn field(&mut self, ty: &Type, field: &FieldDescriptor) -> Result<(), String> {
        let ty = ty.solid();
        if *ty == Type::Json {
            return Ok(());
        }
        let not = |what: String| Err(format!("is {what}, not `{}`", crate::expr::type_name(ty)));
        if field.is_map() {
            let Kind::Message(entry) = field.kind() else {
                return Ok(());
            };
            let of = entry.map_entry_value_field().kind();
            return match ty {
                Type::Map(v) => self
                    .one(v, &of)
                    .map_err(|why| format!("a value of it {why}")),
                _ => not(format!("a map, `Map<Text, ...>`, of {}", kind_said(&of))),
            };
        }
        if field.is_list() {
            return match ty {
                Type::List(i) => {
                    (self.one(i, &field.kind())).map_err(|why| format!("each of the list {why}"))
                }
                _ => not(format!(
                    "a list, `List<...>`, of {}",
                    kind_said(&field.kind())
                )),
            };
        }
        self.one(ty, &field.kind())
    }

    fn one(&mut self, ty: &Type, kind: &Kind) -> Result<(), String> {
        let named = |t: &Type| match t.solid() {
            Type::Named(n) => self.f.type_decl(n),
            _ => None,
        };
        // Those that `| Text` ends too: each is meant to be a word of it.
        let open = named(ty).filter(|d| !d.held.known.is_empty());
        let ty = self.f.solid(ty);
        let words = named(ty).filter(|d| !d.choices.is_empty()).or(open);
        let fine = match (kind, ty) {
            (_, Type::Json) => true,
            (Kind::Double | Kind::Float, Type::Number) => true,
            (Kind::Double | Kind::Float, Type::Int) => self.giving,
            (Kind::Bool, Type::Bool) => true,
            (Kind::String, Type::Text | Type::Url) => true,
            (Kind::String, _) if words.is_some() => true,
            (Kind::Bytes, Type::Text) => true,
            (Kind::Bytes, t) if crate::sent::is_file(t) => self.giving,
            (Kind::Enum(_), Type::Text) if words.is_none() => true,
            (Kind::Enum(e), _) if words.is_some() => {
                let odd = (words
                    .iter()
                    .flat_map(|d| d.choices.iter().chain(&d.held.known)))
                .find(|w| e.get_value_by_name(w).is_none());
                if let Some(w) = odd {
                    let all: Vec<String> = e.values().map(|v| v.name().to_string()).collect();
                    let near = crate::check::near(w, all.iter().map(String::as_str));
                    let near = match near.is_empty() {
                        true => format!(": it has {}", all.join(", ")),
                        false => near,
                    };
                    return Err(format!("\"{w}\" is no word of `{}`{near}", e.full_name()));
                }
                true
            }
            (Kind::Message(m), _) => return self.message(ty, m),
            (Kind::Double | Kind::Float | Kind::Bool | Kind::String | Kind::Bytes, _) => false,
            (Kind::Enum(_), _) => false,
            // What is left counts.
            (_, Type::Int) => true,
            (_, Type::Number) => !self.giving,
            _ => false,
        };
        match fine {
            true => Ok(()),
            false => Err(format!(
                "is {}, not `{}`",
                kind_said(kind),
                crate::expr::type_name(ty)
            )),
        }
    }

    fn message(&mut self, ty: &Type, m: &MessageDescriptor) -> Result<(), String> {
        let ty = ty.solid();
        if *ty == Type::Json {
            return Ok(());
        }
        let not = || {
            Err(format!(
                "is {}, not `{}`",
                kind_said(&Kind::Message(m.clone())),
                crate::expr::type_name(ty)
            ))
        };
        let own = match ty {
            Type::Named(n) => self.f.type_decl(n),
            _ => None,
        };
        let record = own.filter(|d| d.choices.is_empty() && d.variants.is_empty());
        match known(m) {
            Some(Known::Span) if *ty == Type::Duration => return Ok(()),
            Some(Known::Time | Known::Span | Known::Mask) => {
                return if *ty == Type::Text { Ok(()) } else { not() }
            }
            Some(Known::One(k)) => return self.one(ty, &k),
            Some(Known::List) => {
                return if matches!(ty, Type::List(_)) {
                    Ok(())
                } else {
                    not()
                }
            }
            // Its fields are the caller's business.
            Some(Known::Struct) => {
                return if matches!(ty, Type::Map(_)) || record.is_some() {
                    Ok(())
                } else {
                    not()
                }
            }
            Some(Known::Any) => return Ok(()),
            Some(Known::Empty) => return not(),
            None => {}
        }
        let Some(d) = record else { return not() };
        let here = (d.name.clone(), m.full_name().to_string());
        if self.inside.contains(&here) {
            return Ok(());
        }
        self.inside.push(here);
        let mut why = None;
        for (n, ty) in &d.fields {
            let one = match m.get_field_by_name(n) {
                None => Err(no_field(m, n)),
                Some(field) => self.field(ty, &field).map_err(|w| {
                    format!(
                        "`{}.{n}` {w}",
                        crate::expr::type_name(&Type::Named(d.name.clone()))
                    )
                }),
            };
            if let Err(w) = one {
                why = Some(w);
                break;
            }
        }
        self.inside.pop();
        match why {
            Some(w) => Err(w),
            None => Ok(()),
        }
    }
}

// ---- values ----

/// A message as it goes on the wire, of the fields it is given.
pub fn encoded(m: &MessageDescriptor, v: &Value) -> Result<Vec<u8>, String> {
    let how = prost_reflect::DeserializeOptions::new();
    let mut v = v.clone();
    each(&Kind::Message(m.clone()), &mut v, &in_seconds);
    each(&Kind::Message(m.clone()), &mut v, &as_number);
    DynamicMessage::deserialize_with_options(m.clone(), &v, &how)
        .map(|d| d.encode_to_vec())
        .map_err(|e| format!("`{}`: {e}", m.full_name()))
}

/// A duration in seconds, as it is written there: `1m30s` is `90s`.
fn in_seconds(kind: &Kind, v: &mut Value) {
    let (Kind::Message(m), Value::String(text)) = (kind, v) else {
        return;
    };
    if !matches!(known(m), Some(Known::Span)) {
        return;
    }
    if let Some(ms) = crate::span::own(text).or_else(|| {
        let iso = text.trim_start_matches('-').starts_with('P');
        crate::span::read(text).filter(|_| iso || text.starts_with('-'))
    }) {
        *text = crate::span::as_seconds(ms);
    }
}

/// A word that this `.proto` has no name for goes as the number it came as.
fn as_number(kind: &Kind, v: &mut Value) {
    let (Kind::Enum(e), Value::String(text)) = (kind, &*v) else {
        return;
    };
    if let (None, Ok(n)) = (e.get_value_by_name(text), text.parse::<i32>()) {
        *v = n.into();
    }
}

/// And comes as a text, as every other word of it: `"7"`, where the service
/// has a newer `.proto`.
fn as_word(kind: &Kind, v: &mut Value) {
    if let (Kind::Enum(_), Value::Number(n)) = (kind, &*v) {
        *v = n.to_string().into();
    }
}

/// Does this to each value in a message, by what it is there.
fn each(kind: &Kind, v: &mut Value, does: &dyn Fn(&Kind, &mut Value)) {
    if let Value::Array(all) = v {
        return all.iter_mut().for_each(|x| each(kind, x, does));
    }
    does(kind, v);
    let Kind::Message(m) = kind else { return };
    match v {
        Value::Object(fields) if known(m).is_none() => {
            for (name, x) in fields {
                let field = m
                    .get_field_by_name(name)
                    .or_else(|| m.get_field_by_json_name(name));
                let Some(field) = field else { continue };
                match (field.is_map(), field.kind(), x) {
                    (true, Kind::Message(entry), Value::Object(all)) => {
                        let of = entry.map_entry_value_field().kind();
                        all.values_mut().for_each(|x| each(&of, x, does));
                    }
                    (_, of, x) => each(&of, x, does),
                }
            }
        }
        _ => {}
    }
}

/// A message that came, as the value a program reads: each field under the
/// name the `.proto` gives it, one that was not said as its usual value
/// (0, "", false, an empty list), and one that may be missing not there.
pub fn decoded(m: &MessageDescriptor, bytes: &[u8]) -> Result<Value, String> {
    let odd = |e: String| {
        format!(
            "what it answered is no `{}` as the `.proto` has it: {e}",
            m.full_name()
        )
    };
    let d = DynamicMessage::decode(m.clone(), bytes).map_err(|e| odd(e.to_string()))?;
    let how = prost_reflect::SerializeOptions::new()
        .stringify_64_bit_integers(false)
        .use_proto_field_name(true)
        .skip_default_fields(false);
    // Through its text: `0.1` of four bytes is then `0.1`, not
    // `0.10000000149011612`.
    let mut out = vec![];
    let mut to = serde_json::Serializer::new(&mut out);
    d.serialize_with_options(&mut to, &how)
        .map_err(|e| odd(e.to_string()))?;
    let mut v = serde_json::from_slice(&out).map_err(|e| odd(e.to_string()))?;
    plain(&mut v);
    each(&Kind::Message(m.clone()), &mut v, &as_word);
    Ok(v)
}

/// `1.0` as `1`, as JSON from anywhere else would have it: every number of a
/// `google.protobuf.Struct` is of eight bytes, whole ones too.
fn plain(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            let of = n.as_f64().unwrap_or(0.5);
            if of.fract() == 0.0 && of.abs() < 9.0e15 {
                *v = (of as i64).into();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(plain),
        Value::Object(all) => all.values_mut().for_each(plain),
        _ => {}
    }
}
