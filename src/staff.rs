//! `people: staff`: who the people of a program are. A list of records, each
//! with a `name` and a `role` (or `roles`), and whatever else a program
//! chooses by: what they can do, for whom they work, how long. It comes from
//! a file (`import "staff.json" as staff: List<Staff>`) or from a function.
//! From then on a name is one of theirs: in the program and its tests as it
//! is checked, in what a run works out, and in what a person says of
//! themselves when they answer.

use crate::ast::{AskedOf, Expr, File, Part, Step, TestDecl, TestStep, Type};
use crate::people::one_name;
use serde_json::{json, Value};

/// The list is read, once the program is known to be right, and every name
/// the program and its tests write is held to it.
pub fn settle(file: &mut File) -> Vec<String> {
    // What a file holds is what the program says it is.
    for t in &file.texts {
        if let Some(ty) = &t.ty {
            if let Err(m) = crate::expr::conform(&t.value, ty, file) {
                return vec![format!(
                    "line {}: `{}` is a {}, and its file holds something else: {m}",
                    t.line,
                    t.name,
                    crate::expr::type_name(ty)
                )];
            }
        }
    }
    let mut errs = roles_written(file);
    let Some(p) = file.people.clone() else {
        return errs;
    };
    match read(file, &p.from, p.call) {
        Ok((all, under)) => {
            let p = file.people.as_mut().expect("it is there");
            (p.all, p.under) = (all, under);
        }
        Err(m) => {
            errs.push(format!("line {}: `people: {}`: {m}", p.line, p.from));
            return errs;
        }
    }
    errs.extend(written(file));
    errs
}

/// A role written where a person is named. That of the question itself is
/// anyone of it, and leaving it out would leave nobody; another is a
/// question for that other role.
fn roles_written(file: &File) -> Vec<String> {
    let mut errs = vec![];
    let mut named = |role: &str, people: &[AskedOf], line: usize| {
        for p in people {
            for n in p.who.iter().flat_map(spelled) {
                if !file.roles.iter().any(|r| r == n) {
                    continue;
                }
                match (p.not, n == role) {
                    (true, true) => errs.push(format!(
                        "line {line}: `{}` leaves out every `{role}`, and this question is asked of `{role}`: nobody could answer it",
                        p.src
                    )),
                    (false, false) => errs.push(format!(
                        "line {line}: `{}`: `{n}` is a role, and this question is asked of `{role}`: one for that role says so, `ask {n}`",
                        p.src
                    )),
                    _ => {}
                }
            }
        }
    };
    for a in crate::memory::asks(file) {
        for (role, people) in a.groups() {
            named(role, people, a.line);
        }
    }
    errs
}

type Named = Vec<(String, Vec<String>)>;

/// The type of the list of people: that of an imported one, or what the
/// function that makes it gives.
fn record<'a>(file: &'a File, from: &str, call: bool) -> Option<&'a crate::ast::TypeDecl> {
    let ty = match call {
        false => file.texts.iter().find(|t| t.name == from)?.ty(),
        true => file.fns.iter().find(|f| f.name == from)?.out.clone(),
    };
    match ty {
        Type::List(of) => match *of {
            Type::Named(n) => file.type_decl(&n),
            _ => None,
        },
        _ => None,
    }
}

/// Whether each says whom they answer to: `under: Text`, `Text?`, or, where
/// they answer to several, `List<Text>`.
fn has_ranks(of: &crate::ast::TypeDecl) -> bool {
    let under = of.fields.iter().find(|(n, _)| n == "under").map(|(_, t)| t);
    match under {
        Some(Type::Optional(t) | Type::List(t)) => **t == Type::Text,
        Some(t) => *t == Type::Text,
        None => false,
    }
}

