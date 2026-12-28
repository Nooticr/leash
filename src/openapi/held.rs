//! `type Pet from "schemas/pet.json"`: a type whose form is kept in a JSON
//! Schema beside the program, in JSON or YAML, and shared with whoever else
//! reads it.
//!
//! The declaration is read as the type it stands for: the fields, what is
//! said of each, and a `require` for each bound, length and pattern. The file
//! is read again each time the program is, and is part of its plan. What a
//! schema can say and a type cannot be held to is no secret: `leash analyze`
//! tells it.

use super::*;
use crate::coded::Wire;
use crate::schema::Schema;
use std::path::PathBuf;
use std::sync::Arc;

/// What a file of the program says of types it reads from elsewhere.
#[derive(Debug, Default)]
pub struct Read {
    /// The source with the types written out, after its own last line.
    pub text: String,
    /// How many lines it had.
    pub lines: usize,
    /// Each type that was written, the line of the declaration it is for, and
    /// where that says it is from.
    pub types: Vec<(String, usize, String)>,
    /// What a type is looser in than its schema, by the declaration's line.
    pub looser: Vec<(usize, String)>,
    /// The files that were read, and what is in them.
    pub files: Vec<(PathBuf, String)>,
    /// How the values of a type go as bytes, where its file says that.
    pub wires: Vec<(String, Arc<Wire>)>,
    /// The schema of each type the program names, whole.
    pub schemas: Vec<(String, Arc<Schema>)>,
    /// The fields of a type that must be there, be it as `null`.
    pub musts: Vec<(String, String)>,
    /// What a field is where nothing says it, as the schema has it
    /// (`type Pet from "pet.json" with defaults`).
    pub usual: Vec<(String, String, Value)>,
}

impl Read {
    /// What was written out is where the program names it, `off` lines from
    /// its start; gives what the types are looser in, and where.
    pub fn put(&self, f: &mut crate::ast::File, off: usize) -> Vec<(usize, String)> {
        let mut rules = HashMap::new();
        for t in &mut f.types {
            let Some((_, line, from)) = self.of(&t.name).filter(|_| t.line - off > self.lines)
            else {
                continue;
            };
            t.line = off + line;
            t.from = Some(from.clone());
            let own = t.name.rsplit("::").next().unwrap_or(&t.name);
            if let Some((_, w)) = self.wires.iter().find(|(n, _)| n == own) {
                f.wires.insert(t.name.clone(), w.clone());
            }
            t.held.whole = (self.schemas.iter())
                .find(|(n, _)| n == own)
                .map(|(_, s)| Arc::clone(s));
            let musts = self.musts.iter().filter(|(n, _)| n == own);
            t.held.must = musts.map(|(_, k)| k.clone()).collect();
            let usual = self.usual.iter().filter(|(n, ..)| n == own);
            t.held.defaults = usual
                .map(|(_, k, v)| (k.clone(), crate::ast::Expr::Lit(v.clone())))
                .collect();
            for g in &mut t.guards {
                g.line = t.line;
                rules.insert(g.rule.clone(), t.line);
            }
        }
        for r in &mut f.rules {
            if let Some(line) = rules.get(&r.name) {
                r.line = *line;
            }
        }
        let looser = self.looser.iter();
        looser.map(|(n, m)| (off + n, m.clone())).collect()
    }

    fn of(&self, name: &str) -> Option<&(String, usize, String)> {
        let own = name.rsplit("::").next().unwrap_or(name);
        self.types.iter().find(|(n, ..)| n == own)
    }
}

/// `type Pet from "schemas/pet.json#/$defs/Pet"`, where it stands. What it is
/// read from may be the schema itself, written in the program.
struct Asked {
    name: String,
    public: bool,
    from: String,
    start: usize,
    end: usize,
    line: usize,
    /// `with defaults`.
    fills: bool,
}

impl Asked {
    /// Whether it is the schema itself: no path begins with a brace or has
    /// two lines.
    fn is_the_schema(&self) -> bool {
        let from = self.from.trim();
        // (A `.proto` on one line is no file's name either.)
        (from.starts_with('{') && !crate::documents::is_address(from))
            || from.contains('\n')
            || from.contains(';')
    }

    /// What is wrong in a schema that stands in the program, at the line of
    /// the program it is on and not of the schema.
    fn place(&self, src: &str, why: String) -> (usize, String) {
        let at = regex::Regex::new(r"(?: at)?(?: byte \d+)? line (\d+) column \d+$");
        let found = at.ok().filter(|_| self.is_the_schema());
        let found = found.and_then(|at| {
            let c = at.captures(&why)?;
            let line: usize = c.get(1)?.as_str().parse().ok()?;
            Some((line, why[..c.get(0)?.start()].to_string()))
        });
        match found {
            Some((line, why)) => {
                // `r"""` stands on a line of its own, before the schema.
                let of = src[self.start..self.end].lines().next().unwrap_or("");
                let first = usize::from(of.trim_end().ends_with("\"\"\""));
                (self.line + first + line - 1, why)
            }
            None => (self.line, why),
        }
    }

    /// What it is read from, as it is told.
    fn shown(&self) -> String {
        match self.is_the_schema() {
            true => "the schema written there".into(),
            false => self.from.clone(),
        }
    }
}

/// The program's file with every `type X from "..."` written out. `dir` is
/// the file's own folder, and nothing outside `root` is read. The error says
/// the line.
pub fn written_out(src: &str, dir: &Path, root: &Path) -> Result<Read, (usize, String)> {
    written(src, dir, Some(root))
}

/// The same of a program that is one text with no folder: a type is read from
/// the schema that stands in it, and one kept in a file is left as it is.
pub fn written_here(src: &str) -> Result<Read, (usize, String)> {
    written(src, Path::new("."), None)
}

