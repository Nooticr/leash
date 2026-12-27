//! What a schema says of the fields of a record together: `if` and `then`,
//! `not`, `dependentRequired`, one of several forms (`oneOf`, `anyOf`). Each is
//! written as one `require` of the type, or it is said that the type is looser.
//!
//! A record of several forms is one type with the fields of them all, those
//! that not every form needs being `?`, and is held to being one of the forms.

use super::*;

/// The keywords that say something of the fields together.
pub(super) const TOGETHER: [&str; 10] = [
    "anyOf",
    "oneOf",
    "not",
    "if",
    "dependentRequired",
    "dependentSchemas",
    "dependencies",
    "minProperties",
    "maxProperties",
    "const",
];

/// What only tells of a value, and holds it to nothing.
pub(super) const TOLD: [&str; 16] = [
    "title",
    "description",
    "$comment",
    "example",
    "examples",
    "default",
    "deprecated",
    "readOnly",
    "writeOnly",
    "discriminator",
    "externalDocs",
    "$id",
    "$schema",
    "$defs",
    "definitions",
    "nullable",
];

/// The names a field may have, by which no condition reads it: there they are
/// words of the language.
pub(super) const UNREAD: [&str; 5] = ["and", "else", "let", "not", "return"];

/// Whether a type read from a schema may have a field of this name. One called
/// `none` would be what `== none` compares with in every other condition.
pub(super) fn is_a_field(k: &str) -> bool {
    is_a_name(k) && !["none", "true", "false"].contains(&k)
}

/// How many parts of a schema are asked of a record at most, met again and
/// again by the references to them, and how long one condition may be.
const PARTS: usize = 5_000;
const LONG: usize = 20_000;
const IN_A_ROW: usize = 300;

/// A field of the record that is written: its type, whether it may be none,
/// and what its schema is.
pub(super) struct Made {
    pub ty: String,
    pub may_miss: bool,
    pub schema: Value,
}

/// The fields of the record that is written, and whether it takes no other.
#[derive(Default)]
pub(super) struct Fields {
    pub of: HashMap<String, Made>,
    pub closed: bool,
}

impl Fields {
    fn names(&self) -> Vec<&String> {
        let mut all: Vec<&String> = self.of.keys().collect();
        all.sort();
        all
    }
}

/// A condition on a record, held apart until it is written: turned round, it
/// is to read as what it says, `kind != "card"` and not `!(kind == "card")`.
#[derive(Clone, PartialEq)]
enum Cond {
    Yes,
    No,
    /// As the program asks it and as a person says it, and both turned round.
    Is([String; 4]),
    All(Vec<Cond>),
    Any(Vec<Cond>),
    /// One of them and no other.
    One(Vec<Cond>),
    When(Box<Cond>, Box<Cond>),
    Not(Box<Cond>),
}

use Cond::*;

fn is(cond: String, says: String) -> Cond {
    let not = format!("!({cond})");
    let says_not = format!("not ({says})");
    Is([cond, says, not, says_not])
}

fn not(c: Cond) -> Cond {
    match c {
        Yes => No,
        No => Yes,
        Is([c, says, not, says_not]) => Is([not, says_not, c, says]),
        All(all) => Any(all.into_iter().map(not).collect()),
        Any(all) => All(all.into_iter().map(not).collect()),
        When(when, so) => joined(vec![*when, not(*so)], false),
        Not(c) => *c,
        One(all) => Not(Box::new(One(all))),
    }
}

/// All of them, or (`any`) one of them at least.
fn joined(all: Vec<Cond>, any: bool) -> Cond {
    let (ends, goes_on) = if any { (Yes, No) } else { (No, Yes) };
    let mut left: Vec<Cond> = vec![];
    for c in all {
        let parts = match c {
            All(more) if !any => more,
            Any(more) if any => more,
            c => vec![c],
        };
        for c in parts {
            if c == ends || left.contains(&not(c.clone())) {
                return ends;
            }
            if c != goes_on && !left.contains(&c) {
                left.push(c);
            }
        }
    }
    match (left.len(), any) {
        (0, _) => goes_on,
        (1, _) => left.remove(0),
        (_, true) => Any(left),
        (_, false) => All(left),
    }
}

/// `if` this, that.
fn then(when: Cond, so: Cond) -> Cond {
    match (when, so) {
        (No, _) | (_, Yes) => Yes,
        (Yes, so) => so,
        (when, No) => not(when),
        (when, All(all)) if when.size() * all.len() <= PARTS => {
            let each = apart(all).into_iter();
            let each = each.map(|so| When(Box::new(when.clone()), Box::new(so)));
            joined(each.collect(), false)
        }
        (when, so) => When(Box::new(when), Box::new(so)),
    }
}