/// Why `above(...)` and `under(...)` have nothing to go by, where they have not.
pub fn no_ranks(file: &File, name: &str) -> Option<String> {
    if !matches!(name, "above" | "under") {
        return None;
    }
    let example =
        "`type Staff { name: Text, role: Text, under: Text? }`, the name of whoever they answer to";
    let Some(p) = &file.people else {
        return Some(format!(
            "`{name}` goes by who the people of the program are, and it does not say: `people: staff`, each with {example}"
        ));
    };
    let of = record(file, &p.from, p.call)?;
    (!has_ranks(of)).then(|| {
        format!(
            "`{name}` goes by whom each of the program's people answers to, and a `{}` does not say: {example}",
            of.name
        )
    })
}

/// `above(who)`, the chain over somebody, and `under(who)`, everybody below.
pub fn answers_to(file: &File, name: &str, who: &str) -> Result<Value, String> {
    let known = known(file, "", who).map_err(|m| format!("`{name}`: {m}"))?;
    let none = vec![];
    let ranks = file.people.as_ref().map_or(&none, |p| &p.under);
    let next = |of: &str| -> Vec<&str> {
        match name {
            "above" => {
                let own = ranks.iter().filter(|(n, _)| n == of);
                own.flat_map(|(_, up)| up.iter().map(String::as_str))
                    .collect()
            }
            _ => {
                let below = ranks.iter().filter(|(_, up)| up.iter().any(|u| u == of));
                below.map(|(n, _)| n.as_str()).collect()
            }
        }
    };
    let mut out: Vec<&str> = next(&known);
    let mut at = 0;
    while at < out.len() {
        for n in next(out[at]) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
        at += 1;
    }
    Ok(json!(out))
}

/// Whom each answers to, held to the list: each is one of them, and nobody
/// answers to themselves, by however many others.
fn ranks(list: &Value, all: &Named) -> Result<Named, String> {
    let mut under: Named = vec![];
    for one in list.as_array().into_iter().flatten() {
        let name = one["name"].as_str().unwrap_or("").trim();
        let several = one["under"].as_array().into_iter().flatten();
        let bosses = one["under"].as_str().into_iter();
        let bosses = bosses.chain(several.filter_map(Value::as_str));
        let mut up = vec![];
        for b in bosses.map(str::trim).filter(|b| !b.is_empty()) {
            match all.iter().find(|(n, _)| one_name(n, b)) {
                Some((n, _)) => up.push(n.clone()),
                None => {
                    let hint = crate::check::near(b, all.iter().map(|(n, _)| n.as_str()));
                    return Err(format!(
                        "`{name}` answers to `{b}` (`under`), who is none of the people{hint}"
                    ));
                }
            }
        }
        under.push((name.to_string(), up));
    }
    // Nobody is over themselves.
    for (name, _) in &under {
        let mut chain = vec![name.as_str()];
        let mut at = 0;
        while at < chain.len() {
            let own = under.iter().find(|(n, _)| n == chain[at]);
            for b in own.into_iter().flat_map(|(_, up)| up) {
                if b == name {
                    let over = match chain[at] == name {
                        true => String::new(),
                        false => format!(", by way of `{}`", chain[at]),
                    };
                    return Err(format!(
                        "`{name}` answers to `{name}` (`under`){over}: whoever is at the top answers to nobody"
                    ));
                }
                if !chain.contains(&b.as_str()) {
                    chain.push(b);
                }
            }
            at += 1;
        }
    }
    Ok(under)
}