fn written(src: &str, dir: &Path, root: Option<&Path>) -> Result<Read, (usize, String)> {
    use crate::lexer::Tok;
    let mut out = Read {
        text: src.to_string(),
        lines: src.lines().count(),
        ..Default::default()
    };
    if !src.contains("from") || !src.contains("type") {
        return Ok(out);
    }
    // A file that cannot be read is said by the parser.
    let Ok(toks) = crate::lexer::lex(src) else {
        return Ok(out);
    };
    let word = |i: usize| match toks.get(i).map(|t| &t.tok) {
        Some(Tok::Ident(w)) => Some(w.as_str()),
        _ => None,
    };
    let mut asked = vec![];
    let mut names = own_types();
    for i in 0..toks.len() {
        if let (Some("type" | "enum" | "trait"), Some(name)) = (word(i), word(i + 1)) {
            names.insert(name.to_string());
        }
        let (Some("type"), Some(name), Some("from")) = (word(i), word(i + 1), word(i + 2)) else {
            continue;
        };
        let from = match toks.get(i + 3).map(|t| &t.tok) {
            Some(Tok::Str(from)) => from.clone(),
            // `from ORDER_SCHEMA`: the address that this variable holds.
            Some(Tok::Ident(v)) if crate::ast::is_variable(v) => format!("{{{v}}}"),
            _ => continue,
        };
        let public = i > 0 && word(i - 1) == Some("public");
        let from = from.replace(crate::lexer::OPEN, "{");
        let fills = word(i + 4) == Some("with") && word(i + 5) == Some("defaults");
        let one = Asked {
            fills,
            name: name.to_string(),
            public,
            from: from.replace(crate::lexer::CLOSE, "}"),
            start: toks[i - usize::from(public)].start,
            end: toks[if fills { i + 5 } else { i + 3 }].end,
            line: toks[i].line,
        };
        if root.is_some() || one.is_the_schema() {
            asked.push(one);
        }
    }
    if asked.is_empty() {
        return Ok(out);
    }
    let said = |a: &Asked, why: String| {
        let (line, why) = a.place(src, why);
        (
            line,
            match a.is_the_schema() {
                true => format!("the schema of `type {}`: {why}", a.name),
                false => format!("`type {} from {:?}`: {why}", a.name, a.from),
            },
        )
    };
    let mut kept = Kept {
        root,
        keys: HashMap::new(),
        docs: Map::new(),
        names: Names::default(),
        given: vec![],
        files: vec![],
        old: false,
        base: None,
    };
    // Where each is in the files together, and what the program calls it: a
    // schema that names another of them is of that type.
    let mut refs = vec![];
    for a in &asked {
        if a.is_the_schema() {
            let (key, at, wire) = kept.given(&a.from, dir).map_err(|why| said(a, why))?;
            refs.push(format!("#/files/{key}{at}"));
            (out.wires).extend(wire.map(|w| (a.name.clone(), Arc::new(w))));
            continue;
        }
        let (file, at) = a.from.split_once('#').unwrap_or((&a.from, ""));
        let read = match file.ends_with(".proto") {
            true => kept.proto(file, dir, at),
            false => kept.schema(file, dir, at),
        };
        let (key, at, wire) = read.map_err(|why| said(a, why))?;
        (out.wires).extend(wire.map(|w| (a.name.clone(), Arc::new(w))));
        let at = at.as_str();
        refs.push(format!("#/files/{key}{}", percent(at)));
    }
    let doc = Arc::new(kept.whole());
    let door = Door {
        lines: vec![],
        keys: vec![],
        headers: vec![],
        query: None,
        cookie: None,
    };
    let mut w = Writer {
        doc: &doc,
        set: String::new(),
        names,
        named: (refs.iter().zip(&asked))
            .map(|(r, a)| (r.clone(), a.name.clone()))
            .collect(),
        choices: HashMap::new(),
        untold: HashSet::new(),
        cleared: false,
        types: BTreeMap::new(),
        next: 0,
        sending: false,
        within: vec![],
        unnamed: vec![],
        bare: 0,
        queries: HashSet::new(),
        asking: 0,
        door: &door,
        left_out: vec![],
        all: false,
        held: true,
        under: String::new(),
        exact: None,
        looser: vec![],
        musts: vec![],
        fills: false,
        usual: vec![],
        met: Default::default(),
        read: Default::default(),
    };
    let mut text = String::new();
    let mut met = HashSet::new();
    for (a, r) in asked.iter().zip(&refs) {
        w.fills = a.fills;
        let made = w.root(&a.name, r);
        if w.enough() {
            return Err(said(
                a,
                "its references lead to one another so often that it has no end that can be reached: write the type out".into(),
            ));
        }
        made.map_err(|why| said(a, why))?;
        if a.fills && w.usual.is_empty() {
            return Err(said(
                a,
                "it says `with defaults`, and no property there that may be left out has one"
                    .into(),
            ));
        }
        out.usual.append(&mut w.usual);
        let mut slips = crate::schema::slips::of(&doc, r);
        if let Some(why) = slips.wrong.drain(..).next() {
            return Err(said(a, why));
        }
        if let Some(to) = to_nowhere(&doc, &json!({ "$ref": r }), &mut met) {
            return Err(said(a, format!("`$ref: {to}`: there is nothing there")));
        }
        for t in std::mem::take(&mut w.types).into_values() {
            for l in t.lines() {
                if let Some(rest) = l.strip_prefix("type ") {
                    let name = rest.split(' ').next().unwrap_or("");
                    out.types.push((name.to_string(), a.line, a.shown()));
                    if a.public {
                        text.push_str("public ");
                    }
                }
                text.push_str(l);
                text.push('\n');
            }
        }
        // Its schema is asked besides, of every value: what the type does not
        // say is held all the same.
        let mut looser = std::mem::take(&mut w.looser);
        if !out.wires.iter().any(|(n, _)| *n == a.name) {
            let whole = Schema::new(Arc::clone(&doc), r);
            looser.retain(|l| l.starts_with("that a value may be null"));
            looser.extend(whole.unread.iter().cloned());
            if !a.fills {
                looser.extend(slips.empty);
            }
            out.schemas.push((a.name.clone(), Arc::new(whole)));
        }
        out.musts.append(&mut w.musts);
        for l in looser {
            out.looser.push((
                a.line,
                format!("`{}` is looser than {}: {l}", a.name, a.shown()),
            ));
        }
    }
    // The declarations are left out where they stood, and every line stays
    // where it was.
    let (mut own, mut from) = (String::new(), 0);
    for a in &asked {
        own.push_str(&src[from..a.start]);
        own.push_str(&"\n".repeat(src[a.start..a.end].matches('\n').count()));
        from = a.end;
    }
    own.push_str(&src[from..]);
    if !own.ends_with('\n') {
        own.push('\n');
    }
    out.text = own + &text;
    out.files = kept.files;
    Ok(out)
}

