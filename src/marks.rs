//! What a program, a workflow and a task say of themselves for the people and
//! the machines that look after them: a version, tags, and whatever else they
//! keep (`metadata`). None of it changes what a run does, so none of it is in
//! the plan: a run begun under version 1.4.0 goes on when only that word is
//! new.

use crate::ast::{File, Marks, Workflow};
use crate::lexer::{lex, Tok};
use serde_json::{json, Map, Value};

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
            .filter(|i| matches!(&toks[*i].tok, Tok::Ident(w) if w == word))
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

/// Whether a run that carries `marks` has this tag.
pub fn tagged(marks: &Value, tag: &str) -> bool {
    (marks["tags"].as_array().into_iter().flatten()).any(|t| t == tag)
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