/// The parts of an `All`, each to be asked by itself: one that reads a field
/// which may be none keeps beside it that the field is there.
fn apart(all: Vec<Cond>) -> Vec<Cond> {
    let there = |c: &Cond| match c {
        Is([c, ..]) => (c.strip_suffix(" != none"))
            .filter(|k| is_a_field(k))
            .map(String::from),
        _ => None,
    };
    let asked: Vec<String> = all.iter().filter_map(there).collect();
    let mut said = HashSet::new();
    let mut out = vec![];
    for c in &all {
        if there(c).is_some() {
            continue;
        }
        let (cond, _) = c.written();
        let mut words = cond.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let reads: HashSet<&str> = words.by_ref().collect();
        let first = |k: &str| {
            let asks = [format!("{k} == none"), format!("{k} != none")];
            reads.contains(k) && !asks.iter().any(|a| cond.contains(a))
        };
        let mut with: Vec<Cond> = vec![];
        for (k, c) in all.iter().filter_map(|c| Some((there(c)?, c))) {
            if asked.contains(&k) && first(&k) {
                said.insert(k);
                with.push(c.clone());
            }
        }
        with.push(c.clone());
        out.push(joined(with, false));
    }
    let alone = |c: &&Cond| there(c).is_some_and(|k| !said.contains(&k));
    let mut first: Vec<Cond> = all.iter().filter(alone).cloned().collect();
    first.append(&mut out);
    first
}

/// One of them and no other.
fn one_only(all: Vec<Cond>) -> Cond {
    let sure = all.iter().filter(|c| **c == Yes).count();
    let mut rest: Vec<Cond> = (all.into_iter())
        .filter(|c| !matches!(c, Yes | No))
        .collect();
    match (sure, rest.len()) {
        (0, 0) | (2.., _) => No,
        (1, _) => joined(rest.into_iter().map(not).collect(), false),
        (_, 1) => rest.remove(0),
        _ => One(rest),
    }
}

impl Cond {
    /// How many things it asks.
    fn size(&self) -> usize {
        match self {
            Yes | No | Is(_) => 1,
            All(all) | Any(all) | One(all) => all.iter().map(Cond::size).sum(),
            When(when, so) => when.size() + so.size(),
            Not(c) => c.size(),
        }
    }

    /// As the program asks it, and as a person says it.
    fn written(&self) -> (String, String) {
        let put = |all: &[Cond], op: &str, word: &str| {
            let (conds, says): (Vec<_>, Vec<_>) = all.iter().map(Cond::in_brackets).unzip();
            (conds.join(op), says.join(word))
        };
        match self {
            Yes => ("true".into(), "it is anything".into()),
            No => ("false".into(), "it can never be".into()),
            Is([cond, says, ..]) => (cond.clone(), says.clone()),
            All(all) => put(all, " && ", " and "),
            Any(all) => put(all, " || ", " or "),
            When(when, so) => {
                let either = vec![not((**when).clone()), (**so).clone()];
                let (cond, _) = joined(either, true).written();
                let says = format!("where {}, {}", when.written().1, so.written().1);
                (cond, says)
            }
            Not(c) => {
                let (cond, says) = c.written();
                (format!("!({cond})"), format!("not ({says})"))
            }
            One(all) => {
                let conds: Vec<String> = all.iter().map(|c| c.written().0).collect();
                let says: Vec<String> = all.iter().map(|c| c.written().1).collect();
                let cond = match &conds[..] {
                    [a, b] => format!("({a}) != ({b})"),
                    all => format!("[{}].filter(it => it).len == 1", all.join(", ")),
                };
                let says = says.join("; or ");
                (cond, format!("one of these and no other: {says}"))
            }
        }
    }

    fn in_brackets(&self) -> (String, String) {
        let (cond, says) = self.written();
        match self {
            Is(_) if cond.contains(" || ") || cond.contains(" && ") => (format!("({cond})"), says),
            Yes | No | Is(_) | Not(_) => (cond, says),
            _ => (format!("({cond})"), format!("({says})")),
        }
    }
}

/// The forms of `anyOf` or `oneOf`, beside its being null.
fn forms_of<'v>(v: &'v Value, k: &str) -> Vec<&'v Value> {
    let all = v[k].as_array().into_iter().flatten();
    all.filter(|p| p["type"] != json!("null")).collect()
}

/// That of a field that is one thing in one form, and another in the next:
/// any JSON to the program, and held to by the whole schema.
fn any_kind() -> Value {
    json!({"type": ["array", "boolean", "null", "number", "object", "string"]})
}

/// Whether a schema says nothing of a value.
fn any_value(v: &Value) -> bool {
    *v == json!(true)
        || v.as_object()
            .is_some_and(|o| o.keys().all(|k| TOLD.contains(&k.as_str())))
}

