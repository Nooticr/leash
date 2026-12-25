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
use std::path::PathBuf;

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
}

impl Read {
    /// The line of the program that a line of the text is for.
    pub fn line_of(&self, name: &str) -> Option<usize> {
        self.of(name).map(|(_, line, _)| *line)
    }

    pub fn from_of(&self, name: &str) -> Option<String> {
        self.of(name).map(|(.., from)| from.clone())
    }

    fn of(&self, name: &str) -> Option<&(String, usize, String)> {
        let own = name.rsplit("::").next().unwrap_or(name);
        self.types.iter().find(|(n, ..)| n == own)
    }
}

/// `type Pet from "schemas/pet.json#/$defs/Pet"`, where it stands.
struct Asked {
    name: String,
    public: bool,
    from: String,
    start: usize,
    end: usize,
    line: usize,
}

/// The program's file with every `type X from "..."` written out. `dir` is
/// the file's own folder, and nothing outside `root` is read. The error says
/// the line.
pub fn written_out(src: &str, dir: &Path, root: &Path) -> Result<Read, (usize, String)> {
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
        let (Some("type"), Some(name), Some("from"), Some(Tok::Str(from))) = (
            word(i),
            word(i + 1),
            word(i + 2),
            toks.get(i + 3).map(|t| &t.tok),
        ) else {
            continue;
        };
        let public = i > 0 && word(i - 1) == Some("public");
        asked.push(Asked {
            name: name.to_string(),
            public,
            from: from.replace([crate::lexer::OPEN, crate::lexer::CLOSE], ""),
            start: toks[i - usize::from(public)].start,
            end: toks[i + 3].end,
            line: toks[i].line,
        });
    }
    if asked.is_empty() {
        return Ok(out);
    }
    let said = |a: &Asked, why: String| {
        (
            a.line,
            format!("`type {} from {:?}`: {why}", a.name, a.from),
        )
    };
    let mut kept = Kept {
        root,
        keys: HashMap::new(),
        docs: Map::new(),
        files: vec![],
    };
    // Where each is in the files together, and what the program calls it: a
    // schema that names another of them is of that type.
    let mut refs = vec![];
    for a in &asked {
        let (file, at) = a.from.split_once('#').unwrap_or((&a.from, ""));
        let (key, at) = match file.ends_with(".proto") {
            true => kept.proto(file, dir, at).map_err(|why| said(a, why))?,
            false => (
                kept.read(&dir.join(file)).map_err(|why| said(a, why))?,
                at.to_string(),
            ),
        };
        let at = at.as_str();
        refs.push(format!("#/files/{key}{}", percent(at)));
    }
    let doc = json!({ "files": kept.docs });
    let door = Door {
        lines: vec![],
        keys: vec![],
        headers: vec![],
        query: None,
    };
    let mut w = Writer {
        doc: &doc,
        set: String::new(),
        names,
        named: (refs.iter().zip(&asked))
            .map(|(r, a)| (r.clone(), a.name.clone()))
            .collect(),
        choices: HashMap::new(),
        types: BTreeMap::new(),
        next: 0,
        sending: false,
        door: &door,
        left_out: vec![],
        all: false,
        held: true,
        under: String::new(),
        exact: None,
        looser: vec![],
    };
    let mut text = String::new();
    for (a, r) in asked.iter().zip(&refs) {
        w.root(&a.name, r).map_err(|why| said(a, why))?;
        for t in std::mem::take(&mut w.types).into_values() {
            for l in t.lines() {
                if let Some(rest) = l.strip_prefix("type ") {
                    let name = rest.split(' ').next().unwrap_or("");
                    out.types.push((name.to_string(), a.line, a.from.clone()));
                    if a.public {
                        text.push_str("public ");
                    }
                }
                text.push_str(l);
                text.push('\n');
            }
        }
        for l in std::mem::take(&mut w.looser) {
            out.looser.push((
                a.line,
                format!("`{}` is looser than {}: {l}", a.name, a.from),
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

/// The files read, as one document, in which each has a name.
struct Kept<'a> {
    root: &'a Path,
    keys: HashMap<PathBuf, String>,
    docs: Map<String, Value>,
    files: Vec<(PathBuf, String)>,
}

impl Kept<'_> {
    /// Reads a `.proto`, with what it imports; gives the name it has, and
    /// where in it the message is that `at` names.
    fn proto(&mut self, file: &str, dir: &Path, at: &str) -> Result<(String, String), String> {
        let read = crate::proto::read(file, dir, self.root)?;
        let mut doc = read.document();
        let place = read.place(&doc, at)?;
        let real = dir.join(file).canonicalize();
        let real = real.map_err(|e| format!("{file}: {e}"))?;
        if let Some(key) = self.keys.get(&real) {
            return Ok((key.clone(), place));
        }
        let key = format!("proto{}", self.keys.len());
        self.keys.insert(real, key.clone());
        self.point(&mut doc, &key, dir, 0)?;
        self.docs.insert(key.clone(), doc);
        for f in &read.files {
            if !self.files.iter().any(|(p, _)| p == &f.0) {
                self.files.push(f.clone());
            }
        }
        Ok((key, place))
    }

    /// Reads a file, and those it names; gives the name it has.
    fn read(&mut self, path: &Path) -> Result<String, String> {
        let shown = path.display().to_string();
        let at = ["https://", "http://"].iter().find_map(|s| shown.find(s));
        if let Some(address) = at.map(|i| &shown[i..]) {
            return Err(format!("a schema is a file beside the program, which is checked with it and goes where it goes: keep that one as a file (`curl -o schema.json {address}`), and write `from \"schema.json\"`"));
        }
        let real = path.canonicalize().map_err(|e| format!("{shown}: {e}"))?;
        if let Some(key) = self.keys.get(&real) {
            return Ok(key.clone());
        }
        if !real.starts_with(self.root) {
            return Err(format!("{shown} is outside the program's directory"));
        }
        if self.keys.len() > 500 {
            return Err("it names more than 500 files".into());
        }
        let text = std::fs::read_to_string(&real).map_err(|e| format!("{shown}: {e}"))?;
        let mut doc = value_of(&text).map_err(|why| format!("{shown}: {why}"))?;
        if !doc.is_object() {
            return Err(format!("{shown}: a schema is an object, and this is none"));
        }
        // `pet.schema.json` is `pet`.
        let name = real.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = name.unwrap_or_default();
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
        self.point(&mut doc, &key, real.parent().unwrap_or(self.root), 0)?;
        self.docs.insert(key.clone(), doc);
        Ok(key)
    }

    /// Every `$ref` of a file, as the files together have it.
    fn point(&mut self, v: &mut Value, key: &str, dir: &Path, deep: usize) -> Result<(), String> {
        if deep > 100 {
            return Err("it is nested more than 100 deep".into());
        }
        match v {
            Value::Array(all) => {
                for v in all {
                    self.point(v, key, dir, deep + 1)?;
                }
            }
            Value::Object(all) => {
                if let Some(Value::String(r)) = all.get_mut("$ref") {
                    let (file, at) = r.split_once('#').unwrap_or((r.as_str(), ""));
                    if !at.is_empty() && !at.starts_with('/') {
                        return Err(format!(
                            "`$ref: {r}` names a place by a word (an anchor): name it by its path, `#/$defs/...`"
                        ));
                    }
                    if file.contains("://") || file.starts_with("urn:") {
                        return Err(format!(
                            "`$ref: {r}` is at an address: a program reads its own files when it is checked and nothing from the network. Keep that schema beside this one, and name the file"
                        ));
                    }
                    let key = match file {
                        "" => key.to_string(),
                        file => {
                            let to = dir.join(percent(file));
                            self.read(&to)
                                .map_err(|why| format!("`$ref: {r}`: {why}"))?
                        }
                    };
                    *r = format!("#/files/{key}{}", percent(at));
                }
                for v in all.values_mut() {
                    self.point(v, key, dir, deep + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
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

impl Writer<'_> {
    /// The type a program names, from where its schema is.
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
        let (ty, _) = self.shape(v, name, Some(whole));
        self.exact = None;
        if ty == name {
            return Ok(());
        }
        // Why it is none, as near as can be said.
        let fields = v["properties"].as_object();
        let must = required(v);
        if let Some(odd) =
            (fields.into_iter().flatten()).find(|(k, _)| must.contains(k.as_str()) && !is_a_name(k))
        {
            return Err(format!(
                "its field {:?} must be there, and that is no name a field can have here: read the value as `Json`",
                odd.0
            ));
        }
        Err(match ty.as_str() {
            "Json" => "it is not one record, nor one of a few texts: where a value may have several forms, read it as `Json`".to_string(),
            ty => {
                let mut besides = self.held_to("x", v, ty, 0, &mut vec![]).into_iter();
                let besides: Vec<String> = besides.by_ref().map(|(_, says)| says).collect();
                let besides = match besides.is_empty() {
                    true => String::new(),
                    false => format!(
                        "; what it is held to besides ({}) goes in a `require` of the record it stands in, or an `ensure` where it comes in",
                        besides.join(", ")
                    ),
                };
                format!("it is no record and not one of a few texts: write `{ty}` where `{name}` is meant{besides}")
            }
        })
    }

    /// The schemas that all hold for a value: one, what it is made of by
    /// `allOf`, and the one it is when it may also be null.
    fn all_of<'v>(&'v self, v: &'v Value, deep: usize, out: &mut Vec<&'v Value>) {
        let Some((v, _)) = follow(self.doc, v).filter(|_| deep < 12) else {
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
        let mut looser = vec![];
        let all = self.held_to(k, v, ty, 0, &mut looser);
        for why in looser {
            self.looser.push(format!("of `{k}`, {why}"));
        }
        (all.into_iter())
            .map(|(cond, says)| {
                let cond = match may_miss {
                    true if cond.contains("||") => format!("{k} == none || ({cond})"),
                    true => format!("{k} == none || {cond}"),
                    false => cond,
                };
                let says = says.replace('\\', "\\\\").replace('"', "\\\"");
                let says = says.replace('{', "\\{").replace('}', "\\}");
                format!("require {cond} else \"`{k}` {says}\"")
            })
            .collect()
    }

    /// Each condition on a value called `x`, and what it says of it.
    fn held_to(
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
            for k in UNSAID.iter().filter(|k| v.get(**k).is_some()) {
                // A record says it where it is written.
                if !v["properties"].is_object() {
                    looser.push(format!("what `{k}` says"));
                }
            }
            let forms = ["anyOf", "oneOf"].iter().filter_map(|k| v[*k].as_array());
            let several = forms
                .flatten()
                .filter(|p| p["type"] != json!("null"))
                .count()
                > 1;
            if several {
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
            self.looser.push(format!("what `{k}` says of {name}"));
        }
        if shape["additionalProperties"] == json!(false) {
            self.looser.push(format!(
                "that {name} has no other fields (`additionalProperties: false`): one more is let through"
            ));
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
                (text && !other.contains(&of)).then(|| format!("`{k}` ({of})"))
            })
            .collect();
        if !forms.is_empty() {
            let them = words(&forms.join(", "), 300);
            self.looser
                .push(format!("the `format` of {them}: any text is taken there"));
        }
        if shape["anyOf"].is_array() || shape["oneOf"].is_array() {
            self.looser
                .push(format!("which of several forms {name} has"));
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