/// A reference, met on the way from a schema, that names nothing: as its file
/// has it, `#/$defs/Line`.
fn to_nowhere(doc: &Value, from: &Value, met: &mut HashSet<String>) -> Option<String> {
    let mut left = vec![from];
    while let Some(v) = left.pop() {
        match v {
            Value::Array(all) => left.extend(all),
            Value::Object(all) => {
                if let Some(r) = v["$ref"].as_str().filter(|r| r.starts_with("#/files/")) {
                    if !met.insert(r.to_string()) {
                        continue;
                    }
                    // (One that goes round is no type: that is said there.)
                    let one = json!({ "$ref": r });
                    match place(doc, &one) {
                        Some(v) => left.push(v),
                        None => {
                            let rest = r.trim_start_matches("#/files/");
                            let at = rest.find('/').map_or("", |i| &rest[i..]);
                            return Some(format!("#{at}"));
                        }
                    }
                }
                // What is only shown, or listed, holds no reference.
                let shown = ["example", "examples", "default", "enum", "const"];
                let rest = all.iter().filter(|(k, _)| !shown.contains(&k.as_str()));
                left.extend(rest.map(|(_, v)| v));
            }
            _ => {}
        }
    }
    None
}

/// What stands where a reference points.
/// What a `$ref` stands for in a document that has all of its files.
pub(crate) fn meant<'d>(doc: &'d Value, v: &Value) -> Option<&'d Value> {
    place(doc, v)
}

fn place<'d>(doc: &'d Value, v: &Value) -> Option<&'d Value> {
    let mut at = doc;
    for part in v["$ref"]
        .as_str()?
        .trim_start_matches('#')
        .split('/')
        .skip(1)
    {
        let part = percent(part).replace("~1", "/").replace("~0", "~");
        at = match at {
            Value::Array(all) => all.get(part.parse::<usize>().ok()?)?,
            _ => at.get(&part)?,
        };
    }
    Some(at)
}

/// The files read, as one document, in which each has a name.
struct Kept<'a> {
    /// The program's folder; `None` where it is one text.
    root: Option<&'a Path>,
    keys: HashMap<PathBuf, String>,
    docs: Map<String, Value>,
    names: Names,
    /// Documents at hand by their address, beside the files.
    given: Vec<(String, String)>,
    files: Vec<(PathBuf, String)>,
    /// Whether the schema that is read is of the years in which what stands
    /// beside a `$ref` is passed over: up to draft 7, and OpenAPI 3.0.
    old: bool,
    /// Where the one that is being read is from, when that is an address.
    base: Option<String>,
}

/// What schemas call themselves and their parts, by which a `$ref` may name
/// them: where each is.
#[derive(Default)]
struct Names {
    /// By `$id`, whole and with no `#...`.
    ids: HashMap<String, String>,
    /// By the schema with an `$id` that an anchor is in, and its name.
    anchors: HashMap<(String, String), String>,
    /// Those of `$dynamicAnchor`: by name, in which schema, and where.
    dynamic: Map<String, Value>,
    /// Where each schema is that has an `$id`, or a file, of its own.
    homes: Vec<Value>,
}

/// The schema with an `$id` that a part is in: where it is, and its address.
#[derive(Clone)]
struct Home {
    at: String,
    base: Option<url::Url>,
}

impl Home {
    /// The one a part begins that says its `$id`.
    fn of(&self, v: &Value, at: &str, old: bool) -> Home {
        // (Once, what stood beside a `$ref` was not read.)
        if old && v["$ref"].is_string() {
            return self.clone();
        }
        let id = v["$id"]
            .as_str()
            .or(v["id"].as_str().filter(|i| i.contains("://")));
        let Some(id) = id.filter(|i| !i.starts_with('#')) else {
            return self.clone();
        };
        let base = match &self.base {
            Some(b) => b.join(id).ok(),
            None => url::Url::parse(id).ok(),
        };
        match base {
            Some(mut b) => {
                b.set_fragment(None);
                Home {
                    at: at.to_string(),
                    base: Some(b),
                }
            }
            None => self.clone(),
        }
    }
}

/// The path of a part, from that of what it is in.
fn part(at: &str, k: &str) -> String {
    let k = k.replace('~', "~0").replace('/', "~1").replace('%', "%25");
    format!("{at}/{k}")
}

/// The name a file has in the document, where in it the type is, and how its
/// values go as bytes.
type Found = (String, String, Option<Wire>);

/// See `Kept::old`.
fn is_old(doc: &Value) -> bool {
    let of = |k: &str| doc[k].as_str().unwrap_or("").to_string();
    of("$schema").contains("/draft-0")
        || of("openapi").starts_with("3.0")
        || doc["asyncapi"] != json!(null)
        || doc["swagger"] != json!(null)
}