fn read(file: &File, from: &str, call: bool) -> Result<(Named, Named), String> {
    let (ty, list) = match call {
        false => {
            let of = file.texts.iter().find(|t| t.name == from).ok_or_else(|| {
                format!("it is an imported list, `import \"staff.json\" as {from}: List<Staff>`, or a function that gives one, `{from}()`")
            })?;
            (of.ty(), of.value.clone())
        }
        true => {
            let f = file
                .fns
                .iter()
                .find(|f| f.name == from && f.params.is_empty());
            let f = f.ok_or_else(|| match file.texts.iter().any(|t| t.name == from) {
                true => format!("`{from}` is an imported file, and no function: `import \"{from}.json\" as {from}: List<Staff>` and `people: {from}`"),
                false => format!("no function `{from}` that takes nothing"),
            })?;
            let env = crate::expr::Env {
                file,
                globals: &Default::default(),
                scopes: &[],
                agents: &[],
            };
            let e = Expr::Rule(from.to_string(), vec![]);
            let v = crate::expr::eval(&e, &env, &[], &mut crate::host::NoHost)?;
            (f.out.clone(), v)
        }
    };
    let of = match &ty {
        Type::List(of) => match &**of {
            Type::Named(n) => file.type_decl(n),
            _ => None,
        },
        _ => None,
    };
    let of = of.ok_or_else(|| {
        format!(
            "it is a list of records, each with a `name` and a `role`, and this is a {}",
            match file.texts.iter().any(|t| t.name == from) && ty == Type::Text {
                true => format!(
                    "text. Say what the file holds: `import \"{from}.json\" as {from}: List<Staff>`"
                ),
                false => crate::expr::type_name(&ty),
            }
        )
    })?;
    let has = |k: &str| of.fields.iter().any(|(n, _)| n == k);
    if !has("name") || !has("role") && !has("roles") {
        return Err(format!(
            "each has a `name: Text`, and a `role: Text` or `roles: List<Text>`: `{}` has {}",
            of.name,
            of.fields
                .iter()
                .map(|(n, _)| format!("`{n}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut all: Vec<(String, Vec<String>)> = vec![];
    for one in list.as_array().into_iter().flatten() {
        let name = one["name"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            return Err(format!(
                "one of them has no name: {}",
                crate::expr::short(one, 80)
            ));
        }
        if file.roles.iter().any(|r| one_name(r, name)) {
            return Err(format!(
                "`{name}` is the name of a role, and not of a person"
            ));
        }
        if all.iter().any(|(n, _)| one_name(n, name)) {
            return Err(format!("two of them are called `{name}`"));
        }
        let listed = one["roles"].as_array().into_iter().flatten();
        let roles = one["role"].as_str().into_iter();
        let roles: Vec<String> = (roles.chain(listed.filter_map(Value::as_str)))
            .map(String::from)
            .collect();
        for r in &roles {
            if !file.roles.contains(r) {
                let hint = crate::check::near(r, file.roles.iter().map(String::as_str));
                return Err(format!(
                    "`{name}` has the role `{r}`, which the program does not declare{hint}"
                ));
            }
        }
        all.push((name.to_string(), roles));
    }
    let under = match has_ranks(of) {
        true => ranks(&list, &all)?,
        false => vec![],
    };
    Ok((all, under))
}

/// Whether that name is one of the program's people, and of that role. The
/// name as the list writes it.
pub fn known(file: &File, role: &str, who: &str) -> Result<String, String> {
    let Some(p) = &file.people else {
        return Ok(who.to_string());
    };
    let who = who.trim();
    let of_role = |roles: &[String]| role.is_empty() || roles.iter().any(|r| r == role);
    let these = || -> Vec<&str> {
        let all = p.all.iter().filter(|(_, roles)| of_role(roles));
        all.map(|(n, _)| n.as_str()).collect()
    };
    let what = match role {
        "" => "one of the program's people".to_string(),
        r => format!("a `{r}`"),
    };
    match p.all.iter().find(|(n, _)| one_name(n, who)) {
        Some((n, roles)) if of_role(roles) => Ok(n.clone()),
        Some((n, roles)) => Err(format!("`{n}` is no `{role}`, but {}", roles.join(", "))),
        None => {
            let hint = crate::check::near(who, these().into_iter());
            let mut some = these();
            let more = some.len().saturating_sub(12);
            some.truncate(12);
            let some = match (some.is_empty(), more) {
                (true, _) => ": there is none".into(),
                (_, 0) => format!(" ({})", some.join(", ")),
                (_, n) => format!(" ({}, and {n} more)", some.join(", ")),
            };
            Err(match hint.is_empty() {
                true => format!("nobody called `{who}` is {what}{some}"),
                false => format!("nobody called `{who}` is {what}{hint}"),
            })
        }
    }
}

/// The same of somebody who does something, and says who they are: a name is
/// asked for.
pub fn says(file: &File, role: &str, who: &str) -> Result<(), String> {
    if file.people.is_none() {
        return Ok(());
    }
    let me = crate::people::Person::new(role, Some(who));
    if me.who.is_empty() {
        return Err(format!(
            "the people of this program have names: say who you are (`who`), beside `{role}`"
        ));
    }
    known(file, role, me.who).map(|_| ())
}

/// Whether one of the program's people can answer a question put to these
/// roles, and to these of their people (`context.people`). One that nobody
/// can would be open for ever.
pub fn somebody(file: &File, roles: &[&str], people: &Value) -> Result<(), String> {
    let Some(p) = &file.people else { return Ok(()) };
    let of = |role: &str| {
        let theirs = p
            .all
            .iter()
            .filter(move |(_, r)| r.iter().any(|x| x == role));
        theirs.map(|(n, _)| n.as_str()).collect::<Vec<_>>()
    };
    let mut why = vec![];
    for role in roles {
        let these = of(role);
        if these.is_empty() {
            why.push(format!("no one of the program's people is a `{role}`"));
        }
        for who in these {
            let me = crate::people::Person::new(role, Some(who));
            match crate::people::is_for(people, &me, None) {
                Ok(()) => return Ok(()),
                Err(m) => why.push(m),
            }
        }
    }
    why.dedup();
    let more = why.len().saturating_sub(3);
    why.truncate(3);
    if more > 0 {
        why.push(format!("and so on for {more} more"));
    }
    Err(format!("nobody can answer it: {}", why.join("; ")))
}

/// `person: clerk(handler)` goes with a `run` as far as what it plays asks a
/// clerk and names nobody: a `run` of anything else has none of it.
pub fn of_the_case(file: &mut File) {
    use std::collections::{HashMap, HashSet};
    type Asks = HashMap<String, HashSet<String>>;
    fn look(steps: &[Step], known: &Asks, out: &mut HashSet<String>) {
        for s in steps {
            match s {
                Step::Ask(a) => {
                    let open = a.asked().filter(|(_, people)| people.is_empty());
                    out.extend(open.map(|(role, _)| role.to_string()));
                }
                Step::Run(r) if !r.background => {
                    let of = known.get(&r.target).into_iter().flatten();
                    let said = |role: &str| r.whom.iter().any(|(r, _)| r == role);
                    out.extend(of.filter(|role| !said(role)).cloned());
                }
                Step::Workflow(w) => look(&w.body.steps, known, out),
                s => s.blocks().into_iter().for_each(|b| look(b, known, out)),
            }
        }
    }
    fn keep(steps: &mut [Step], known: &Asks) {
        for s in steps {
            match s {
                Step::Run(r) => {
                    let of = known.get(&r.target).filter(|_| !r.background);
                    r.whom
                        .retain(|(role, _)| of.is_some_and(|o| o.contains(role)));
                }
                Step::Workflow(w) => keep(&mut w.body.steps, known),
                s => s.blocks_mut().into_iter().for_each(|b| keep(b, known)),
            }
        }
    }
    let mut known = Asks::new();
    loop {
        let mut more = false;
        for w in &file.workflows {
            let mut out = HashSet::new();
            look(&w.body.steps, &known, &mut out);
            more |= known.get(&w.name).is_none_or(|k| k.len() < out.len());
            known.insert(w.name.clone(), out);
        }
        if !more {
            break;
        }
    }
    for w in &mut file.workflows {
        keep(&mut w.body.steps, &known);
    }
}

/// As a client asks for it: the names, and the roles of each.
pub fn listed(file: &File) -> Value {
    let Some(p) = &file.people else {
        return json!([]);
    };
    let one = |(n, r): &(String, Vec<String>)| {
        let mut one = json!({"name": n, "roles": r});
        if let Some((_, up)) = p.under.iter().find(|(x, _)| x == n) {
            one["under"] = json!(up);
        }
        one
    };
    json!(p.all.iter().map(one).collect::<Vec<_>>())
}

/// The texts an expression writes out: `"ana"`, `["ana", "bo"]`.
fn spelled(e: &Expr) -> Vec<&str> {
    match e {
        Expr::Lit(Value::String(s)) => vec![s],
        Expr::Str(parts) => match parts.as_slice() {
            [Part::Lit(s)] => vec![s],
            _ => vec![],
        },
        Expr::List(all) => all.iter().flat_map(spelled).collect(),
        _ => vec![],
    }
}

/// The names a program and its tests write.
fn written(file: &File) -> Vec<String> {
    let mut errs = vec![];
    let mut named = |role: &str, people: &[AskedOf], line: usize| {
        for p in people {
            for n in p.who.iter().flat_map(spelled) {
                if file.roles.iter().any(|r| r == n) {
                    continue;
                }
                let role = if p.not { "" } else { role };
                if let Err(m) = known(file, role, n) {
                    errs.push(format!("line {line}: `{}`: {m}", p.src));
                }
            }
        }
    };
    for a in crate::memory::asks(file) {
        for (role, people) in a.groups() {
            named(role, people, a.line);
        }
    }
    for a in crate::memory::asks(file) {
        let roles: Vec<&str> = a.asked().map(|(r, _)| r).collect();
        if a.backup.is_none() && a.moves.is_empty() {
            if let Err(m) = somebody(file, &roles, &Value::Null) {
                errs.push(format!("line {}: `ask {}`: {m}", a.line, a.roles()));
            }
        }
    }
    for t in &file.tests {
        of_test(file, t, &mut errs);
    }
    errs
}

fn of_test(file: &File, t: &TestDecl, errs: &mut Vec<String>) {
    let mut say = |line: usize, r: Result<String, String>| {
        if let Err(m) = r {
            errs.push(format!("line {line}: test \"{}\": {m}", t.name));
        }
    };
    if let Some(who) = &t.who {
        say(t.line, known(file, &t.role, who));
    }
    for s in &t.steps {
        let (by, line) = match s {
            TestStep::Answer(.., Some(by)) => (by, t.line),
            TestStep::ItemHand(h) => (&h.by, h.line),
            _ => continue,
        };
        // What is written to be refused may be a stranger's.
        let role = by.role.as_deref().unwrap_or("");
        if by.refused.is_none() && !by.who.is_empty() && by.who != role {
            say(line, known(file, role, &by.who));
        }
    }
    for more in &t.then {
        of_test(file, more, errs);
    }
}

// ---- how much each of them has, and has done ----

/// The type of what `worked(team)` gives of each.
pub const WORKED: &str = "PersonWork";

/// It, once the program is whole, where the program reads it.
pub fn derive_types(file: &mut File) -> Vec<String> {
    if !file.asked.contains(WORKED) {
        return vec![];
    }
    let field = |n: &str, t: Type| (n.to_string(), t);
    let doc = |n: &str, d: &str| (n.to_string(), d.to_string());
    let steps = Type::Map(Box::new(Type::Int));
    let fields = vec![
        field("who", Type::Text),
        field("open", Type::Int),
        field("done", Type::Int),
        field("minutes", Type::Int),
        field("last", Type::Optional(Box::new(Type::Text))),
        field("steps", steps),
    ];
    let docs = vec![
        doc("who", "their name"),
        doc("open", "how many questions wait for them alone or are in their hands, with the items of queues they have taken"),
        doc("done", "how many they answered or closed"),
        doc("minutes", "how long one took them, in whole minutes, on average: from when it was theirs"),
        doc("last", "when they last ended one, as a moment; none where they never did"),
        doc("steps", "how many of each step: `claim.paid` for a question, `fixes` for the items of a queue"),
    ];
    let made = vec![(WORKED, fields, docs)];
    crate::work::declare(file, made, "worked(team)")
}

/// The name of one of a list, which is a text, or a record with a `name`.
pub fn name_of(one: &Value) -> Option<&str> {
    let name = one.as_str().or(one["name"].as_str())?;
    Some(name.trim()).filter(|n| !n.is_empty())
}

/// What is kept of it on the board, where a program asks for it: the
/// questions that are open, by number, each with whose it is and since when,
/// and what each person has done.
#[derive(Debug, Clone)]
pub enum Sop {
    /// A question is put: to one person, or to several (none). Answers `n`.
    Asked { who: Option<String> },
    /// It is in somebody's hands now, or in nobody's.
    Hands { n: u64, who: Option<String> },
    /// It was answered, by this one.
    Ended { n: u64, who: String, step: String },
    /// They were withdrawn.
    Gone { all: Vec<u64> },
    /// `worked(team)`.
    Worked { among: Vec<String> },
    /// `least_busy(team)`: which of them has the least open now; of those
    /// that have as little, the one it gave longest ago.
    Least { among: Vec<String> },
}

impl Sop {
    pub fn changes(&self) -> bool {
        !matches!(self, Sop::Worked { .. })
    }

    /// Whether the items people have taken are counted too.
    pub fn counts_items(&self) -> bool {
        matches!(self, Sop::Worked { .. } | Sop::Least { .. })
    }
}

type Section = serde_json::Map<String, Value>;

/// How long one that `least_busy` gave counts as busy before anything is
/// asked of them.
const GIVEN_MS: u64 = 60_000;

fn tallies(m: &mut Section) -> &mut Section {
    let all = m.entry("people").or_insert_with(|| json!({}));
    let all = all.as_object_mut().expect("just made");
    for k in ["asks", "by"] {
        all.entry(k).or_insert_with(|| json!({}));
    }
    all
}

fn key(who: &str) -> String {
    who.trim().to_lowercase()
}

/// Somebody ended one that was theirs since then.
pub fn ended(m: &mut Section, who: &str, step: &str, since: u64, now: u64) {
    let by = &mut tallies(m)["by"][key(who)];
    let more = |v: &Value, n: u64| json!(v.as_u64().unwrap_or(0) + n);
    by["done"] = more(&by["done"], 1);
    by["ms"] = more(&by["ms"], now.saturating_sub(since));
    by["last"] = json!(now);
    by["steps"][step] = more(&by["steps"][step], 1);
}

/// How much each has open, and what each has done.
fn of_each(m: &mut Section, among: &[String], now: u64) -> Vec<Value> {
    let mut items = vec![];
    for q in m["queues"].as_object().into_iter().flat_map(|q| q.values()) {
        let its = q["items"].as_object().into_iter().flat_map(|i| i.values());
        let taken = its.filter(|it| it["state"] == "taken");
        items.extend(taken.filter_map(|it| it["person"]["who"].as_str().map(key)));
    }
    let all = tallies(m);
    let asks = all["asks"].as_object().into_iter().flat_map(|a| a.values());
    let asks: Vec<String> = asks.filter_map(|a| a["who"].as_str().map(key)).collect();
    let one = |who: &String| {
        let k = key(who);
        let by = &all["by"][&k];
        let n = |of: &str| by[of].as_u64().unwrap_or(0);
        let given = by["given"].as_array().into_iter().flatten();
        let soon = given
            .filter_map(Value::as_u64)
            .filter(|t| t + GIVEN_MS > now);
        let open = asks.iter().chain(&items).filter(|w| **w == k).count();
        json!({
            "who": who.trim(),
            "open": open + soon.count(),
            "done": n("done"),
            "minutes": n("ms") / n("done").max(1) / 60_000,
            "last": by["last"].as_u64().map(crate::keep::stamp),
            "steps": by["steps"].as_object().cloned().unwrap_or_default(),
            "turn": n("turn"),
        })
    };
    among.iter().map(one).collect()
}

/// `Op::Staff`, carried out on the board.
pub(crate) fn apply(m: &mut Section, op: &Sop, now: u64) -> Result<Value, String> {
    match op {
        Sop::Asked { who } => {
            let all = tallies(m);
            let n = all.get("next").and_then(Value::as_u64).unwrap_or(1);
            all.insert("next".into(), json!(n + 1));
            all["asks"][n.to_string()] = json!({"who": who, "at": now});
            // Whom `least_busy` had just given for it is counted once.
            if let Some(who) = who {
                if let Some(given) = all["by"][key(who)]["given"].as_array_mut() {
                    given.pop();
                }
            }
            Ok(json!({"n": n}))
        }
        Sop::Hands { n, who } => {
            let ask = &mut tallies(m)["asks"][n.to_string()];
            if ask.is_object() {
                *ask = json!({"who": who, "at": now});
            }
            Ok(Value::Null)
        }
        Sop::Ended { n, who, step } => {
            let asks = tallies(m)["asks"].as_object_mut().expect("just made");
            if let Some(ask) = asks.remove(&n.to_string()) {
                if !who.is_empty() {
                    let since = ask["at"].as_u64().unwrap_or(now);
                    ended(m, who, step, since, now);
                }
            }
            Ok(Value::Null)
        }
        Sop::Gone { all } => {
            let asks = tallies(m)["asks"].as_object_mut().expect("just made");
            for n in all {
                asks.remove(&n.to_string());
            }
            Ok(Value::Null)
        }
        Sop::Worked { among } => {
            let mut each = of_each(m, among, now);
            for one in &mut each {
                one.as_object_mut().expect("a record").remove("turn");
            }
            Ok(json!(each))
        }
        Sop::Least { among } => {
            let each = of_each(m, among, now);
            let much = |i: &usize| (each[*i]["open"].as_u64(), each[*i]["turn"].as_u64());
            let nth = (0..each.len()).min_by_key(much);
            let nth = nth.ok_or("there is none to choose from: the list is empty")?;
            let last = each.iter().filter_map(|e| e["turn"].as_u64()).max();
            let by = &mut tallies(m)["by"][key(&among[nth])];
            by["turn"] = json!(last.unwrap_or(0) + 1);
            let given = by["given"].as_array().into_iter().flatten();
            let given = given.filter(|t| t.as_u64().is_some_and(|t| t + GIVEN_MS > now));
            let mut given: Vec<Value> = given.cloned().collect();
            given.push(json!(now));
            by["given"] = json!(given);
            Ok(json!({"nth": nth}))
        }
    }
}

/// A question that is counted changed hands: whose it is now, as its journal
/// says.
pub fn moved(board: &dyn crate::board::Board, ask: Option<&Value>, now: u64) {
    let Some(ask) = ask else { return };
    let Some(n) = ask["data"]["context"]["counted"].as_u64() else {
        return;
    };
    let op = crate::keep::Op::Staff(Sop::Hands { n, who: whose(ask) });
    let _ = crate::board::kept(board, "", &op, now);
}

/// Whose a question is alone: who has it in hand, or the one it is asked of.
pub fn whose(ask: &Value) -> Option<String> {
    let d = &ask["data"];
    if let Some(who) = d["claimed"]["who"].as_str() {
        return Some(who.to_string());
    }
    let people = &d["context"]["people"];
    if people["any"].is_array() {
        return None;
    }
    let only = people["only"].as_array()?;
    match only.as_slice() {
        [one] => one.as_str().map(String::from),
        _ => None,
    }
}
