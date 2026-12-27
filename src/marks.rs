//! What a program, a workflow and a task say of themselves for the people and
//! the machines that look after them: a version, tags, and whatever else they
//! keep (`metadata`). None of it changes what a run does, so none of it is in
//! the plan: a run begun under version 1.4.0 goes on when only that word is
//! new.

use crate::ast::{File, Marks, Type, TypeDecl, Workflow};
use crate::lexer::{lex, Tok};
use serde_json::{json, Map, Value};

/// The type `this_run()` gives.
pub const THIS: &str = "ThisRun";

/// This Leash's own version.
pub const LEASH: &str = env!("CARGO_PKG_VERSION");

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.version.is_none() && self.tags.is_empty() && self.metadata.is_empty()
    }

    pub fn facts(&self) -> Map<String, Value> {
        self.metadata.iter().cloned().collect()
    }
}

/// What a run of this workflow carries: the program's words and the
/// workflow's own, which stand in the place of the program's. `Null` where
/// neither says any.
pub fn of(file: &File, wf: &Workflow) -> Value {
    let own = &wf.body.marks;
    let mut out = Map::new();
    let mut tags = vec![];
    let mut facts = Map::new();
    if let Some(p) = &file.program {
        out.insert("program".into(), json!(p.name));
        tags.extend(p.marks.tags.iter().cloned());
        facts.extend(p.marks.facts());
    }
    let whole = file.program.as_ref().and_then(|p| p.marks.version.as_ref());
    if let Some(v) = own.version.as_ref().or(whole) {
        out.insert("version".into(), json!(v));
    }
    for t in &own.tags {
        // `region=us` of a workflow stands in the place of the program's
        // `region=eu`.
        if let Some((key, _)) = t.split_once('=') {
            tags.retain(|p: &String| p.split_once('=').is_none_or(|(k, _)| k != key));
        }
        if !tags.contains(t) {
            tags.push(t.clone());
        }
    }
    facts.extend(own.facts());
    if !tags.is_empty() {
        out.insert("tags".into(), json!(tags));
    }
    if !facts.is_empty() {
        out.insert("metadata".into(), Value::Object(facts));
    }
    match out.is_empty() {
        true => Value::Null,
        false => Value::Object(out),
    }
}

/// What the program says of itself as a whole.
pub fn program(file: &File) -> Value {
    let Some(p) = &file.program else {
        return Value::Null;
    };
    let mut out = json!({"name": p.name});
    for (k, v) in [
        ("version", &p.marks.version),
        ("title", &p.title),
        ("summary", &p.summary),
        ("leash", &p.leash),
    ] {
        if let Some(v) = v {
            out[k] = json!(v);
        }
    }
    if !p.marks.tags.is_empty() {
        out["tags"] = json!(p.marks.tags);
    }
    if !p.marks.metadata.is_empty() {
        out["metadata"] = Value::Object(p.marks.facts());
    }
    out
}