impl Kept<'_> {
    /// A schema that stands in the program; gives the name it has, and where
    /// in it the type is.
    fn given(&mut self, text: &str, dir: &Path) -> Result<Found, String> {
        if text.contains("syntax = \"proto") || text.contains("syntax=\"proto") {
            return Err("this is a `.proto`: the types of one are read from its file, `type Order from \"orders.proto\"`, and only a JSON Schema or an Avro schema is written in the program".into());
        }
        let mut doc = value_of(text)?;
        if crate::avro::is_one(&doc) {
            let key = format!("written {}", self.docs.len());
            return self.avro(&doc, key, "", None);
        }
        if !doc.is_object() && !doc.is_boolean() {
            return Err("a schema is an object, and this is none".into());
        }
        // (No file has a name with a space in it.)
        let key = format!("written {}", self.docs.len());
        self.docs.insert(key.clone(), Value::Null);
        self.old = is_old(&doc);
        let base = url::Url::parse(&format!("leash:/{}", key.replace(' ', "/"))).ok();
        self.pointed(&mut doc, &key, dir, base)?;
        self.docs.insert(key.clone(), doc);
        Ok((key, String::new(), None))
    }

    /// Reads a schema that is no `.proto`: one of JSON Schema, or of Avro.
    fn schema(&mut self, file: &str, dir: &Path, at: &str) -> Result<Found, String> {
        let path = self.at(file, dir, false)?;
        if let Some((doc, text)) = self.avro_at(&path)? {
            let real = path.real().map_err(|e| format!("{file}: {e}"))?;
            let key = match self.keys.get(&real) {
                Some(k) => k.clone(),
                None => format!("avro{}", self.keys.len()),
            };
            self.keys.insert(real.clone(), key.clone());
            self.take(real.clone(), text);
            return self.avro(&doc, key, at, real.parent());
        }
        Ok((self.read(&path)?, at.to_string(), None))
    }

    fn take(&mut self, path: PathBuf, text: String) {
        if !self.files.iter().any(|(p, _)| p == &path) {
            self.files.push((path, text));
        }
    }

    /// A file, if it is a schema of Avro's.
    fn avro_at(&self, path: &Path) -> Result<Option<(Value, String)>, String> {
        let address = crate::documents::address_of(path);
        let name = address.clone().unwrap_or(path.display().to_string());
        let own = [".avsc", ".avpr"].iter().any(|e| name.ends_with(e));
        let Ok(real) = path.real() else {
            return Ok(None);
        };
        // (Said where any other file is read.)
        if address.is_none() && !real.starts_with(self.folder()?) {
            return Ok(None);
        }
        let text = crate::documents::text(&real)?;
        if !own && !["\"record\"", "\"enum\""].iter().any(|w| text.contains(w)) {
            return Ok(None);
        }
        Ok(match value_of(&text) {
            Ok(v) if own || crate::avro::is_one(&v) => Some((v, text)),
            Err(why) if own => return Err(why),
            _ => None,
        })
    }

    /// A schema of Avro's, with those beside it that it names: `Address` is
    /// in `Address.avsc`, or `com.acme.Address.avsc`.
    fn avro(
        &mut self,
        doc: &Value,
        key: String,
        at: &str,
        beside: Option<&Path>,
    ) -> Result<Found, String> {
        let mut more = vec![];
        let whole = crate::avro::Schema::with(doc, &mut |name| {
            let Some(dir) = beside else { return Ok(None) };
            let last = name.rsplit('.').next().unwrap_or(name);
            for n in [name, last] {
                let path = dir.join(format!("{n}.avsc"));
                if let Some((v, text)) = self.avro_at(&path)? {
                    more.push((path, text));
                    return Ok(Some(v));
                }
            }
            Ok(None)
        })?;
        for (path, text) in more {
            let real = path.real().unwrap_or(path);
            self.take(real, text);
        }
        let one = whole.at(at)?;
        let (mut doc, keys) = whole.document();
        let place = match keys.get(&one.name()) {
            Some(k) => format!("/$defs/{k}"),
            None => return Err("it is no record and no enum".into()),
        };
        self.pointed(&mut doc, &key, Path::new("."), None)?;
        self.docs.insert(key.clone(), doc);
        Ok((key, place, Some(Wire::Avro(one))))
    }

    /// The files together, and what is known of the names in them.
    fn whole(&mut self) -> Value {
        json!({
            "files": std::mem::take(&mut self.docs),
            "resources": std::mem::take(&mut self.names.homes),
            "dynamic": std::mem::take(&mut self.names.dynamic),
        })
    }

    fn folder(&self) -> Result<&Path, String> {
        self.root.ok_or_else(|| {
            "that file is read with the program's folder, and this program was given as a text alone".to_string()
        })
    }

    /// Reads a `.proto`, with what it imports; gives the name it has, and
    /// where in it the message is that `at` names.
    fn proto(&mut self, file: &str, dir: &Path, at: &str) -> Result<Found, String> {
        let read = crate::proto::read(file, dir, self.folder()?)?;
        let mut doc = read.document();
        let place = read.place(&doc, at)?;
        let wire = read.message_at(&doc, &place);
        let wire = wire.map(|(m, text)| Wire::Message(m, text));
        let real = self.at(file, dir, false)?.real();
        let real = real.map_err(|e| format!("{file}: {e}"))?;
        if let Some(key) = self.keys.get(&real) {
            return Ok((key.clone(), place, wire));
        }
        let key = format!("proto{}", self.keys.len());
        self.keys.insert(real, key.clone());
        self.pointed(&mut doc, &key, dir, None)?;
        self.docs.insert(key.clone(), doc);
        for f in &read.files {
            if !self.files.iter().any(|(p, _)| p == &f.0) {
                self.files.push(f.clone());
            }
        }
        Ok((key, place, wire))
    }

    /// The file that `name` stands for: beside `dir`, or what was fetched
    /// from an address, its own or one beside that of the document that says
    /// it (`within`).
    fn at(&self, name: &str, dir: &Path, within: bool) -> Result<PathBuf, String> {
        use crate::documents;
        match &self.base {
            _ if documents::is_address(name) => documents::place(name),
            Some(base) if within => documents::place(&documents::join(base, name)?),
            _ if within => Ok(dir.join(percent(name))),
            _ => Ok(dir.join(name)),
        }
    }

    /// Reads a file, and those it names; gives the name it has.
    fn read(&mut self, path: &Path) -> Result<String, String> {
        let address = crate::documents::address_of(path);
        let shown = address.clone().unwrap_or(path.display().to_string());
        let root = self.folder()?.to_path_buf();
        let real = path.real().map_err(|e| format!("{shown}: {e}"))?;
        if let Some(key) = self.keys.get(&real) {
            return Ok(key.clone());
        }
        if !real.starts_with(&root) && address.is_none() {
            return Err(format!("{shown} is outside the program's directory"));
        }
        if self.keys.len() > 500 {
            return Err("it names more than 500 files".into());
        }
        let text = crate::documents::text(&real)?;
        let mut doc = value_of(&text).map_err(|why| format!("{shown}: {why}"))?;
        if !doc.is_object() {
            return Err(format!("{shown}: a schema is an object, and this is none"));
        }
        // `pet.schema.json` is `pet`.
        let name = real.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = match &address {
            Some(a) => crate::documents::name_of(a),
            None => name.unwrap_or_default(),
        };
        let stem: String = (name.split('.').next().unwrap_or("").chars())
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut tries = std::iter::once(stem.clone()).chain((2..).map(|n| format!("{stem}{n}")));
        let key = tries
            .find(|k| !self.docs.contains_key(k))
            .unwrap_or(stem.clone());
        self.keys.insert(real.clone(), key.clone());
        self.docs.insert(key.clone(), Value::Null);
        self.files.push((real.clone(), text));
        let before = std::mem::replace(&mut self.old, is_old(&doc));
        let base = std::mem::replace(&mut self.base, crate::documents::base_of(&real));
        let own = match &address {
            Some(a) => url::Url::parse(a).ok(),
            None => url::Url::from_file_path(&real).ok(),
        };
        self.pointed(&mut doc, &key, real.parent().unwrap_or(&root), own)?;
        self.old = before;
        self.base = base;
        self.docs.insert(key.clone(), doc);
        Ok(key)
    }

    /// Every `$ref` of a file, as the files together have it.
    fn pointed(
        &mut self,
        doc: &mut Value,
        key: &str,
        dir: &Path,
        base: Option<url::Url>,
    ) -> Result<(), String> {
        let at = format!("#/files/{}", percent_out(key));
        let home = Home {
            at: at.clone(),
            base,
        };
        self.names.homes.push(json!(at));
        if let Some(b) = &home.base {
            self.names.ids.insert(b.to_string(), at.clone());
        }
        self.name(doc, &at, &home, false, 0);
        self.point(doc, &at, &home, dir, false, 0)
    }

    /// What a schema and its parts are called.
    fn name(&mut self, v: &Value, at: &str, home: &Home, named: bool, deep: usize) {
        if deep > 100 {
            return;
        }
        match v {
            Value::Array(all) => {
                for (i, v) in all.iter().enumerate() {
                    self.name(v, &part(at, &i.to_string()), home, false, deep + 1);
                }
            }
            Value::Object(all) => {
                let own = match named {
                    true => home.clone(),
                    false => home.of(v, at, self.old),
                };
                if !named {
                    if own.at == at && home.at != at {
                        self.names.homes.push(json!(at));
                    }
                    if let Some(b) = own.base.as_ref().filter(|_| own.at == at) {
                        self.names.ids.insert(b.to_string(), at.to_string());
                    }
                    let old = v["$id"].as_str().or(v["id"].as_str());
                    let old = old.and_then(|i| i.strip_prefix('#'));
                    let word = v["$anchor"].as_str().or(old);
                    let moves = v["$dynamicAnchor"].as_str();
                    let turns = (v["$recursiveAnchor"] == json!(true)).then_some("");
                    for w in word.into_iter().chain(moves).filter(|w| !w.is_empty()) {
                        let of = (own.at.clone(), w.to_string());
                        self.names.anchors.insert(of, at.to_string());
                    }
                    for w in moves.into_iter().chain(turns) {
                        let all = self.names.dynamic.entry(w).or_insert_with(|| json!({}));
                        all[own.at.as_str()] = json!(at);
                    }
                }
                for (k, v) in all {
                    if named || !crate::schema::DATA.contains(&k.as_str()) {
                        let names = !named && crate::schema::NAMES.contains(&k.as_str());
                        self.name(v, &part(at, k), &own, names, deep + 1);
                    }
                }
            }
            _ => {}
        }
    }

    /// Where a reference leads that stands in the schema `home`.
    fn leads(&mut self, r: &str, home: &Home, dir: &Path) -> Result<(String, String), String> {
        let (file, at) = r.split_once('#').unwrap_or((r, ""));
        let known = |k: &Kept| {
            let base = match &home.base {
                Some(b) => b.join(file).ok(),
                None => url::Url::parse(file).ok(),
            };
            base.and_then(|b| k.names.ids.get(b.as_str()).cloned())
        };
        let to = match file {
            "" => home.at.clone(),
            file => match known(self) {
                Some(at) => at,
                None if self.given_at(file, home).is_some() => {
                    let (name, text) = self.given_at(file, home).unwrap_or_default();
                    self.add(&name, &text, dir)?
                }
                None if file.starts_with("urn:") => {
                    return Err(format!(
                        "`$ref: {r}` is a name, and says no place where the schema is: keep it beside this one, and name the file"
                    ))
                }
                None => {
                    let found = self.at(file, dir, true).or_else(|why| self.beside(file, dir).ok_or(why));
                    let key = found.and_then(|to| self.read(&to));
                    let key = key.map_err(|why| format!("`$ref: {r}`: {why}"))?;
                    format!("#/files/{}", percent_out(&key))
                }
            },
        };
        if at.is_empty() || at.starts_with('/') {
            return Ok((format!("{to}{}", percent_out(&percent(at))), at.to_string()));
        }
        let word = percent(at);
        match self.names.anchors.get(&(to, word)) {
            Some(place) => Ok((place.clone(), at.to_string())),
            None => Err(format!(
                "`$ref: {r}` names a place by a word (an anchor), and nothing there says `\"$anchor\": {at:?}`"
            )),
        }
    }

    /// A document that was given with the schema, by its address.
    fn given_at(&self, file: &str, home: &Home) -> Option<(String, String)> {
        let at = match &home.base {
            Some(b) => b.join(file).ok()?.to_string(),
            None => file.to_string(),
        };
        self.given.iter().find(|(a, _)| *a == at).cloned()
    }

    fn add(&mut self, name: &str, text: &str, dir: &Path) -> Result<String, String> {
        let mut doc = value_of(text)?;
        let key = format!("given {}", self.docs.len());
        self.docs.insert(key.clone(), Value::Null);
        let old = is_old(&doc) || (self.old && doc["$schema"].is_null());
        let before = std::mem::replace(&mut self.old, old);
        self.pointed(&mut doc, &key, dir, url::Url::parse(name).ok())?;
        self.old = before;
        self.docs.insert(key.clone(), doc);
        Ok(format!("#/files/{key}"))
    }

    /// The file beside this one whose schema says that it has an address.
    fn beside(&self, address: &str, dir: &Path) -> Option<PathBuf> {
        let mut all: Vec<PathBuf> = (std::fs::read_dir(dir).ok()?.flatten())
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e == "json" || e == "yaml" || e == "yml")
            })
            .take(300)
            .collect();
        all.sort();
        let wanted = address.trim_end_matches('#');
        all.into_iter().find(|p| {
            let small = p
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() < 1_000_000);
            let text = small.then(|| std::fs::read_to_string(p).ok()).flatten();
            // (Read only where the address stands in it at all.)
            let doc = text
                .filter(|t| t.contains(wanted))
                .and_then(|t| value_of(&t).ok());
            doc.is_some_and(|d| {
                let id = d["$id"].as_str().or(d["id"].as_str());
                id.is_some_and(|i| i.trim_end_matches('#') == wanted)
            })
        })
    }

    fn point(
        &mut self,
        v: &mut Value,
        at: &str,
        home: &Home,
        dir: &Path,
        named: bool,
        deep: usize,
    ) -> Result<(), String> {
        if deep > 100 {
            return Err("it is nested more than 100 deep".into());
        }
        let own = match named {
            true => home.clone(),
            false => home.of(v, at, self.old),
        };
        match v {
            Value::Array(all) => {
                for (i, v) in all.iter_mut().enumerate() {
                    self.point(v, &part(at, &i.to_string()), home, dir, false, deep + 1)?;
                }
            }
            Value::Object(all) if named => {
                for (k, v) in all {
                    self.point(v, &part(at, k), home, dir, false, deep + 1)?;
                }
            }
            Value::Object(all) => {
                if own.at == at && home.at != at {
                    all.insert(crate::schema::HOME.into(), json!(at));
                }
                for (k, v) in all.iter_mut() {
                    if !crate::schema::DATA.contains(&k.as_str()) {
                        let names = crate::schema::NAMES.contains(&k.as_str());
                        self.point(v, &part(at, k), &own, dir, names, deep + 1)?;
                    }
                }
                // A reference that is settled where the value is held to it.
                for k in ["$dynamicRef", "$recursiveRef"] {
                    let Some(r) = all.get(k).and_then(Value::as_str).map(String::from) else {
                        continue;
                    };
                    let (to, word) = self.leads(&r, &own, dir)?;
                    let moves = self.names.dynamic.get(&word).and_then(Value::as_object);
                    let moves = moves.is_some_and(|m| m.values().any(|p| p == to.as_str()));
                    all.remove(k);
                    match moves {
                        true => drop(
                            all.insert("$dynamicRef".into(), json!({ "name": word, "else": to })),
                        ),
                        false => one_more(all, json!({ "$ref": to })),
                    }
                }
                let Some(r) = all.get("$ref").and_then(Value::as_str).map(String::from) else {
                    return Ok(());
                };
                let to = json!(self.leads(&r, &own, dir)?.0);
                // What stands beside a `$ref` holds too, since 2019.
                let more = |k: &String| k != "$ref" && !between::TOLD.contains(&k.as_str());
                match !self.old && all.keys().any(more) {
                    true => {
                        all.remove("$ref");
                        one_more(all, json!({ "$ref": to }));
                    }
                    false => drop(all.insert("$ref".into(), to)),
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// One more schema that has to hold beside the others.
fn one_more(all: &mut Map<String, Value>, of: Value) {
    match all.get_mut("allOf").and_then(Value::as_array_mut) {
        Some(parts) => parts.push(of),
        None => drop(all.insert("allOf".into(), json!([of]))),
    }
}

/// As it stands between quotes.
pub(super) fn in_quotes(says: &str) -> String {
    let says = says.replace('\\', "\\\\").replace('"', "\\\"");
    says.replace('{', "\\{").replace('}', "\\}")
}

/// A path as it is written in a reference.
fn percent_out(path: &str) -> String {
    path.replace('%', "%25")
}

/// A schema that is one text, with the files it names, to be asked of values.
/// `others` are documents it may name, by their address.
pub fn schema_of(text: &str, others: Vec<(String, String)>) -> Result<Schema, String> {
    let mut kept = Kept {
        root: None,
        keys: HashMap::new(),
        docs: Map::new(),
        names: Names::default(),
        given: vec![],
        files: vec![],
        old: false,
        base: None,
    };
    kept.given = others;
    let (key, at, _) = kept.given(text, Path::new("."))?;
    let doc = Arc::new(kept.whole());
    Ok(Schema::new(doc, &format!("#/files/{key}{at}")))
}

/// Each file that was read, and what is in it.
type Files = Vec<(PathBuf, String)>;

/// A document that is no schema, with the files it names: together, the name
/// it has among them, and each file.
pub(crate) fn joined(
    path: &str,
    dir: &Path,
    root: &Path,
) -> Result<(Value, String, Files), String> {
    let root = root.real().unwrap_or_else(|_| root.to_path_buf());
    let mut kept = Kept {
        root: Some(&root),
        keys: HashMap::new(),
        docs: Map::new(),
        names: Names::default(),
        given: vec![],
        files: vec![],
        old: false,
        base: None,
    };
    let key = kept.at(path, dir, false).and_then(|p| kept.read(&p))?;
    Ok((json!({ "files": kept.docs }), key, kept.files))
}

/// What a schema may say that a type is not held to.
const UNSAID: [&str; 15] = [
    "not",
    "if",
    "dependentRequired",
    "dependentSchemas",
    "dependencies",
    "patternProperties",
    "propertyNames",
    "minProperties",
    "maxProperties",
    "unevaluatedProperties",
    "unevaluatedItems",
    "contains",
    "prefixItems",
    "additionalItems",
    "$dynamicRef",
];

/// What `held_to` asks of a value by itself.
pub(super) const HELD: [&str; 15] = [
    "type",
    "const",
    "enum",
    "minLength",
    "maxLength",
    "pattern",
    "format",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minItems",
    "maxItems",
    "uniqueItems",
];

/// The `format` of a text, as the program asks for it of `x`, and as a
/// person says it. `None` for one that is not asked.
pub(super) fn format_of(format: &str, x: &str) -> Option<(String, &'static str)> {
    let form = |p: &str| format!("{x}.matches(r\"{p}\")");
    Some(match format {
        "date" => (format!("{x}.is_date"), "is a day, like 2027-01-31"),
        "date-time" => (
            format!("{x}.is_moment"),
            "is a moment, like 2027-01-31T08:30:00Z",
        ),
        "time" => (
            form(r"^([01]\d|2[0-3]):[0-5]\d:([0-5]\d|60)(\.\d+)?([Zz]|[+-]\d\d:\d\d)$"),
            "is a time of day, like 08:30:00Z",
        ),
        "duration" => (
            form(r"^P(\d+W|(\d+Y)?(\d+M)?(\d+D)?(T(\d+H)?(\d+M)?(\d+(\.\d+)?S)?)?)$")
                + &format!(" && !{}", form("[PT]$")),
            "is a length of time, like PT2H30M",
        ),
        "email" | "idn-email" => (format!("{x}.is_email"), "is an email address"),
        "uri" | "iri" | "url" => (
            form(r"^[A-Za-z][A-Za-z0-9+.-]*:\S+$"),
            "is an address, like https://example.com/a",
        ),
        "uuid" => (
            form("^[0-9A-Fa-f]{8}(-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}$"),
            "is a UUID",
        ),
        "ipv4" => (
            form(r"^((25[0-5]|2[0-4]\d|1?\d?\d)(\.|$)){4}$")
                + &format!(" && !{x}.ends_with(\".\")"),
            "is an IPv4 address",
        ),
        "hostname" => (
            form(
                r"^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$",
            ),
            "is the name of a host",
        ),
        _ => return None,
    })
}

impl Writer<'_> {
    /// The type a program names, from where its schema is: a record, one of a
    /// few texts, or what else its values are, held to what it says.
    fn root(&mut self, name: &str, whole: &str) -> Result<(), String> {
        let at = json!({ "$ref": whole });
        let doc = self.doc;
        let Some((v, _)) = follow(doc, &at) else {
            let said = whole.split('/').skip(3).collect::<Vec<_>>().join("/");
            return Err(match said.is_empty() {
                true => "what it names by `$ref` is not there".into(),
                false => {
                    format!("there is nothing at `/{said}` in it, or what that names is not there")
                }
            });
        };
        self.under = name.to_string();
        self.exact = Some(name.to_string());
        let (ty, null) = self.shape(v, name, Some(whole));
        self.exact = None;
        if null {
            self.looser.push(format!(
                "that a value may be null: write `{name}?` where it may be"
            ));
        }
        if ty == name {
            return Ok(());
        }
        // A list of its own kind has no end that can be written.
        let own = ty
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|w| w == name);
        let ty = if own { "Json".to_string() } else { ty };
        let mut looser = vec![];
        let rules = self.held_to("it", v, &ty, 0, &mut looser);
        self.looser.extend(looser);
        let mut out = String::new();
        if let Some(says) = v["description"].as_str().map(|s| words(s, 200)) {
            if !says.is_empty() {
                out.push_str(&format!("/// {says}\n"));
            }
        }
        out.push_str(&format!("type {name} = {ty} {{\n"));
        for (cond, says) in rules {
            out.push_str(&format!(
                "  require {cond} else \"it {}\"\n",
                in_quotes(&says)
            ));
        }
        out.push_str("}\n");
        self.types.insert(self.next, out);
        self.next += 1;
        Ok(())
    }

    /// The schemas that all hold for a value: one, what it is made of by
    /// `allOf`, and the one it is when it may also be null.
    pub(super) fn all_of<'v>(&'v self, v: &'v Value, deep: usize, out: &mut Vec<&'v Value>) {
        let Some((v, _)) = follow(self.doc, v).filter(|_| deep < 12 && !self.enough()) else {
            return;
        };
        out.push(v);
        for p in v["allOf"].as_array().into_iter().flatten() {
            self.all_of(p, deep + 1, out);
        }
        for k in ["anyOf", "oneOf"] {
            let all = v[k].as_array().into_iter().flatten();
            let real: Vec<&Value> = all.filter(|p| p["type"] != json!("null")).collect();
            if let [one] = real[..] {
                self.all_of(one, deep + 1, out);
            }
        }
    }

    /// The `require`s of a field: what its schema holds it to beside its type.
    pub(super) fn rules(&mut self, k: &str, v: &Value, ty: &str, may_miss: bool) -> Vec<String> {
        // By its name, or by the value it is of where that is no name that
        // a condition reads: `it."first-name"`.
        let plain = between::is_a_field(k) && !between::UNREAD.contains(&k);
        let x = match plain {
            true => k.to_string(),
            false => format!("it.\"{}\"", in_quotes(k)),
        };
        let mut looser = vec![];
        let all = self.held_to(&x, v, ty, 0, &mut looser);
        for why in looser {
            self.looser.push(format!("of `{k}`, {why}"));
        }
        (all.into_iter())
            .map(|(cond, says)| {
                let cond = match may_miss {
                    true if cond.contains("||") => format!("{x} == none || ({cond})"),
                    true => format!("{x} == none || {cond}"),
                    false => cond,
                };
                format!(
                    "require {cond} else \"`{}` {}\"",
                    in_quotes(k),
                    in_quotes(&says)
                )
            })
            .collect()
    }

    /// Each condition on a value called `x`, and what it says of it.
    pub(super) fn held_to(
        &self,
        x: &str,
        v: &Value,
        ty: &str,
        deep: usize,
        looser: &mut Vec<String>,
    ) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        let mut parts = vec![];
        self.all_of(v, 0, &mut parts);
        let item = ty.strip_prefix("List<").and_then(|t| t.strip_suffix('>'));
        for v in parts {
            let count = |k: &str| v[k].as_u64();
            let mut say = |cond: String, says: String| out.push((cond, says));
            if ty == "Text" {
                if let Some(n) = count("minLength").filter(|n| *n > 0) {
                    say(
                        format!("{x}.len >= {n}"),
                        format!("has at least {n} character{}", s(n)),
                    );
                }
                if let Some(n) = count("maxLength") {
                    say(
                        format!("{x}.len <= {n}"),
                        format!("has at most {n} character{}", s(n)),
                    );
                }
                let form = v["format"].as_str().and_then(|f| format_of(f, x));
                if let Some((cond, says)) = form {
                    say(cond, says.into());
                }
                if let Some(p) = v["pattern"].as_str() {
                    match raw(p).filter(|_| regex::Regex::new(p).is_ok()) {
                        Some(written) => say(
                            format!("{x}.matches({written})"),
                            format!("has the form {p}"),
                        ),
                        None => {
                            looser.push(format!("the pattern {p} is not one that can be read here"))
                        }
                    }
                }
            }
            if matches!(ty, "Int" | "Number") {
                let whole = ty == "Int";
                for (k, only, op, word) in [
                    ("minimum", "exclusiveMinimum", ">", "least"),
                    ("maximum", "exclusiveMaximum", "<", "most"),
                ] {
                    // (In older schemas `exclusiveMinimum: true` is said of
                    // `minimum`.)
                    let than = if op == ">" { "more" } else { "less" };
                    let strict = v[only] == json!(true);
                    if let Some(n) = number(&v[k], whole, op, strict) {
                        match strict {
                            true => say(format!("{x} {op} {n}"), format!("is {than} than {n}")),
                            false => say(format!("{x} {op}= {n}"), format!("is at {word} {n}")),
                        }
                    }
                    if let Some(n) = number(&v[only], whole, op, true) {
                        say(format!("{x} {op} {n}"), format!("is {than} than {n}"));
                    }
                }
                if let Some(n) = number(&v["multipleOf"], false, "", false) {
                    if !matches!(n.as_str(), "0" | "1") || (n == "1" && !whole) {
                        say(format!("{x} % {n} == 0"), format!("is a multiple of {n}"));
                    }
                }
                let only: Vec<String> = (v["enum"].as_array().into_iter().flatten())
                    .chain(v.get("const"))
                    .filter_map(|n| number(n, false, "", false))
                    .collect();
                if !only.is_empty() {
                    let each: Vec<String> = only.iter().map(|n| format!("{x} == {n}")).collect();
                    say(each.join(" || "), format!("is {}", only.join(" or ")));
                }
            }
            if ty == "Bool" {
                match v.get("const").and_then(Value::as_bool) {
                    Some(true) => say(x.to_string(), "is true".into()),
                    Some(false) => say(format!("!{x}"), "is false".into()),
                    None => {}
                }
            }
            if let Some(item) = item {
                if let Some(n) = count("minItems").filter(|n| *n > 0) {
                    say(
                        format!("{x}.len >= {n}"),
                        format!("has at least {n} item{}", s(n)),
                    );
                }
                if let Some(n) = count("maxItems") {
                    say(
                        format!("{x}.len <= {n}"),
                        format!("has at most {n} item{}", s(n)),
                    );
                }
                if v["uniqueItems"] == json!(true) {
                    say(
                        format!("{x}.unique.len == {x}.len"),
                        "has no item twice".into(),
                    );
                }
                if v["items"].is_object() && deep < 4 && !item.ends_with('?') {
                    let it = ["i", "j", "k", "l"][deep];
                    let it = if it == x { "it" } else { it };
                    for (cond, says) in self.held_to(it, &v["items"], item, deep + 1, looser) {
                        say(
                            format!("{x}.all({it} => {cond})"),
                            format!("has only items of which each {says}"),
                        );
                    }
                }
            }
            let of_map = ty
                .strip_prefix("Map<Text, ")
                .and_then(|t| t.strip_suffix('>'));
            if let Some(value) = of_map {
                if let Some(n) = count("minProperties").filter(|n| *n > 0) {
                    say(
                        format!("{x}.len >= {n}"),
                        format!("has at least {n} key{}", s(n)),
                    );
                }
                if let Some(n) = count("maxProperties") {
                    say(
                        format!("{x}.len <= {n}"),
                        format!("has at most {n} key{}", s(n)),
                    );
                }
                let it = ["i", "j", "k", "l"][deep.min(3)];
                let it = if it == x { "it" } else { it };
                let each = [
                    ("propertyNames", "Text", "keys"),
                    ("additionalProperties", value, "values"),
                ];
                for (k, ty, of) in each {
                    if deep > 3 || !v[k].is_object() || ty.ends_with('?') {
                        continue;
                    }
                    for (cond, says) in self.held_to(it, &v[k], ty, deep + 1, looser) {
                        say(
                            format!("{x}.{of}.all({it} => {cond})"),
                            format!("has only {of} of which each {says}"),
                        );
                    }
                }
            }
            // A record says it where it is written.
            let record = v["properties"].is_object() || self.merged(v, 0).is_some();
            for k in UNSAID.iter().filter(|k| v.get(**k).is_some()) {
                let asked = ["minProperties", "maxProperties", "propertyNames"].contains(k);
                if !record && !(asked && of_map.is_some()) {
                    looser.push(format!("what `{k}` says"));
                }
            }
            let forms = ["anyOf", "oneOf"].iter().filter_map(|k| v[*k].as_array());
            let several = forms
                .flatten()
                .filter(|p| p["type"] != json!("null"))
                .count()
                > 1;
            let more = v.as_object().into_iter().flatten().any(|(k, of)| {
                let every = k == "type" && of.as_array().is_some_and(|t| t.len() > 6);
                let of_parts = ["required", "properties", "items"].contains(&k.as_str());
                (of_parts || HELD.contains(&k.as_str())) && k != "format" && !every
            });
            if ty == "Json" && more && !several {
                looser.push("what kind of value it is: any JSON is taken".to_string());
            }
            if several && !record {
                looser.push(match ty {
                    "Json" => "which of several forms it has: any JSON is taken".to_string(),
                    _ => "which of several forms it has".to_string(),
                });
            }
        }
        // Said twice, by a schema and by what it is made of.
        let mut seen = HashSet::new();
        out.retain(|(c, _)| seen.insert(c.clone()));
        looser.dedup();
        out
    }

    /// What is said of a record as a whole that it is not held to.
    pub(super) fn unsaid(&mut self, shape: &Value, name: &str) {
        for k in UNSAID.iter().filter(|k| shape.get(**k).is_some()) {
            let told = between::TOGETHER.contains(k);
            if !told && !(*k == "unevaluatedProperties" && shape[*k].is_boolean()) {
                self.looser.push(format!("what `{k}` says of {name}"));
            }
        }
        let forms: Vec<String> = (shape["properties"].as_object().into_iter().flatten())
            .filter_map(|(k, v)| {
                let mut all = vec![];
                self.all_of(v, 0, &mut all);
                let of = all.into_iter().find_map(|v| v["format"].as_str())?;
                let text = follow(self.doc, v).is_some_and(|(v, _)| v["type"] != json!("array"));
                // What is no form of a text, or says only how to show one.
                let other = [
                    "binary", "password", "int32", "int64", "float", "double", "text", "textarea",
                ];
                let asked = other.contains(&of) || format_of(of, "x").is_some();
                (text && !asked).then(|| format!("`{k}` ({of})"))
            })
            .collect();
        if !forms.is_empty() {
            let them = words(&forms.join(", "), 300);
            self.looser
                .push(format!("the `format` of {them}: any text is taken there"));
        }
    }
}

fn s(n: u64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// A pattern as the program writes one, or `None` where it cannot.
fn raw(p: &str) -> Option<String> {
    match () {
        _ if p.contains('\n') => None,
        _ if !p.contains('"') => Some(format!("r\"{p}\"")),
        _ if !p.contains("\"\"\"") && !p.ends_with('"') => Some(format!("r\"\"\"{p}\"\"\"")),
        _ => None,
    }
}

/// A number as the program writes one. For a whole number (`whole`), a bound
/// between two of them is the nearer one that is let through.
fn number(v: &Value, whole: bool, op: &str, strict: bool) -> Option<String> {
    let n = v.as_number()?;
    if let Some(n) = n.as_i64() {
        return Some(n.to_string());
    }
    let f = n.as_f64()?;
    if f.fract() == 0.0 {
        // Past every whole number there is, it holds of itself.
        return (f.abs() < 9e18).then(|| format!("{f:.0}"));
    }
    if whole {
        let near = match (op, strict) {
            (">", false) | ("<", true) => f.ceil(),
            _ => f.floor(),
        };
        return Some(format!("{near:.0}"));
    }
    Some(format!("{f}"))
}
