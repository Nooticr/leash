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
    if file.has_defaults() {
        let mut texts = std::mem::take(&mut file.texts);
        for t in &mut texts {
            if let Some(ty) = &t.ty {
                t.value = crate::expr::whole(t.value.take(), ty, file);
            }
        }
        file.texts = texts;
    }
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
    for (role, people, line) in in_talks(file) {
        named(role, people, line);
    }
    errs
}

/// The people who take part in the talks of the program's agents: as which
/// role, who of it, and where.
fn in_talks(file: &File) -> Vec<(&str, &[AskedOf], usize)> {
    let all = crate::memory::tasks(file).into_iter();
    all.filter_map(|t| Some((t.hands.as_ref()?, t.line)))
        .flat_map(|(h, line)| h.asked().map(move |(role, people)| (role, people, line)))
        .collect()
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

/// What is wrong with the step a `worked` counts, where it is written out:
/// nothing of the program is called so.
pub fn no_step(file: &File, of: &Expr) -> Option<String> {
    let [step] = spelled(of)[..] else {
        return None;
    };
    let mut all: Vec<String> = file.queues.iter().map(|q| q.name.clone()).collect();
    fn walk(steps: &[Step], of: &str, all: &mut Vec<String>) {
        for s in steps {
            match s {
                Step::Ask(a) => all.push(format!("{of}.{}", a.out_name)),
                Step::Workflow(w) => walk(&w.body.steps, &w.name, all),
                _ => {}
            }
            for t in crate::work::tasks_of(s) {
                all.push(format!("{of}.{}", t.name));
            }
            for b in s.blocks() {
                walk(b, of, all);
            }
        }
    }
    for w in &file.workflows {
        walk(&w.body.steps, &w.name, &mut all);
    }
    if all.iter().any(|a| a == step) {
        return None;
    }
    all.sort();
    all.dedup();
    let last = |s: &str| s.rsplit('.').next().unwrap_or(s).to_string();
    let near = all.iter().find(|a| last(a) == last(step));
    let how = match (near, all.as_slice()) {
        (Some(n), _) => format!(": did you mean \"{n}\"?"),
        (None, []) => String::new(),
        (None, all) => format!(" (there is {})", all[..all.len().min(6)].join(", ")),
    };
    Some(format!(
        "`worked` counts a step by its name, a question or a task as \"workflow.name\" and the items of a queue as \"queue\", and no step is \"{step}\"{how}"
    ))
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

/// As which of these roles somebody does a thing: the first that is theirs.
pub fn role_of(file: &File, roles: &[String], who: &str) -> String {
    let theirs = |r: &&String| file.people.is_some() && known(file, r, who).is_ok();
    let first = roles.iter().find(theirs).or(roles.first());
    first.cloned().unwrap_or_default()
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
                Step::Task(t) => {
                    let asked = t.hands.iter().flat_map(|h| h.asked());
                    let open = asked.filter(|(_, people)| people.is_empty());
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
            // (Added to what it has: two of one name are refused later on,
            // and would take turns here for ever.)
            let its = known.entry(w.name.clone()).or_default();
            let had = its.len();
            its.extend(out);
            more |= its.len() > had;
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
    for (role, people, line) in in_talks(file) {
        named(role, people, line);
    }
    for (role, _, line) in in_talks(file) {
        if let Err(m) = somebody(file, &[role], &Value::Null) {
            errs.push(format!("line {line}: `{role}` takes part in a talk: {m}"));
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
            TestStep::Away(a) => {
                if a.by.as_ref().is_none_or(|b| b.refused.is_none()) {
                    for who in std::iter::once(&a.who).chain(&a.cover) {
                        say(a.line, known(file, "", who));
                    }
                }
                match &a.by {
                    Some(by) => (by, a.line),
                    None => continue,
                }
            }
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

/// Noted beside it where the program says `worked`: what its agents do is
/// counted then too.
pub const AGENTS_TOO: &str = "worked()";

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
        field("failed", Type::Int),
        field("minutes", Type::Int),
        field("last", Type::Optional(Box::new(Type::Text))),
        field("steps", steps),
    ];
    let docs = vec![
        doc("who", "their name"),
        doc("open", "how many questions wait for them alone or are in their hands, with the items of queues they have taken; of an agent, 0"),
        doc("done", "how many they answered or closed as done; of an agent, the tasks it did"),
        doc("failed", "how many they declined to answer, or closed as blocked; of an agent, the tasks it failed"),
        doc("minutes", "how long one that is done took them, in whole minutes, on average: from when it was theirs"),
        doc("last", "when they last ended one, as a moment; none where they never did"),
        doc("steps", "how many were done of each step: `claim.paid` for a question or a task, `fixes` for the items of a queue"),
    ];
    let made = vec![(WORKED, fields, docs)];
    crate::work::declare(file, made, "worked(team)")
}

/// How far back `within:` goes: what each did is kept by the day that long.
pub const WITHIN_DAYS: u64 = 366;
const DAY_MS: u64 = 86_400_000;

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
    /// It was answered, by this one; `ok`: not declined.
    Ended {
        n: u64,
        who: String,
        step: String,
        ok: bool,
    },
    /// An agent did a task, or failed it.
    Did {
        who: String,
        step: String,
        ms: u64,
        ok: bool,
    },
    /// They were withdrawn.
    Gone { all: Vec<u64> },
    /// `worked(team, of: "claim.paid", within: 90d)`.
    Worked {
        among: Vec<String>,
        of: Option<String>,
        days: Option<u64>,
    },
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
    all.as_object_mut().expect("just made")
}

/// The questions that are open, by number.
fn asks(m: &mut Section) -> &mut Section {
    let all = tallies(m).entry("asks").or_insert_with(|| json!({}));
    all.as_object_mut().expect("just made")
}

/// What is kept of one of them.
fn of_one<'a>(m: &'a mut Section, who: &str) -> &'a mut Value {
    let by = tallies(m).entry("by").or_insert_with(|| json!({}));
    let by = by.as_object_mut().expect("just made");
    by.entry(key(who)).or_insert_with(|| json!({}))
}

pub(crate) fn key(who: &str) -> String {
    who.trim().to_lowercase()
}

/// An agent, among the people who are counted: no person is called so.
pub fn as_agent(name: &str) -> String {
    format!("agent\u{1f}{name}")
}

/// One more of a step: how many were done, how many were not, how long those
/// that were took, and when the latest ended.
fn one_more(v: &mut Value, took: u64, now: u64, ok: bool) {
    let n = |i: usize| v[i].as_u64().unwrap_or(0);
    *v = match ok {
        true => json!([n(0) + 1, n(1), n(2) + took, now]),
        false => json!([n(0), n(1) + 1, n(2), now]),
    };
}

/// Somebody ended one that was theirs since then; `ok`: it is done, and not
/// declined.
pub fn ended(m: &mut Section, who: &str, step: &str, (since, now): (u64, u64), ok: bool) {
    let by = of_one(m, who);
    let took = now.saturating_sub(since);
    one_more(&mut by["all"][step], took, now, ok);
    let today = now / DAY_MS;
    one_more(&mut by["days"][today.to_string()][step], took, now, ok);
    if let Some(days) = by["days"].as_object_mut() {
        let kept = |d: &str| d.parse().is_ok_and(|d: u64| d + WITHIN_DAYS >= today);
        days.retain(|d, _| kept(d));
    }
}

/// What of the board an operation reads and changes, below `people`.
pub fn parts(op: &Sop) -> Vec<Vec<String>> {
    let asks = || vec!["people".to_string(), "asks".into()];
    let one = |who: &str| vec!["people".to_string(), "by".into(), key(who)];
    match op {
        Sop::Asked { who } => {
            let next = vec!["people".to_string(), "next".into()];
            let mut all = vec![next, asks()];
            all.extend(who.iter().map(|w| one(w)));
            all
        }
        Sop::Hands { .. } | Sop::Gone { .. } => vec![asks()],
        Sop::Ended { who, .. } if who.is_empty() => vec![asks()],
        Sop::Ended { who, .. } => vec![asks(), one(who)],
        Sop::Did { who, .. } => vec![one(who)],
        Sop::Worked { among, .. } | Sop::Least { among } => {
            let each = among.iter().map(|w| one(w));
            std::iter::once(asks()).chain(each).collect()
        }
    }
}

/// How much each has open, and what each has done: of one step where it is
/// said which, and since the day that is so many before today.
fn of_each(
    m: &mut Section,
    among: &[String],
    of: Option<&str>,
    days: Option<u64>,
    now: u64,
) -> Vec<Value> {
    let mut items = vec![];
    for q in m["queues"].as_object().into_iter().flat_map(|q| q.values()) {
        let its = q["items"].as_object().into_iter().flat_map(|i| i.values());
        let taken = its.filter(|it| it["state"] == "taken");
        items.extend(taken.filter_map(|it| it["person"]["who"].as_str().map(key)));
    }
    let put: Vec<String> = asks(m)
        .values()
        .filter_map(|a| a["who"].as_str().map(key))
        .collect();
    let from = days.map(|d| (now / DAY_MS).saturating_sub(d));
    let mut one = |who: &String| {
        let k = key(who);
        let by = &*of_one(m, who);
        let given = by["given"].as_array().into_iter().flatten();
        let soon = given
            .filter_map(Value::as_u64)
            .filter(|t| t + GIVEN_MS > now);
        let open = put.iter().chain(&items).filter(|w| **w == k).count();
        let counted: Vec<&Value> = match from {
            None => vec![&by["all"]],
            Some(from) => {
                let days = by["days"].as_object().into_iter().flatten();
                let since = days.filter(|(d, _)| d.parse().is_ok_and(|d: u64| d >= from));
                since.map(|(_, steps)| steps).collect()
            }
        };
        let mut sum = [0u64; 3];
        let mut last = 0;
        let mut steps: std::collections::BTreeMap<&str, u64> = Default::default();
        for (step, n) in counted
            .iter()
            .flat_map(|c| c.as_object().into_iter().flatten())
        {
            if of.is_some_and(|of| of != step) {
                continue;
            }
            for (i, s) in sum.iter_mut().enumerate() {
                *s += n[i].as_u64().unwrap_or(0);
            }
            last = last.max(n[3].as_u64().unwrap_or(0));
            if let Some(n) = n[0].as_u64().filter(|n| *n > 0) {
                *steps.entry(step).or_default() += n;
            }
        }
        let [done, failed, ms] = sum;
        json!({
            "who": who.trim().trim_start_matches(&as_agent("")),
            "open": open + soon.count(),
            "done": done,
            "failed": failed,
            "minutes": ms / done.max(1) / 60_000,
            "last": (last > 0).then(|| crate::keep::stamp(last)),
            "steps": steps,
            "turn": by["turn"].as_u64().unwrap_or(0),
        })
    };
    among.iter().map(&mut one).collect()
}

/// `Op::Staff`, carried out on the board.
pub(crate) fn apply(m: &mut Section, op: &Sop, now: u64) -> Result<Value, String> {
    match op {
        Sop::Asked { who } => {
            let all = tallies(m);
            let n = all.get("next").and_then(Value::as_u64).unwrap_or(1);
            all.insert("next".into(), json!(n + 1));
            asks(m).insert(n.to_string(), json!({"who": who, "at": now}));
            // Whom `least_busy` had just given for it is counted once.
            if let Some(who) = who {
                if let Some(given) = of_one(m, who)["given"].as_array_mut() {
                    given.pop();
                }
            }
            Ok(json!({"n": n}))
        }
        Sop::Hands { n, who } => {
            if let Some(ask) = asks(m).get_mut(&n.to_string()) {
                *ask = json!({"who": who, "at": now});
            }
            Ok(Value::Null)
        }
        Sop::Ended { n, who, step, ok } => {
            if let Some(ask) = asks(m).remove(&n.to_string()) {
                if !who.is_empty() {
                    let since = ask["at"].as_u64().unwrap_or(now);
                    ended(m, who, step, (since, now), *ok);
                }
            }
            Ok(Value::Null)
        }
        Sop::Did { who, step, ms, ok } => {
            ended(m, who, step, (now.saturating_sub(*ms), now), *ok);
            Ok(Value::Null)
        }
        Sop::Gone { all } => {
            for n in all {
                asks(m).remove(&n.to_string());
            }
            Ok(Value::Null)
        }
        Sop::Worked { among, of, days } => {
            let mut each = of_each(m, among, of.as_deref(), *days, now);
            for one in &mut each {
                one.as_object_mut().expect("a record").remove("turn");
            }
            Ok(json!(each))
        }
        Sop::Least { among } => {
            let each = of_each(m, among, None, None, now);
            let much = |i: &usize| (each[*i]["open"].as_u64(), each[*i]["turn"].as_u64());
            let nth = (0..each.len()).min_by_key(much);
            let nth = nth.ok_or("there is none to choose from: the list is empty")?;
            let last = each.iter().filter_map(|e| e["turn"].as_u64()).max();
            let by = of_one(m, &among[nth]);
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