/// A file's source without what it says of itself, for the plan to be made
/// of: `aside` is where the parser found each (its line, its first word, and
/// how many times the line had that word before it).
pub fn left_out(src: &str, aside: &[(usize, String, usize)]) -> String {
    let Some(toks) = (!aside.is_empty()).then(|| lex(src).ok()).flatten() else {
        return src.to_string();
    };
    let mut out = src.as_bytes().to_vec();
    for (line, word, nth) in aside {
        let from = toks.partition_point(|t| t.line < *line);
        let Some(at) = (from..toks.len())
            .take_while(|i| toks[*i].line == *line)
            .filter(|i| match &toks[*i].tok {
                Tok::Ident(w) => w == word,
                Tok::Sym(w) => w == word,
                _ => false,
            })
            .nth(*nth)
        else {
            continue;
        };
        // To the end of its value: a text, or what its brackets hold.
        let mut open = 0;
        let end = (at..toks.len()).find(|i| {
            match &toks[*i].tok {
                Tok::Sym("{" | "[") => open += 1,
                Tok::Sym("}" | "]") => open -= 1,
                Tok::Str(_) => {}
                _ => return false,
            }
            open == 0
        });
        for b in &mut out[toks[at].start..end.map_or(toks[at].end, |i| toks[i].end)] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    // (Whole tokens were blanked, so it is still text.)
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

/// Whether a run that carries `marks` has this tag: `orders`, `region=eu`,
/// or `region` whatever it says.
pub fn tagged(marks: &Value, tag: &str) -> bool {
    let has = |t: &Value| {
        let t = t.as_str().unwrap_or_default();
        t == tag || t.split_once('=').is_some_and(|(key, _)| key == tag)
    };
    (marks["tags"].as_array().into_iter().flatten()).any(has)
}

/// The three numbers of a version that may leave out the last ones (`2.9`).
fn numbers(v: &str) -> Option<[u64; 3]> {
    let mut out = [0; 3];
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() > 3 {
        return None;
    }
    for (o, p) in out.iter_mut().zip(&parts) {
        let plain = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        *o = plain.then(|| p.parse().ok()).flatten()?;
    }
    Some(out)
}

/// Why this Leash does not play a program that says `leash: "2.9"`: it is
/// played by that version and those after it, up to the next first number.
pub fn unplayed(wanted: &str) -> Option<String> {
    let Some(from) = numbers(wanted) else {
        return Some(format!(
            "`leash: \"{wanted}\"`: the version of Leash a program is written for is one number to three: \"2\", \"2.9\", \"2.9.1\""
        ));
    };
    let mine = numbers(LEASH.split(['-', '+']).next().unwrap_or_default())?;
    if mine < from {
        return Some(format!(
            "this program is written for Leash {wanted} or later, and this is Leash {LEASH}: `leash --version` says which is installed, and a later one is to be put in its place"
        ));
    }
    (mine[0] > from[0]).then(|| {
        format!(
            "this program is written for Leash {wanted}, and this is Leash {LEASH}, where what it says may mean something else: once its tests pass here, write `leash: \"{}\"`",
            mine[0]
        )
    })
}

/// Why a file is not to be read by this Leash, where it says so itself:
/// looked for before anything else of it, for what a later version brought
/// would be shown as so many faults of the program.
pub fn too_new(src: &str) -> Option<(usize, String)> {
    let at = src
        .match_indices("program")
        .find(|(at, _)| src[..*at].is_empty() || src[..*at].ends_with('\n'))?;
    let head = &src[at.0..];
    let open = head.find('{')?;
    let mut rest = &head[open + 1..];
    // Up to the end of what is on the lines before the next declaration.
    let end = rest.find("\n}").unwrap_or(rest.len());
    rest = &rest[..end];
    let said = rest.match_indices("leash").find_map(|(i, w)| {
        let own = rest[..i].chars().next_back();
        if own.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '"') {
            return None;
        }
        let after = rest[i + w.len()..].trim_start().strip_prefix(':')?;
        let text = after.trim_start().strip_prefix('"')?;
        Some((i, text.split('"').next()?))
    });
    let (i, wanted) = said?;
    numbers(wanted)?;
    let line = src[..at.0 + open + 1 + i].matches('\n').count() + 1;
    unplayed(wanted).map(|why| (line, why))
}

/// The type of `this_run()`, where a program reads it.
pub fn derive_types(file: &mut File) -> Vec<String> {
    if !file.asked.contains(THIS) || file.types.iter().any(|t| t.name == THIS) {
        return vec![];
    }
    let some = |t: Type| Type::Optional(Box::new(t));
    let all = [
        (
            "id",
            Type::Text,
            "the name the run goes by, as `run_id()` gives it",
        ),
        ("workflow", Type::Text, "the workflow the run is of"),
        ("started", Type::Text, "when it began, in UTC"),
        (
            "program",
            some(Type::Text),
            "the name of `program NAME { ... }`",
        ),
        (
            "version",
            some(Type::Text),
            "its `version:`, or the workflow's own",
        ),
        (
            "tags",
            Type::List(Box::new(Type::Text)),
            "its tags and the workflow's: `orders`, `region=eu`",
        ),
        (
            "metadata",
            Type::Json,
            "its `metadata:`, and the workflow's in its place",
        ),
        ("plan", Type::Text, "what `run_version()` gives"),
        ("leash", Type::Text, "the version of Leash that plays it"),
    ];
    file.types.push(TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: THIS.to_string(),
        params: vec![],
        labels: vec![],
        origin: None,
        fields: (all.iter())
            .map(|(n, t, _)| (n.to_string(), t.clone()))
            .collect(),
        docs: (all.iter())
            .map(|(n, _, d)| (n.to_string(), d.to_string()))
            .collect(),
        choices: vec![],
        untrusted: vec![],
        variants: vec![],
        line: 0,
    });
    vec![]
}

/// A version is three numbers, and what may follow them: `1.4.0`,
/// `2.0.0-beta.1`, `1.4.0+eu`.
pub fn is_version(v: &str) -> bool {
    let (rest, build) = v.split_once('+').map_or((v, None), |(r, b)| (r, Some(b)));
    let (numbers, pre) = rest
        .split_once('-')
        .map_or((rest, None), |(n, p)| (n, Some(p)));
    let parts: Vec<&str> = numbers.split('.').collect();
    let number = |n: &&str| {
        !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && (*n == "0" || !n.starts_with('0'))
    };
    let words = |w: &str| {
        w.split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    };
    parts.len() == 3 && parts.iter().all(number) && pre.is_none_or(words) && build.is_none_or(words)
}