/// The values a schema lists, where it does.
fn listed(v: &Value) -> Option<Vec<&Value>> {
    match (v.get("const"), v["enum"].as_array()) {
        (Some(c), _) => Some(vec![c]),
        (None, Some(all)) => Some(all.iter().collect()),
        _ => None,
    }
}

fn words_of(v: &Value) -> Option<Vec<Value>> {
    let all = listed(v)?;
    (all.iter().all(|w| w.is_string())).then(|| all.into_iter().cloned().collect())
}

/// What kind of value a schema says, by its type or by what it lists.
fn kind_of(v: &Value) -> Option<&str> {
    if let Some(t @ ("string" | "integer" | "number" | "boolean" | "array")) = v["type"].as_str() {
        return Some(t);
    }
    let all = listed(v).filter(|_| v["type"].is_null())?;
    let of = |is: fn(&Value) -> bool| all.iter().all(|v| is(v));
    match () {
        _ if of(Value::is_string) => Some("string"),
        _ if of(Value::is_i64) => Some("integer"),
        _ if of(Value::is_number) => Some("number"),
        _ if of(Value::is_boolean) => Some("boolean"),
        _ => None,
    }
}

impl Writer<'_> {
    /// The record that a shape of several forms is, with the fields of all of
    /// them. `None` where the forms are no records, or one field is of another
    /// type in each.
    pub(super) fn merged(&self, shape: &Value, deep: usize) -> Option<Value> {
        if deep == 0 {
            self.met.set(0);
        }
        if deep > 8 || !self.goes_on() {
            return None;
        }
        let mut parts = vec![];
        self.all_of(shape, 0, &mut parts);
        let record = |v: &Value| match &v["type"] {
            Value::Null => v.get("enum").is_none() && v.get("items").is_none(),
            Value::Array(all) => all.iter().all(|t| *t == "object" || *t == "null"),
            t => *t == "object",
        };
        // (With the fields of a union of one form, which is that form.)
        let mut out = match self.beside(shape) {
            Some(all) => self.joined(&all, 0),
            None => self.joined(shape, 0),
        };
        if !record(&out) {
            return None;
        }
        let mut fields = out["properties"].as_object().cloned().unwrap_or_default();
        // What the record itself says of a field holds in every form.
        let own: HashSet<String> = (fields.iter())
            .filter(|(_, v)| !any_value(v))
            .map(|(k, _)| k.clone())
            .collect();
        let mut must: HashSet<String> = required(&out).into_iter().map(String::from).collect();
        let mut several = false;
        let whole = |v: &Value| -> Option<Value> {
            let (v, _) = follow(self.doc, v)?;
            if !v.is_object() || !record(v) {
                return None;
            }
            Some(self.merged(v, deep + 1).unwrap_or(self.joined(v, 0)))
        };
        let mut from_forms: HashSet<String> = HashSet::new();
        let mut put = |k: &String, v: Value| -> Option<()> {
            let v = match fields.get(k) {
                Some(there) if from_forms.contains(k) => self.either(there, &v),
                _ => v,
            };
            from_forms.insert(k.clone());
            fields.insert(k.clone(), v);
            Some(())
        };
        for v in &parts {
            for k in ["anyOf", "oneOf"] {
                let forms = forms_of(v, k);
                if forms.len() < 2 {
                    continue;
                }
                several = true;
                let forms: Option<Vec<Value>> = forms.into_iter().map(whole).collect();
                let forms = forms?;
                let mut names: Vec<&String> = vec![];
                let mut every: Option<HashSet<String>> = None;
                for form in &forms {
                    names.extend(
                        form["properties"]
                            .as_object()
                            .into_iter()
                            .flat_map(Map::keys),
                    );
                    let needs = required(form).into_iter().map(String::from);
                    every = Some(match every {
                        None => needs.collect(),
                        Some(all) => needs.filter(|n| all.contains(n)).collect(),
                    });
                }
                must.extend(every.into_iter().flatten());
                let mut said: HashMap<&String, Vec<&Value>> = HashMap::new();
                for form in &forms {
                    for (n, v) in form["properties"].as_object().into_iter().flatten() {
                        said.entry(n).or_default().push(v);
                    }
                }
                let mut seen = HashSet::new();
                names.retain(|n| !own.contains(*n) && seen.insert(*n));
                for n in names {
                    let all = &said[n];
                    // Every form says the same of it: the record does.
                    if all.len() == forms.len() && all.iter().all(|v| *v == all[0]) {
                        put(n, all[0].clone())?;
                        continue;
                    }
                    // Else its type is one, and each form asks its own of it.
                    let mut one = self.bare(all[0], true);
                    for v in &all[1..] {
                        one = self.either(&one, &self.bare(v, true));
                    }
                    put(n, one)?;
                }
            }
            let each = v["dependentSchemas"].as_object().into_iter().flatten();
            let asked = each
                .map(|(_, v)| v)
                .chain([&v["if"], &v["then"], &v["else"]]);
            for v in asked.filter(|v| v["properties"].is_object()) {
                several = true;
                let form = whole(v)?;
                for (k, v) in form["properties"].as_object().into_iter().flatten() {
                    if !own.contains(k) {
                        put(k, self.bare(v, false))?;
                    }
                }
            }
        }
        if !several || fields.is_empty() {
            return None;
        }
        out["properties"] = Value::Object(fields);
        let mut must: Vec<String> = must.into_iter().collect();
        must.sort();
        out["required"] = json!(must);
        Some(out)
    }

    /// Whether a schema lets a value be null beside what else it is.
    pub(super) fn null_or(&self, v: &Value) -> bool {
        let forms = ["anyOf", "oneOf"].iter().filter_map(|k| v[*k].as_array());
        forms.flatten().any(|v| v["type"] == json!("null"))
    }

    /// The record that a schema is by itself and by the records it is made of,
    /// where it says more than the name of one.
    pub(super) fn beside(&self, v: &Value) -> Option<Value> {
        let of = ["allOf", "anyOf", "oneOf"];
        let more = |k: &str| k != "type" && !of.contains(&k) && !TOLD.contains(&k);
        let own = v.as_object()?.keys().any(|k| more(k));
        let mut lists: Vec<(&str, Vec<&Value>)> = of.iter().map(|k| (*k, forms_of(v, k))).collect();
        lists.retain(|(k, l)| *k == "allOf" || l.len() == 1);
        let parts: Vec<&Value> = lists.iter().flat_map(|(_, l)| l.iter().copied()).collect();
        let several = of[1..].iter().any(|k| forms_of(v, k).len() > 1);
        if !own && !several && parts.iter().filter(|p| !any_value(p)).count() < 2 {
            return None;
        }
        // Each part beside the others, as the parts of one `allOf`.
        let mut all = v.clone();
        for (k, _) in lists.iter().filter(|(k, _)| *k != "allOf") {
            all.as_object_mut()?.remove(*k);
        }
        if !parts.is_empty() {
            all["allOf"] = json!(parts);
        }
        let whole = self.joined(&all, 0);
        let fields = whole["properties"].as_object();
        fields.is_some_and(|f| !f.is_empty()).then_some(all)
    }

    /// The type a schema says, without what it holds a value to: that is asked
    /// where the schema is met. With `words`, a choice stays one.
    fn bare(&self, v: &Value, words: bool) -> Value {
        let Some((own, _)) = follow(self.doc, v) else {
            return v.clone();
        };
        let kind = match (kind_of(own), &own["type"]) {
            (_, Value::Array(all)) => {
                let plain = ["string", "integer", "number", "boolean", "null"];
                match all.iter().all(|t| plain.iter().any(|p| t == p)) {
                    true => own["type"].clone(),
                    false => return v.clone(),
                }
            }
            (Some(k), _) => json!(k),
            _ => return v.clone(),
        };
        let mut out = json!({ "type": kind });
        for k in ["description", "nullable"] {
            if let Some(v) = own.get(k) {
                out[k] = v.clone();
            }
        }
        if kind == "array" {
            if let Some(items) = own.get("items") {
                out["items"] = self.bare(items, words);
            }
        }
        if own["format"] == "binary" {
            out["format"] = json!("binary");
        }
        if let Some(all) = words_of(own).filter(|_| words) {
            out["enum"] = json!(all);
        }
        out
    }

    /// What a field is that has this schema in one form and that in another.
    fn either(&self, a: &Value, b: &Value) -> Value {
        let null = |v: &Value| v["type"] == json!("null");
        match (null(a), null(b)) {
            (true, true) => a.clone(),
            (false, false) => self.one_of_two(a, b).unwrap_or_else(any_kind),
            (left, _) => {
                let mut of = self.bare(if left { b } else { a }, true);
                match of["type"].as_str().map(String::from) {
                    Some(t) => of["type"] = json!([t, "null"]),
                    None => return any_kind(),
                }
                of
            }
        }
    }

    fn one_of_two(&self, a: &Value, b: &Value) -> Option<Value> {
        if *a == any_kind() || *b == any_kind() {
            return None;
        }
        if a == b || any_value(b) {
            return Some(a.clone());
        }
        if any_value(a) {
            return Some(b.clone());
        }
        let (x, _) = follow(self.doc, a)?;
        let (y, _) = follow(self.doc, b)?;
        // Not of a type by itself: of the other's.
        for (this, that) in [(x, b), (y, a)] {
            if this["type"].is_null() && kind_of(this).is_none() && kind_of(that).is_some() {
                return Some(self.bare(that, true));
            }
        }
        if let (Some(mut all), Some(more)) = (words_of(x), words_of(y)) {
            all.extend(more);
            let mut seen = HashSet::new();
            all.retain(|w| seen.insert(w.to_string()));
            return Some(json!({"type": "string", "enum": all}));
        }
        let (a, b) = (self.bare(a, false), self.bare(b, false));
        let kind = |v: &Value| v["type"].clone();
        (kind(&a) == kind(&b) && a.get("items") == b.get("items") && kind(&a) != "object")
            .then_some(a)
    }

    /// The `require`s that say what a record's schema says of its fields
    /// together, and what it says that cannot be asked.
    pub(super) fn together(&mut self, shape: &Value, name: &str, made: &Fields) -> Vec<String> {
        let mut parts = vec![];
        self.all_of(shape, 0, &mut parts);
        let (mut rules, mut looser) = (vec![], vec![]);
        self.met.set(0);
        for v in parts {
            let mut said: Vec<(&str, Option<Cond>)> = vec![];
            for k in TOGETHER {
                let Some(of) = v.get(k) else { continue };
                let one = |v: &Value| self.cond_of(v, made, 0);
                let cond = match k {
                    "anyOf" | "oneOf" => match &forms_of(v, k)[..] {
                        real if real.len() < 2 => continue,
                        real => self.of_forms(real, k == "oneOf", made, 0),
                    },
                    "not" => one(of).map(not),
                    "if" => self.when(v, made, 0),
                    "const" => None,
                    "minProperties" | "maxProperties" => self.how_many(k, of, made),
                    _ => self.with(of, made, 0),
                };
                said.push((k, cond));
            }
            // A field of which two parts of an `allOf` say something has the
            // type the last one says, and is held to the others here.
            for (k, of) in v["properties"].as_object().into_iter().flatten() {
                if made.of.get(k).is_some_and(|m| m.schema != *of) {
                    said.push(("allOf", self.field(k, of, made, false)));
                }
            }
            let mut must: Vec<&str> = required(v).into_iter().collect();
            must.sort_unstable();
            for n in must {
                if made.of.get(n).is_none_or(|m| m.may_miss) && !self.sure_null(n, made) {
                    said.push(("required", self.there(n, made)));
                }
            }
            for k in ["additionalProperties", "unevaluatedProperties"] {
                // (That it takes other fields, where it does, is said once.)
                let asked = made.closed || (k.starts_with('u') && self.takes_any(v, 0));
                if v[k] == json!(false) && v["patternProperties"].is_null() && asked {
                    said.push((k, self.no_more(v, k, made)));
                }
            }
            for (k, cond) in said {
                // One so long is no condition that anybody reads.
                let short = |c: &Cond| {
                    let (cond, _) = c.written();
                    let count = |op| cond.matches(op).count();
                    cond.len() <= LONG && count(" || ") + count(" && ") <= IN_A_ROW
                };
                match cond.filter(short) {
                    Some(Yes) => {}
                    // No value is ever what the schema says.
                    Some(No) => looser.push(format!("what `{k}` says of {name}: nothing meets it")),
                    Some(cond) => {
                        // Each on its own line, so that what is wrong is told by itself.
                        let each = match cond {
                            All(all) => apart(all),
                            c => vec![c],
                        };
                        for c in each {
                            let (cond, says) = c.written();
                            let says = says.replace('\\', "\\\\").replace('"', "\\\"");
                            let says = says.replace('{', "\\{").replace('}', "\\}");
                            rules.push(format!("require {cond} else \"{says}\""));
                        }
                    }
                    _ if matches!(k, "anyOf" | "oneOf") => {
                        looser.push(format!("which of several forms {name} has"))
                    }
                    _ => looser.push(format!("what `{k}` says of {name}")),
                }
            }
        }
        self.looser.append(&mut looser);
        let mut seen = HashSet::new();
        rules.retain(|r| seen.insert(r.clone()));
        rules
    }

    /// Whether a value of it has no field but those the schema names.
    pub(super) fn closed(&self, v: &Value, deep: usize) -> bool {
        let mut parts = vec![];
        self.all_of(v, 0, &mut parts);
        parts.into_iter().any(|v| {
            if deep > 8 || self.enough() || !v["patternProperties"].is_null() {
                return false;
            }
            v["additionalProperties"] == json!(false)
                || (v["unevaluatedProperties"] == json!(false) && !self.takes_any(v, 0))
                || ["anyOf", "oneOf"].iter().any(|k| {
                    let forms = forms_of(v, k);
                    forms.len() > 1 && forms.iter().all(|f| self.closed(f, deep + 1))
                })
        })
    }

    /// Whether a part of it says of any other field what it is, so that it is
    /// one that `unevaluatedProperties` lets through.
    fn takes_any(&self, v: &Value, deep: usize) -> bool {
        let Some((v, _)) = follow(self.doc, v).filter(|_| deep < 8 && !self.enough()) else {
            return true;
        };
        let other = &v["additionalProperties"];
        let lists = ["allOf", "anyOf", "oneOf"]
            .iter()
            .filter_map(|k| v[*k].as_array());
        let one = ["if", "then", "else"].iter().filter_map(|k| v.get(*k));
        let each = v["dependentSchemas"].as_object().into_iter().flatten();
        !(other.is_null() || *other == json!(false))
            || !v["patternProperties"].is_null()
            || (deep > 0 && v["unevaluatedProperties"].is_object())
            || (deep > 0 && v["unevaluatedProperties"] == json!(true))
            || (lists.flatten().chain(one).chain(each.map(|(_, v)| v)))
                .any(|v| self.takes_any(v, deep + 1))
    }

    /// That of the record's fields those the schema does not name are not
    /// there. That there is no other its type says: where it does not, this
    /// cannot be asked.
    fn no_more(&self, v: &Value, by: &str, made: &Fields) -> Option<Cond> {
        if !made.closed {
            return None;
        }
        let mut named = vec![];
        if by == "additionalProperties" {
            named.push((v, Yes));
        } else {
            self.named_where(v, made, Yes, &mut named, 0)?;
        }
        let mut all = vec![];
        for n in made.names() {
            let by = named
                .iter()
                .filter(|(v, _)| v["properties"].get(n).is_some());
            let so = joined(by.map(|(_, c)| c.clone()).collect(), true);
            all.push(match so {
                Yes => continue,
                so => then(self.there(n, made)?, so),
            });
        }
        Some(joined(all, false))
    }

    /// Whether a field that must be there may be null: whether it is there is
    /// then not told, and the book says so.
    fn sure_null(&self, k: &str, made: &Fields) -> bool {
        (made.of.get(k)).is_some_and(|m| self.may_be_null(&m.schema) != Some(false))
    }

    /// How many of a record's fields are there.
    fn how_many(&self, by: &str, n: &Value, made: &Fields) -> Option<Cond> {
        let n = usize::try_from(n.as_u64()?).ok()?;
        let all: Option<Vec<Cond>> = made.names().iter().map(|k| self.there(k, made)).collect();
        // Of a record that takes other fields, those are counted too.
        let (sure, may): (Vec<Cond>, Vec<Cond>) = all?.into_iter().partition(|c| *c == Yes);
        let least = by == "minProperties";
        if (least && sure.len() >= n) || (!least && made.closed && made.of.len() <= n) {
            return Some(Yes);
        }
        if !made.closed {
            return None;
        }
        if (least && made.of.len() < n) || (!least && sure.len() > n) {
            return Some(No);
        }
        let left = n - sure.len();
        if least && left == 1 {
            return Some(joined(may, true));
        }
        let each: Vec<String> = may.iter().map(|c| c.written().0).collect();
        let op = if least { ">=" } else { "<=" };
        let word = if least { "at least" } else { "at most" };
        Some(is(
            format!("[{}].filter(it => it).len {op} {left}", each.join(", ")),
            format!("it has {word} {n} fields"),
        ))
    }

    /// Each part of a schema that may name a field, and where it does.
    fn named_where<'v>(
        &'v self,
        v: &'v Value,
        made: &Fields,
        when: Cond,
        out: &mut Vec<(&'v Value, Cond)>,
        deep: usize,
    ) -> Option<()> {
        if deep > 8 || !self.goes_on() {
            return None;
        }
        let (v, _) = follow(self.doc, v)?;
        out.push((v, when.clone()));
        for p in v["allOf"].as_array().into_iter().flatten() {
            self.named_where(p, made, when.clone(), out, deep + 1)?;
        }
        for k in ["anyOf", "oneOf"] {
            for f in forms_of(v, k) {
                let so = joined(vec![when.clone(), self.cond_of(f, made, deep + 1)?], false);
                self.named_where(f, made, so, out, deep + 1)?;
            }
        }
        if let Some(asked) = v.get("if") {
            let cond = self.cond_of(asked, made, deep + 1)?;
            let so = joined(vec![when.clone(), cond.clone()], false);
            self.named_where(asked, made, so.clone(), out, deep + 1)?;
            if let Some(v) = v.get("then") {
                self.named_where(v, made, so, out, deep + 1)?;
            }
            if let Some(v) = v.get("else") {
                let so = joined(vec![when.clone(), not(cond)], false);
                self.named_where(v, made, so, out, deep + 1)?;
            }
        }
        for (k, v) in v["dependentSchemas"].as_object().into_iter().flatten() {
            let so = joined(vec![when.clone(), self.there(k, made)?], false);
            self.named_where(v, made, so, out, deep + 1)?;
        }
        Some(())
    }

    /// Whether there are not too many parts yet.
    fn goes_on(&self) -> bool {
        self.met.set(self.met.get() + 1);
        self.met.get() <= PARTS && !self.enough()
    }

    fn of_forms(&self, forms: &[&Value], only: bool, made: &Fields, deep: usize) -> Option<Cond> {
        if forms.len() > IN_A_ROW {
            return None;
        }
        let all: Option<Vec<Cond>> = forms
            .iter()
            .map(|v| self.cond_of(v, made, deep + 1))
            .collect();
        Some(match only {
            true => one_only(all?),
            false => joined(all?, true),
        })
    }

    /// `if`, with its `then` and `else`.
    fn when(&self, v: &Value, made: &Fields, deep: usize) -> Option<Cond> {
        let cond = self.cond_of(&v["if"], made, deep + 1)?;
        let mut all = vec![];
        if let Some(so) = v.get("then") {
            all.push(then(cond.clone(), self.cond_of(so, made, deep + 1)?));
        }
        if let Some(so) = v.get("else") {
            all.push(then(not(cond), self.cond_of(so, made, deep + 1)?));
        }
        Some(joined(all, false))
    }

    /// `dependentRequired: { card: [address] }`: with a card, an address.
    fn with(&self, of: &Value, made: &Fields, deep: usize) -> Option<Cond> {
        let mut all = vec![];
        for (k, needs) in of.as_object()? {
            let so = match needs.as_array() {
                Some(names) => {
                    let each: Option<Vec<Cond>> = (names.iter())
                        .map(|n| self.there(n.as_str()?, made))
                        .collect();
                    joined(each?, false)
                }
                None => self.cond_of(needs, made, deep + 1)?,
            };
            all.push(then(self.there(k, made)?, so));
        }
        Some(joined(all, false))
    }

    /// Whether a field is there.
    fn there(&self, k: &str, made: &Fields) -> Option<Cond> {
        let Some(m) = made.of.get(k) else {
            // One the record does not have cannot be asked for.
            return None;
        };
        if !m.may_miss {
            return Some(Yes);
        }
        if UNREAD.contains(&k) || !is_a_field(k) {
            return None;
        }
        // Where it may be there and be null, whether it is there is not told.
        (!self.may_be_null(&m.schema)?).then(|| {
            Is([
                format!("{k} != none"),
                format!("`{k}` is there"),
                format!("{k} == none"),
                format!("`{k}` is not there"),
            ])
        })
    }

    fn may_be_null(&self, v: &Value) -> Option<bool> {
        let (own, _) = follow(self.doc, v)?;
        let all = |k: &str| own[k].as_array().into_iter().flatten();
        Some(
            // Any value at all is one that may be null.
            any_value(own)
                || own["nullable"] == json!(true)
                || own["type"] == json!("null")
                || own.get("const").is_some_and(Value::is_null)
                || all("type").any(|t| *t == json!("null"))
                || all("enum").any(Value::is_null)
                || (all("anyOf").chain(all("oneOf"))).any(|p| p["type"] == json!("null")),
        )
    }

    /// Whether a record is what this schema says, asked of its fields.
    /// `None` where that cannot be asked.
    fn cond_of(&self, v: &Value, made: &Fields, deep: usize) -> Option<Cond> {
        if deep > 12 || !self.goes_on() {
            return None;
        }
        match v {
            Value::Bool(yes) => return Some(if *yes { Yes } else { No }),
            Value::Object(_) => {}
            _ => return None,
        }
        let (v, _) = follow(self.doc, v)?;
        let all = v.as_object()?;
        let mut must: Vec<&str> = required(v).into_iter().collect();
        must.sort_unstable();
        let mut conds = vec![];
        for n in must {
            conds.push(self.there(n, made)?);
        }
        for (k, of) in all {
            match k.as_str() {
                "required" | "then" | "else" => {}
                "type" if of == "object" => {}
                "properties" => {
                    let must = required(v);
                    for (k, of) in of.as_object()? {
                        let sure = must.contains(k.as_str());
                        conds.push(self.field(k, of, made, sure)?);
                    }
                }
                "allOf" => {
                    for p in of.as_array()? {
                        conds.push(self.cond_of(p, made, deep + 1)?);
                    }
                }
                "anyOf" | "oneOf" => {
                    let forms: Vec<&Value> = of.as_array()?.iter().collect();
                    conds.push(self.of_forms(&forms, k == "oneOf", made, deep)?);
                }
                "not" => conds.push(not(self.cond_of(of, made, deep + 1)?)),
                "minProperties" | "maxProperties" => conds.push(self.how_many(k, of, made)?),
                "if" => conds.push(self.when(v, made, deep)?),
                "dependentRequired" | "dependentSchemas" | "dependencies" => {
                    conds.push(self.with(of, made, deep)?)
                }
                "additionalProperties" | "unevaluatedProperties" => match of {
                    Value::Bool(true) => {}
                    Value::Bool(false) => conds.push(self.no_more(v, k, made)?),
                    _ => return None,
                },
                k if TOLD.contains(&k) => {}
                _ => return None,
            }
        }
        Some(joined(conds, false)).filter(|c| c.size() <= PARTS)
    }

    /// Whether a field, where it is there, is what this schema says.
    /// (`sure`: that it is there has been asked.)
    fn field(&self, k: &str, of: &Value, made: &Fields, sure: bool) -> Option<Cond> {
        match of {
            Value::Bool(true) => return Some(Yes),
            Value::Bool(false) => return Some(not(self.there(k, made)?)),
            _ => {}
        }
        let Some(m) = made.of.get(k) else {
            // Nothing is said of a field that the record cannot have.
            return of.as_object().filter(|o| o.is_empty()).map(|_| Yes);
        };
        // The record's type holds it to that already.
        if any_value(of) || (*of == m.schema && m.ty.trim_end_matches('?') != "Json") {
            return Some(Yes);
        }
        if UNREAD.contains(&k) || !is_a_field(k) {
            return None;
        }
        let (v, _) = follow(self.doc, of)?;
        let texts = |all: Vec<&Value>| -> Option<Vec<String>> {
            all.into_iter()
                .map(|w| w.as_str().map(String::from))
                .collect()
        };
        let known = |v: &Value, more: &[&str]| {
            (v.as_object().into_iter().flatten())
                .all(|(k, _)| TOLD.contains(&k.as_str()) || more.contains(&k.as_str()))
        };
        let kind = v["type"].as_str().or_else(|| kind_of(v));
        let kinds = match (m.ty.as_str(), kind) {
            // Nothing says what kind it is: what is asked of it is asked of
            // the type the record gives it.
            (ty, None) => v.get("type").is_none() && listed(v).is_none() && ty != "Json",
            (ty, Some("string")) => ty == "Text" || self.choices.values().any(|c| c == ty),
            (ty, Some("integer")) => ty == "Int" || (ty == "Number" && v["type"].is_null()),
            (ty, Some("number")) => matches!(ty, "Int" | "Number"),
            (ty, Some("boolean")) => ty == "Bool",
            (ty, Some("array")) => {
                let items = |v: &Value| self.bare(&v["items"], false);
                ty.starts_with("List<")
                    && (v["items"].is_null() || items(v) == items(&self.bare(&m.schema, true)))
            }
            (_, Some("null")) if known(v, &["type"]) && !sure => {
                return Some(not(self.there(k, made)?))
            }
            _ => false,
        };
        if !kinds {
            return None;
        }
        let choice = (self.choices.iter()).find(|(_, name)| **name == m.ty);
        let value = match (listed(v), m.ty.as_str()) {
            (Some(all), ty)
                if (ty == "Text" || choice.is_some()) && all.iter().all(|w| w.is_string()) =>
            {
                if !known(v, &["type", "const", "enum"]) {
                    return None;
                }
                let mut all = texts(all)?;
                if let Some((words, _)) = choice {
                    let has: Vec<String> = (words.split(" | "))
                        .filter_map(|w| serde_json::from_str(w).ok())
                        .collect();
                    all.retain(|w| has.contains(w));
                    if all.len() == has.len() {
                        return Some(Yes);
                    }
                }
                if all.iter().any(|w| w.contains(['{', '}'])) {
                    return None;
                }
                let each = all.iter().map(|w| {
                    let w = quoted(w);
                    Is([
                        format!("{k} == {w}"),
                        format!("`{k}` is {w}"),
                        format!("{k} != {w}"),
                        format!("`{k}` is not {w}"),
                    ])
                });
                joined(each.collect(), true)
            }
            _ if known(v, &[&held::HELD[..], &["items"]].concat()) => {
                let mut looser = vec![];
                if v["format"]
                    .as_str()
                    .is_some_and(|f| held::format_of(f, k).is_none())
                {
                    return None;
                }
                let all = self.held_to(k, v, &m.ty, 0, &mut looser);
                if !looser.is_empty() {
                    return None;
                }
                let each = all
                    .into_iter()
                    .map(|(c, says)| is(c, format!("`{k}` {says}")));
                joined(each.collect(), false)
            }
            _ => return None,
        };
        if !m.may_miss {
            return Some(value);
        }
        // What is said of a value of its type says nothing of null.
        let there = self.there(k, made)?;
        Some(match sure {
            true => joined(vec![there, value], false),
            false => joined(vec![not(there), value], true),
        })
    }
}
