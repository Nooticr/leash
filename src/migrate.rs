//! Carrying a run over to a program that changed while it was waiting. The
//! rule is the one a person would apply: what has already been played or
//! decided must still be in the program, at the same place, written the same
//! way, fed the same way and framed the same way. Everything not reached yet
//! is free to change.

use crate::ast::*;
use crate::journal::{key_of, Journal};
use crate::Program;
use serde_json::{json, Value};
use std::collections::HashMap;

/// A type spelled out down to its fields, so that changing a field of a type
/// counts as changing every step that produces it.
fn spelled(t: &Type, file: &File) -> String {
    let mut inside = Inside {
        around: vec![],
        left: PARTS,
    };
    let out = spelled_in(t, file, &mut inside);
    if inside.left > 0 {
        return out;
    }
    // Types that share types, on and on: each once, in place of each time.
    let mut names = vec![];
    named_by(t, &mut names);
    let mut out = crate::expr::type_name(t);
    let mut n = 0;
    while let Some(name) = names.get(n).cloned() {
        let Some(d) = file.type_decl(&name) else {
            n += 1;
            continue;
        };
        let shapes = d.variants.iter().flat_map(|v| v.fields.iter());
        for (_, ty) in d.fields.iter().chain(shapes) {
            named_by(ty, &mut names);
        }
        if let Some(is) = &d.held.is {
            named_by(is, &mut names);
        }
        let mut whole = Inside {
            around: names.clone(),
            left: PARTS,
        };
        out.push(';');
        out.push_str(&spelled_named(&Type::Named(name), file, &mut whole));
        n += 1;
    }
    out
}

/// How many parts a type is spelled out to: more than any that is written by
/// hand has.
const PARTS: usize = 50_000;

/// The types around the one that is spelled, and how many parts are left.
struct Inside {
    around: Vec<String>,
    left: usize,
}

/// The types a type names, each once.
fn named_by(t: &Type, out: &mut Vec<String>) {
    match t {
        Type::List(t) | Type::Map(t) | Type::Optional(t) => named_by(t, out),
        Type::Tuple(parts) => parts.iter().for_each(|t| named_by(t, out)),
        Type::Named(n) if !out.contains(n) => out.push(n.clone()),
        _ => {}
    }
}

/// `inside` are the types being spelled out around this one: a type that
/// holds itself is named there, not spelled again.
fn spelled_in(t: &Type, file: &File, inside: &mut Inside) -> String {
    if inside.left == 0 {
        return String::new();
    }
    inside.left -= 1;
    if let Type::Named(n) = t {
        if inside.around.contains(n) {
            return n.clone();
        }
        inside.around.push(n.clone());
        let out = spelled_named(t, file, inside);
        inside.around.pop();
        return out;
    }
    spelled_named(t, file, inside)
}

fn spelled_named(t: &Type, file: &File, inside: &mut Inside) -> String {
    match t {
        Type::List(inner) => format!("List<{}>", spelled_in(inner, file, inside)),
        Type::Map(inner) => format!("Map<Text, {}>", spelled_in(inner, file, inside)),
        Type::Optional(inner) => format!("{}?", spelled_in(inner, file, inside)),
        Type::Named(n) => match file.type_decl(n) {
            Some(d) if !d.choices.is_empty() => format!("{n}={:?}", d.choices),
            Some(d) if d.held.is.is_some() => {
                let is = d.held.is.as_ref().unwrap_or(&Type::Json);
                format!("{n}={}", spelled_in(is, file, inside))
            }
            Some(d) if !d.variants.is_empty() => {
                let shapes: Vec<String> = d
                    .variants
                    .iter()
                    .map(|v| {
                        let fields: Vec<String> = v
                            .fields
                            .iter()
                            .map(|(f, ty)| format!("{f}:{}", spelled_in(ty, file, inside)))
                            .collect();
                        format!("{}({})", v.tag(), fields.join(","))
                    })
                    .collect();
                format!("{n}[{}]", shapes.join("|"))
            }
            Some(d) => {
                let fields: Vec<String> = d
                    .fields
                    .iter()
                    .map(|(f, ty)| format!("{f}:{}", spelled_in(ty, file, inside)))
                    .collect();
                format!("{n}{{{}}}", fields.join(","))
            }
            None => n.clone(),
        },
        Type::Tuple(parts) => format!(
            "({})",
            parts
                .iter()
                .map(|p| spelled_in(p, file, inside))
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => crate::expr::type_name(other),
    }
}

/// How the requests to a place are signed, where they are.
fn signed_as(e: &crate::ast::Endpoint) -> String {
    let mut s = e.signed.clone();
    s.iter_mut().for_each(|s| s.line = 0);
    s.map(|s| format!(" {s:?}")).unwrap_or_default()
}

/// Everything declared outside workflows, as one number: the agents and what
/// they are told, the tools and where they live, the handlers, the roles, the
/// context, the types and the imported texts. A run starts with these, and is
/// carried over only to a program that still has them as they were.
fn declarations(file: &File) -> u32 {
    let mut all = String::new();
    for a in &file.agents {
        all.push_str(&format!(
            "agent {} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?}{}\n",
            a.name,
            a.provider,
            a.model,
            a.url,
            a.key,
            a.system,
            a.thinking,
            a.tool_calls,
            a.max_tokens,
            a.max_turns,
            // Only when there is one: a program with no price reads as it
            // did before prices existed.
            a.price
                .as_ref()
                .map(|p| format!(" price {p:?}"))
                .unwrap_or_default()
                + &a.cached_price
                    .map(|c| format!(" cached {c}"))
                    .unwrap_or_default()
                + &a.search_price
                    .map(|c| format!(" searches {c}"))
                    .unwrap_or_default(),
        ));
        if let Some(e) = &a.door {
            let of = |x: &dyn std::fmt::Debug| format!("{x:?}");
            let mut o = e.oauth.clone();
            o.iter_mut().for_each(|o| o.line = 0);
            let mut l = e.login.clone();
            l.iter_mut().for_each(|l| l.line = 0);
            all.push_str(&format!(" enters {} {}{}\n", of(&o), of(&l), signed_as(e)));
        }
        for (what, c) in crate::condense::of(a) {
            all.push_str(&format!(
                " {what} {} {} {} {}\n",
                c.by, c.over, c.turns, c.keep
            ));
            if let Some(words) = &c.read_as {
                all.push_str(&format!(" {what} as {words:?}\n"));
            }
        }
        if let Some(i) = &a.interface {
            all.push_str(&format!(" interface {i}\n"));
        }
        // What the agent says it can hold and cannot do, when it says.
        if a.context.is_some() || a.no_tools {
            all.push_str(&format!(" limits {:?} {}\n", a.context, a.no_tools));
        }
        if !a.headers.is_empty() {
            all.push_str(&format!(" headers {:?}\n", a.headers));
        }
        // What it brings to every task it does.
        if !a.tools.is_empty() || !a.knows.is_empty() {
            let knows: Vec<String> = (a.knows.iter())
                .map(|k| {
                    format!(
                        "{} top {:?} {:?}",
                        k.source,
                        k.top,
                        k.about.as_ref().map(|a| &a.1)
                    )
                })
                .collect();
            all.push_str(&format!(" brings {:?} {knows:?}\n", a.tools));
        }
        // What an agent is given, what its text reads, where its address is
        // kept and what it does on a failure: only when there is any, so a
        // program written before agents took inputs reads as it did.
        if !a.params.is_empty()
            || a.system_parts.is_some()
            || !a.given.is_empty()
            || a.url_var.is_some()
            || a.on_fail.is_some()
        {
            let inputs: Vec<String> = a
                .params
                .iter()
                .map(|p| format!("{}:{} {:?}", p.name, spelled(&p.ty, file), p.default))
                .collect();
            all.push_str(&format!(
                " takes [{}] system {:?} given {:?} at {:?} on fail {:?}\n",
                inputs.join(","),
                a.system_parts,
                a.given,
                a.url_var,
                a.on_fail.as_ref().map(|(acts, _)| acts),
            ));
        }
    }
    // What an agent holds its tasks to, and what is sent with each turn:
    // only when there is any, so a program written before reads as it did.
    for a in &file.agents {
        if a.temperature.is_some()
            || a.top_p.is_some()
            || a.seed.is_some()
            || !a.stop.is_empty()
            || !a.house.is_empty()
        {
            all.push_str(&format!(
                "agent {} sends {:?} {:?} {:?} {:?} holds {:?}\n",
                a.name,
                a.temperature,
                a.top_p,
                a.seed,
                a.stop,
                crate::house::describe(&a.house)
            ));
        }
    }
    for a in file.agents.iter().filter(|a| !a.parameters.is_empty()) {
        all.push_str(&format!("agent {} sends {:?}\n", a.name, a.parameters));
    }
    for t in &file.tls {
        all.push_str(&format!(
            "tls {} {:?} {:?} {:?} {:?}\n",
            t.name, t.hosts, t.cert, t.key, t.ca
        ));
    }
    for s in &file.screens {
        all.push_str(&format!(
            "screen {} {:?} {:?} {:?} {:?} {:?} {:?}\n",
            s.which, s.url, s.url_var, s.key, s.protocol, s.model, s.tool
        ));
    }
    for (kind, sets) in [("tools", &file.tools), ("handlers", &file.handler_sets)] {
        for e in sets {
            // The name of the variable an address is kept in, like a key's:
            // where it points on this machine is not the program's.
            if let Some(var) = &e.url_var {
                all.push_str(&format!("{kind} {} at {var}\n", e.name));
            }
            all.push_str(&format!(
                "{kind} {} {:?} {:?} {:?}{}\n",
                e.name,
                e.url,
                e.key,
                e.names,
                // Only when there is one, as for a price.
                e.timeout
                    .as_ref()
                    .map(|t| format!(" timeout {t}"))
                    .unwrap_or_default()
                    + &e.quiet
                        .as_ref()
                        .map(|q| format!(" quiet {q}"))
                        .unwrap_or_default()
                    + &e.poll
                        .as_ref()
                        .map(|p| format!(" poll {p}"))
                        .unwrap_or_default()
                    + &e.tries.map(|n| format!(" tries {n}")).unwrap_or_default()
                    + &e.rest
                        .as_ref()
                        .map(|r| format!(" rest {} {}", r.long, r.after))
                        .unwrap_or_default()
                    + &match e.hosts.is_empty() {
                        true => String::new(),
                        false => format!(" hosts {:?}", e.hosts),
                    }
                    + &match e.headers.is_empty() {
                        true => String::new(),
                        false => format!(" headers {:?}", e.headers),
                    }
                    + &e.oauth
                        .as_ref()
                        .map(|o| {
                            let mut o = o.clone();
                            o.line = 0;
                            format!(" {o:?}")
                        })
                        .unwrap_or_default()
                    + &e.login
                        .as_ref()
                        .map(|l| {
                            let mut l = l.clone();
                            l.line = 0;
                            format!(" {l:?}")
                        })
                        .unwrap_or_default()
                    + &signed_as(e)
                    + &e.x402
                        .as_ref()
                        .map(|x| {
                            let mut x = x.clone();
                            x.line = 0;
                            format!(" {x:?}")
                        })
                        .unwrap_or_default()
                    + &e.mandate
                        .as_ref()
                        .map(|m| {
                            let mut m = m.clone();
                            m.line = 0;
                            format!(" {m:?}")
                        })
                        .unwrap_or_default()
                    + &e.image
                        .as_ref()
                        .map(|i| format!(" {i:?}"))
                        .unwrap_or_default()
                    + &e.ucp
                        .as_ref()
                        .map(|p| format!(" ucp {p}"))
                        .unwrap_or_default()
                    + &if e.apis.is_empty() {
                        String::new()
                    } else {
                        // Spelled as it was before a tool could say what it
                        // answers, so a run begun then is still carried over.
                        let tools: Vec<String> = e
                            .apis
                            .iter()
                            .map(|t| {
                                format!(
                                    "ApiTool {{ name: {:?}, method: {:?}, path: {:?}, describe: {:?}, inputs: {:?}, line: {:?} }}{}{}",
                                    t.name,
                                    t.method,
                                    t.path,
                                    t.describe,
                                    t.inputs,
                                    t.line,
                                    t.output
                                        .as_ref()
                                        .map(|o| format!(" -> {}", spelled(o, file)))
                                        .unwrap_or_default(),
                                    match (t.once, t.has_input && t.inputs.is_empty()) {
                                        (true, true) => " once input{}",
                                        (true, false) => " once",
                                        (false, true) => " input{}",
                                        (false, false) => "",
                                    }
                                ) + &t
                                    .whole
                                    .as_ref()
                                    .map(|b| format!(" body {b}"))
                                    .unwrap_or_default()
                                    + &match t.sent_as.is_empty() {
                                        true => String::new(),
                                        false => format!(" as {:?}", t.sent_as),
                                    }
                                    + &match t.made.is_empty() {
                                        true => String::new(),
                                        false => format!(
                                            " sends {:?}",
                                            (t.made.iter())
                                                .map(|m| (&m.header, &m.src))
                                                .collect::<Vec<_>>()
                                        ),
                                    }
                                    + if t.parts { " as parts" } else { "" }
                                    + if t.empty { " body none" } else { "" }
                                    + &match t.xml.is_some() || t.media.is_some() {
                                        true => format!(" {}", t.body_as().unwrap_or_default()),
                                        false => String::new(),
                                    }
                            })
                            .collect();
                        let query = e.query.as_ref().map(|q| format!(" query {q:?}"));
                        let query = (e.cookie.as_ref())
                            .map(|c| format!(" cookie {c:?}"))
                            .or(query);
                        let proto = e.proto.as_ref().map(|p| format!(" proto {:?}", p.path));
                        format!(
                            " api {:?}{}{}{} [{}]",
                            e.header,
                            query.unwrap_or_default(),
                            proto.unwrap_or_default(),
                            e.a2a.as_ref().map(|a| a.shown()).unwrap_or_default(),
                            tools.join(", ")
                        )
                    }
                    + &if e.contracts.is_empty() {
                        String::new()
                    } else {
                        format!(" contracts {:?}", e.contracts)
                    }
            ));
        }
    }
    for sig in &file.signals {
        // The engine's own (`version_deployed`) is not the program's.
        if sig.line == 0 && sig.name == crate::deploy::SIGNAL {
            continue;
        }
        all.push_str(&format!("signal {} {}\n", sig.name, spelled(&sig.ty, file)));
    }
    if let Some(team) = &file.team {
        all.push_str(&format!("team {:?}\n", team.goal));
        for m in &team.metrics {
            all.push_str(&format!(
                "metric {} {} {}\n",
                m.name,
                spelled(&m.ty, file),
                m.start
            ));
        }
        for (_, src, _) in &team.targets {
            all.push_str(&format!("target {src}\n"));
        }
    }
    for rule in &file.policy {
        // How a move is decided is not what a run does.
        if matches!(rule, Policy::Migrate(..)) {
            continue;
        }
        all.push_str(&format!("policy {rule:?}\n"));
    }
    for h in &file.policy_gates {
        if let Hook::Gate(pattern, _, src) = h {
            all.push_str(&format!("policy gate {pattern} {src}\n"));
        }
    }
    for r in &file.rules {
        let params: Vec<String> = r
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, spelled(&p.ty, file)))
            .collect();
        all.push_str(&format!(
            "rule {}({}) = {}\n",
            r.name,
            params.join(", "),
            r.src
        ));
    }
    // What an `fn` gives is part of every step that asks it.
    for d in &file.fns {
        let params: Vec<String> = d
            .params
            .iter()
            .map(|p| format!("{}: {} = {:?}", p.name, spelled(&p.ty, file), p.default))
            .collect();
        all.push_str(&format!(
            "fn {}({}) -> {} {:?}\n",
            d.name,
            params.join(", "),
            spelled(&d.out, file),
            d.body
        ));
    }
    let (mut roles, mut context) = (file.roles.clone(), file.context.clone());
    roles.sort();
    context.sort();
    all.push_str(&format!("roles {roles:?} context {context:?}\n"));
    let mut typed: Vec<String> = file
        .context_types
        .iter()
        .map(|(n, t, _)| format!("context {n}: {t:?}\n"))
        .collect();
    typed.sort();
    typed.dedup();
    all.push_str(&typed.concat());
    for t in &file.types {
        if t.line == 0 && t.name == crate::deploy::TYPE {
            continue;
        }
        all.push_str(&format!(
            "type {}\n",
            spelled(&Type::Named(t.name.clone()), file)
        ));
    }
    for t in &file.texts {
        all.push_str(&format!("text {} {:?}\n", t.name, t.content));
    }
    if let Some(p) = &file.people {
        all.push_str(&format!("people {}\n", p.from));
    }
    // Only where there are skills, so a program with none reads as it did:
    // what each is called, what the agent is told of it and what its files hold.
    for s in &file.skills {
        let files: Vec<String> = s
            .files
            .iter()
            .map(|f| format!("{}={}", f.path, f.sha))
            .collect();
        all.push_str(&format!(
            "skill {} {:?} {:?} {}\n",
            s.name,
            s.title,
            s.description,
            files.join(",")
        ));
    }
    for a in file.agents.iter().filter(|a| !a.skills.is_empty()) {
        all.push_str(&format!("skills {} {:?}\n", a.name, a.skills));
    }
    // What is remembered and known: each with the type of what it holds.
    for m in &file.memories {
        all.push_str(&format!(
            "memory {} {} by {}\n",
            m.name,
            spelled(&m.ty, file),
            m.by
        ));
    }
    for s in &file.sessions {
        all.push_str(&format!(
            "session {} by {} window {}\n",
            s.name, s.by, s.window
        ));
    }
    for k in &file.knowledge {
        all.push_str(&format!(
            "{}\n",
            crate::knowledge::fingerprint(k).replace('\0', " ")
        ));
    }
    key_of(&[&all])
}

/// Folds what is only known once the whole program is read into the
/// fingerprints: the full shape of each output, and the declarations.
pub fn seal(file: &mut File) {
    fn steps(list: &mut [Step], types: &File) {
        for s in list {
            match s {
                Step::Task(t) => {
                    t.def = key_of(&[&t.def.to_string(), &spelled(&t.out_type, types)])
                }
                Step::Ask(a) => a.def = key_of(&[&a.def.to_string(), &spelled(&a.out_type, types)]),
                Step::Workflow(w) => {
                    w.def = key_of(&[&w.def.to_string(), &spelled(&w.out_type, types)]);
                    steps(&mut w.body.steps, types);
                }
                Step::For(f) => steps(&mut f.steps, types),
                Step::Parallel(list, _) | Step::Seq(list) => steps(list, types),
                Step::Hold(_)
                | Step::Race(_)
                | Step::Listen(_)
                | Step::Stages(_)
                | Step::Branches(_)
                | Step::Undo(_) => {
                    for b in s.blocks_mut() {
                        steps(b, types);
                    }
                }
                Step::Repeat(r) => steps(&mut r.steps, types),
                Step::Follow(f) => steps(&mut f.steps, types),
                Step::If(i) => {
                    steps(&mut i.then, types);
                    steps(&mut i.els, types);
                }
                _ => {}
            }
        }
    }
    let types = file.clone();
    file.decl = declarations(&types);
    for w in &mut file.workflows {
        // A workflow's fingerprint also covers the types of what flows in.
        let ins: Vec<String> = w.params.iter().map(|p| spelled(&p.ty, &types)).collect();
        w.def = key_of(&[
            &w.def.to_string(),
            &spelled(&w.out_type, &types),
            &ins.join(","),
        ]);
        steps(&mut w.body.steps, &types);
    }
}

/// The places of one version of a program: what each is called and how it is
/// written, and the `let`s worked out before it, which it may read.
#[derive(Default)]
struct Places {
    at: HashMap<String, (String, u32)>,
    /// Every `let`: its name, how it is written, and the one before it.
    lets: Vec<(String, u32, Option<usize>)>,
    /// The last `let` before each place.
    before: HashMap<String, Option<usize>>,
    last: Option<usize>,
}

impl Places {
    fn insert(&mut self, at: String, what: (String, u32)) {
        self.before.insert(at.clone(), self.last);
        self.at.insert(at, what);
    }
    fn get(&self, at: &str) -> Option<&(String, u32)> {
        self.at.get(at)
    }
    fn contains_key(&self, at: &str) -> bool {
        self.at.contains_key(at)
    }
    /// The `let`s before a place, the first one first.
    fn read_at(&self, at: &str) -> Vec<(&str, u32)> {
        let mut out = vec![];
        let mut next = self.before.get(at).copied().flatten();
        while let Some(i) = next {
            let (name, def, earlier) = &self.lets[i];
            out.push((name.as_str(), *def));
            next = *earlier;
        }
        out.reverse();
        out
    }

    /// Every place of a workflow, and of those its run went on to by a name
    /// only the run knew.
    fn of(program: &Program, wf: &Workflow, events: &[Value]) -> Places {
        let mut now = Places::default();
        now.insert(
            "1@frame".into(),
            (format!("the settings of `{}`", wf.name), wf.frame),
        );
        now.insert(
            "@decl".into(),
            (
                "the declarations (agents, tools, handlers, types, imported texts)".into(),
                program.file.decl,
            ),
        );
        places(&program.file, &wf.body.steps, "1", "", &mut now);
        for (w, at) in crate::deep::went(&program.file, events) {
            let at = open_loops(&at);
            if now.contains_key(&at) {
                now.last = now.before.get(&at).copied().flatten();
                places(&program.file, &w.body.steps, &at, "", &mut now);
            }
        }
        now
    }
}

/// A `let` that is not what it was, though something played stands after it.
fn unlike(was: &[(&str, u32)], now: &[(&str, u32)]) -> Option<String> {
    if was == now {
        return None;
    }
    let same = |a: &[(&str, u32)], l: &(&str, u32)| a.contains(l);
    if let Some((name, _)) = was.iter().find(|l| !same(now, l)) {
        let there = now.iter().any(|(n, _)| n == name);
        let how = if there { "has changed" } else { "is gone" };
        return Some(format!(
            "`let {name}`, which was worked out before it, {how}"
        ));
    }
    match now.iter().find(|l| !same(was, l)) {
        Some((name, _)) => Some(format!("`let {name}` now stands before it")),
        None => Some("the `let`s before it are in another order".into()),
    }
}

/// Everything of a workflow that a journal can point at, by its place, loops
/// left open: `1.2.1[].2` for a step, `1.2[]#3` for the third block there,
/// `1.2@frame` for a workflow's settings.
fn places(file: &File, steps: &[Step], addr: &str, idx: &str, out: &mut Places) {
    // What a block names is named in it only.
    let outside = out.last;
    places_in(file, steps, addr, idx, out);
    out.last = outside;
}

fn places_in(file: &File, steps: &[Step], addr: &str, idx: &str, out: &mut Places) {
    for s in steps {
        match s {
            Step::Let(name, e, _, ty) => {
                let def = key_of(&[&format!("{name} {e:?} {ty:?}")]);
                out.lets.push((name.clone(), def, out.last));
                out.last = Some(out.lets.len() - 1);
            }
            Step::Task(t) => {
                out.insert(format!("{addr}.{}{idx}", t.num), (t.name.clone(), t.def));
                for w in &t.needs {
                    if let Step::WaitHeld(w) = w {
                        let said = w.shown();
                        out.insert(format!("{addr}.{}{idx}", w.num), (said, w.def));
                    }
                }
            }
            Step::Ask(a) => {
                out.insert(
                    format!("{addr}.{}{idx}", a.num),
                    (a.out_name.clone(), a.def),
                );
            }
            Step::Emit(e) => {
                out.insert(
                    format!("{addr}.{}{idx}", e.num),
                    (format!("emit {}", e.signal), e.def),
                );
            }
            Step::Keep(k) => {
                out.insert(format!("{addr}.{}{idx}", k.num), (k.label(), k.def));
            }
            Step::Stop(s) => {
                out.insert(format!("{addr}.{}{idx}", s.num), (s.said(), s.def));
            }
            Step::Post(po) => {
                out.insert(
                    format!("{addr}.{}{idx}", po.num),
                    (format!("post {}", po.metric), po.def),
                );
            }
            Step::Call(c) => {
                out.insert(
                    format!("{addr}.{}{idx}", c.num),
                    (format!("call {}", c.tool), c.def),
                );
            }
            Step::Say(say) => {
                out.insert(
                    format!("{addr}.{}{idx}", say.num),
                    (say.word().to_string(), say.def),
                );
            }
            Step::Wait(w) => {
                out.insert(
                    format!("{addr}.{}{idx}", w.num),
                    (format!("wait {}", w.time), w.def),
                );
            }
            Step::WaitHeld(w) => {
                out.insert(format!("{addr}.{}{idx}", w.num), (w.shown(), w.def));
            }
            Step::WaitSignal(w) => {
                out.insert(
                    format!("{addr}.{}{idx}", w.num),
                    (format!("wait for signal {}", w.signals()), w.def),
                );
            }
            Step::Follow(f) => {
                out.insert(
                    format!("{addr}.{}{idx}", f.num),
                    (format!("follow until {}", f.until_src), f.def),
                );
                places(file, &f.look, addr, &format!("{idx}[]"), out);
                places(file, &f.steps, addr, &format!("{idx}[]"), out);
            }
            Step::Watch(w) => {
                out.insert(
                    format!("{addr}.{}{idx}", w.num),
                    (format!("watch {}", w.signal), w.def),
                );
                places(file, &w.look, addr, idx, out);
            }
            Step::Workflow(w) => {
                let a = format!("{addr}.{}{idx}", w.num);
                out.insert(
                    format!("{a}@frame"),
                    (format!("the settings of `{}`", w.name), w.frame),
                );
                out.insert(a.clone(), (w.name.clone(), w.def));
                places(file, &w.body.steps, &a, "", out);
            }
            // A spawned run is a run of its own: its steps are not this one's.
            Step::Run(r) if r.background => {}
            Step::Run(r) => {
                if let Some(target) = file.workflow(&r.target) {
                    let a = format!("{addr}.{}{idx}", r.num);
                    out.insert(
                        format!("{a}@frame"),
                        (format!("the settings of `{}`", target.name), target.frame),
                    );
                    out.insert(a.clone(), (target.name.clone(), target.def));
                    if !r.deeper {
                        places(file, &target.body.steps, &a, "", out);
                    }
                }
            }
            Step::For(f) => {
                out.insert(
                    format!("{addr}{idx}#{}", f.seq),
                    (format!("for {}", f.var), f.def),
                );
                if let Some(m) = &f.more {
                    out.insert(
                        format!("{addr}.{}{idx}", m.num),
                        (format!("each signal {}", m.signal), m.def),
                    );
                }
                places(file, &f.steps, addr, &format!("{idx}[]"), out);
            }
            Step::Repeat(r) => {
                out.insert(
                    format!("{addr}{idx}#{}", r.seq),
                    (format!("repeat until {}", r.src), r.def),
                );
                places(file, &r.steps, addr, &format!("{idx}[]"), out);
            }
            Step::Stages(g) => {
                out.insert(format!("{addr}{idx}#{}", g.seq), (g.called(), g.def));
                for s in &g.list {
                    places(file, &s.steps, addr, &format!("{idx}[][]"), out);
                }
            }
            Step::Listen(l) => {
                out.insert(format!("{addr}{idx}#{}", l.seq), (l.called(), l.def));
                for ear in &l.ears {
                    places(file, &ear.steps, addr, &format!("{idx}[][]"), out);
                }
            }
            Step::If(i) => {
                let label = format!("if {}", i.src);
                out.insert(
                    format!("{addr}{idx}#{}then", i.seq),
                    (label.clone(), i.def_then),
                );
                out.insert(format!("{addr}{idx}#{}else", i.seq), (label, i.def_else));
                places(file, &i.then, addr, idx, out);
                places(file, &i.els, addr, idx, out);
            }
            Step::Race(r) => {
                out.insert(
                    format!("{addr}{idx}#{}", r.seq),
                    ("race".to_string(), r.def),
                );
                for b in &r.ways {
                    places(file, b, addr, &format!("{idx}[]"), out);
                }
            }
            Step::Branches(b) => {
                let at = format!("{addr}{idx}#{}", b.seq);
                out.insert(at.clone(), (s.label(), b.def));
                for (k, one) in b.list.iter().enumerate() {
                    let head = one.head(&b.list);
                    out.insert(
                        format!("{at}branch{k}"),
                        (format!("branch {head}").trim_end().to_string(), one.def),
                    );
                    places(file, &one.steps, addr, &format!("{idx}[]"), out);
                }
            }
            Step::Parallel(list, _) => places(file, list, addr, idx, out),
            // Several steps written as one: what they name is named after them.
            Step::Seq(list) => places_in(file, list, addr, idx, out),
            Step::Hold(h) => {
                out.insert(format!("{addr}.{}{idx}", h.num), (h.called(), h.def));
                for b in s.blocks() {
                    places(file, b, addr, idx, out);
                }
            }
            Step::Undo(u) => {
                out.insert(
                    format!("{addr}.{}{idx}", u.num),
                    ("undo".to_string(), u.def),
                );
                places(file, &u.steps, addr, idx, out);
            }
            Step::Made(u) => {
                out.insert(
                    format!("{addr}.{}{idx}", u.num),
                    (format!("let {}", u.name), u.def),
                );
            }
            Step::Ensure(en, _, seq, def) => {
                out.insert(
                    format!("{addr}{idx}#{seq}"),
                    (format!("ensure {}", en.src()), *def),
                );
            }
            _ => {}
        }
    }
}

/// `1.2.1[3].2` -> `1.2.1[].2`
fn open_loops(addr: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in addr.chars() {
        match c {
            '[' => {
                inside = true;
                out.push('[');
            }
            ']' => {
                inside = false;
                out.push(']');
            }
            _ if inside => {}
            _ => out.push(c),
        }
    }
    out
}

/// What a run can be waiting at: the places a version of the program may
/// have, by address with loops left open.
#[derive(Debug, Clone, PartialEq)]
enum Point {
    /// A question to a person: who is asked, what the answer is called, what
    /// kind of answer (`Approval`, or a value) and, spelled out, its type.
    Ask {
        roles: Vec<String>,
        name: String,
        approval: bool,
        ty: String,
        out_type: Type,
    },
    Wait,
}

fn points(file: &File, steps: &[Step], addr: &str, idx: &str, out: &mut HashMap<String, Point>) {
    for s in steps {
        match s {
            Step::Ask(a) => {
                out.insert(
                    format!("{addr}.{}{idx}", a.num),
                    Point::Ask {
                        roles: a.asked().map(|(r, _)| r.to_string()).collect(),
                        name: a.out_name.clone(),
                        approval: a.out_type == Type::Approval,
                        ty: spelled(&a.out_type, file),
                        out_type: a.out_type.clone(),
                    },
                );
            }
            Step::Wait(w) => {
                out.insert(format!("{addr}.{}{idx}", w.num), Point::Wait);
            }
            Step::Workflow(w) => points(
                file,
                &w.body.steps,
                &format!("{addr}.{}{idx}", w.num),
                "",
                out,
            ),
            Step::Run(r) if r.background || r.deeper => {}
            Step::Run(r) => {
                if let Some(target) = file.workflow(&r.target) {
                    points(
                        file,
                        &target.body.steps,
                        &format!("{addr}.{}{idx}", r.num),
                        "",
                        out,
                    );
                }
            }
            Step::For(f) => points(file, &f.steps, addr, &format!("{idx}[]"), out),
            Step::Repeat(r) => points(file, &r.steps, addr, &format!("{idx}[]"), out),
            Step::If(i) => {
                points(file, &i.then, addr, idx, out);
                points(file, &i.els, addr, idx, out);
            }
            Step::Race(r) => {
                for b in &r.ways {
                    points(file, b, addr, &format!("{idx}[]"), out);
                }
            }
            Step::Stages(g) => {
                for s in &g.list {
                    points(file, &s.steps, addr, &format!("{idx}[][]"), out);
                }
            }
            Step::Listen(l) => {
                for ear in &l.ears {
                    points(file, &ear.steps, addr, &format!("{idx}[][]"), out);
                }
            }
            Step::Branches(b) => {
                for one in &b.list {
                    points(file, &one.steps, addr, &format!("{idx}[]"), out);
                }
            }
            Step::Parallel(list, _) | Step::Seq(list) => points(file, list, addr, idx, out),
            Step::Hold(_) | Step::Undo(_) => {
                for b in s.blocks() {
                    points(file, b, addr, idx, out);
                }
            }
            _ => {}
        }
    }
}

fn points_of(program: &Program, wf: &Workflow, events: &[Value]) -> HashMap<String, Point> {
    let mut out = HashMap::new();
    points(&program.file, &wf.body.steps, "1", "", &mut out);
    for (w, at) in crate::deep::went(&program.file, events) {
        let at = open_loops(&at);
        points(&program.file, &w.body.steps, &at, "", &mut out);
    }
    out
}

/// Where the run waits: each open question and each `wait` begun and not over,
/// by address (loops open), with what it is called in the journal.
fn waiting(j: &Journal) -> Vec<(String, String, Value)> {
    let mut at: Vec<(String, String, Value)> = vec![];
    // What the losers of a race were waiting for is waited for no more.
    let behind = crate::race::Behind::of(&j.events);
    // A question asked and not played to its end: open, or answered and
    // not yet read back by the run. The last time it was asked is the one.
    for q in j.events.iter().filter(|e| e["kind"] == "ask.waiting") {
        let a = q["addr"].as_str().unwrap_or("");
        let over = j
            .events
            .iter()
            .any(|d| d["kind"] == "ask.done" && d["addr"] == q["addr"]);
        if over || behind.has(a) {
            continue;
        }
        at.retain(|(x, _, e)| {
            !(e["kind"] == "ask.waiting" && x == &open_loops(a) && e["addr"] == q["addr"])
        });
        at.push((
            open_loops(a),
            q["path"].as_str().unwrap_or("").to_string(),
            q.clone(),
        ));
    }
    for w in j.events.iter().filter(|e| e["kind"] == "wait.started") {
        let a = w["addr"].as_str().unwrap_or("");
        if !behind.has(a)
            && !j
                .events
                .iter()
                .any(|d| d["kind"] == "wait.done" && d["addr"] == w["addr"])
        {
            at.push((
                open_loops(a),
                w["path"].as_str().unwrap_or("").to_string(),
                w.clone(),
            ));
        }
    }
    for w in j.events.iter().filter(|e| e["kind"] == "signal.waiting") {
        let a = w["addr"].as_str().unwrap_or("");
        let over = |d: &Value| {
            matches!(
                d["kind"].as_str(),
                Some("signal.received" | "signal.timeout")
            ) && d["addr"] == w["addr"]
                && d["data"]["round"] == w["data"]["round"]
        };
        if !behind.has(a) && !j.events.iter().any(over) {
            at.push((
                open_loops(a),
                w["path"].as_str().unwrap_or("").to_string(),
                w.clone(),
            ));
        }
    }
    at
}

/// Whether the places a run waits at are in the new program, and would take
/// what the run holds there. `was` is the version the run is on, when it is
/// at hand: the types are then compared one with the other; without it, an
/// answer already given is held to the new type, and what the journal says of
/// the question (who is asked, approve or provide) to the new question.
///
/// Compatible means:
/// - the same kind of step at the same address (a question where there was a
///   question, a `wait` where there was a `wait`);
/// - for a question: the same person asked, the same name for the answer
///   (steps after it read it by that name), the same kind of answer, and,
///   for a value, the same type, spelled out down to its fields. A type that
///   only grew a field is another type: an answer given to one is not
///   always one of the other;
/// - for a step that waits to be tried again, or for room under a limit: a
///   step at that address;
/// - for a `wait`: nothing more. Its moment is on record and stays; the time
///   written in the new program is for a `wait` not begun yet;
/// - for a `wait for signal`: the same step, as it was written (`prove`
///   compares it): which signals are its own is on record from its `where`.
fn check_waiting(
    j: &Journal,
    program: &Program,
    now: &HashMap<String, Point>,
    was: Option<&HashMap<String, Point>>,
    steps: &Places,
    problems: &mut Vec<String>,
) {
    for (addr, path, ev) in waiting(j) {
        let d = &ev["data"];
        if ev["kind"] == "signal.waiting" {
            continue;
        }
        // Held back inside a step, before it is tried again or until a limit
        // has room (`1.2#limit31`): no step of its own, and the one it holds
        // back has not been done.
        if let (Some((step, _)), "wait.started") =
            (addr.split_once('#'), ev["kind"].as_str().unwrap_or(""))
        {
            if !steps.contains_key(step) {
                let what = match d["why"].as_str() {
                    Some("limit") => "for room under a limit of the policy",
                    _ => "before it is tried again",
                };
                problems.push(format!(
                    "`{path}` ({step}) waits {what}, and the program has nothing at that place any more"
                ));
            }
            continue;
        }
        let here = now.get(&addr);
        match (ev["kind"].as_str().unwrap_or(""), here) {
            ("ask.waiting", Some(Point::Ask { roles: asks, name, approval, ty, out_type })) => {
                let roles: Vec<&str> = d["roles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r.as_str())
                    .collect();
                if !asks.iter().any(|r| roles.contains(&r.as_str())) {
                    problems.push(format!(
                        "the question `{path}` ({addr}) is open to `{}`, and the program now asks `{}` there",
                        roles.join(", "),
                        asks.join(", ")
                    ));
                }
                let choices: Vec<&str> = d["choices"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r.as_str())
                    .collect();
                if choices.contains(&"approve") != *approval {
                    problems.push(format!(
                        "the question `{path}` ({addr}) is open as {}, and the program now asks {} there",
                        if *approval { "a value" } else { "an approval" },
                        if *approval { "for an approval" } else { "for a value" },
                    ));
                }
                match was.and_then(|w| w.get(&addr)) {
                    Some(Point::Ask { name: n0, ty: t0, .. }) => {
                        if n0 != name {
                            problems.push(format!(
                                "the question `{path}` ({addr}) is open, and its answer was called `{n0}`: it is now called `{name}`, and the steps after it read it by name"
                            ));
                        }
                        if t0 != ty {
                            problems.push(format!(
                                "the question `{path}` ({addr}) is open, and its answer was a `{n0}: {t0}`: it is now `{name}: {ty}`. An answer given to one is not always an answer to the other"
                            ));
                        }
                    }
                    _ => {
                        // The version it is on is not at hand: an answer
                        // already recorded must still be a value of the
                        // new type.
                        let id = d["id"].as_str().unwrap_or("");
                        if !approval {
                            let given = j.answer(id, d["n"].as_u64().unwrap_or(0) as u32);
                            if let Some(a) = given {
                                if let Err(m) = crate::expr::conform(&a["value"], out_type, &program.file) {
                                    problems.push(format!(
                                        "the question `{path}` ({addr}) has an answer on record, and it is not a `{ty}`: {m}"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            ("ask.waiting", Some(other)) => problems.push(format!(
                "the question `{path}` ({addr}) is open, and the program now has {} at that place",
                match other {
                    Point::Wait => "a `wait`",
                    Point::Ask { .. } => "a question",
                }
            )),
            ("wait.started", Some(Point::Wait)) => {}
            ("wait.started", Some(_)) => problems.push(format!(
                "the `wait` ({addr}) is parked, and the program now has a question at that place"
            )),
            (kind, None) => problems.push(format!(
                "the run waits at `{path}` ({addr}, {}), and the program has nothing there any more",
                if kind == "ask.waiting" { "a question" } else { "a `wait`" }
            )),
            _ => {}
        }
    }
}

pub fn migrate(program: &Program, journal: &str) -> Result<String, Vec<String>> {
    migrate_by(program, journal, "", false)
}

/// What the compiler compared to show that a run can go on in a new program.
#[derive(Debug, Clone, Default)]
pub struct Proof {
    pub from: String,
    pub to: String,
    pub workflow: String,
    /// Steps already played that are the same in both.
    pub played: usize,
    /// Everything that was compared, each as `path (address) what-it-was`:
    /// steps played, branches taken, loops begun, checks passed, settings.
    pub compared: Vec<String>,
    /// Where the run waits, as `path (address)`.
    pub waiting: Vec<String>,
}

impl Proof {
    /// As it is written on the run's `run.migrated` line.
    pub fn json(&self) -> Value {
        let cap = 40;
        json!({
            "played": self.played,
            "compared": self.compared.iter().take(cap).collect::<Vec<_>>(),
            "compared_total": self.compared.len(),
            "waiting": self.waiting,
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "{} step(s) already played are kept as they are, and everything it waits for is in the new program",
            self.played
        )
    }
}

/// Whether the run in `j` can go on in `program`, and what was compared to
/// show it. Nothing is written. `by`, when given, is held to the workflow's
/// rule for stopping a run.
pub fn prove(
    program: &Program,
    j: &Journal,
    journal: &str,
    by: &str,
) -> Result<Proof, Vec<String>> {
    let old = j.plan_now();
    if j.events.is_empty() {
        return Err(vec![format!("{journal}: no run in this journal")]);
    }
    let name = j.events[0]["data"]["workflow"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let Some(wf) = program.file.workflow(&name) else {
        return Err(vec![format!(
            "the program no longer has a workflow `{name}`"
        )]);
    };
    let now = Places::of(program, wf, &j.events);
    let mut problems: Vec<String> = vec![];
    // The version the run is on, when it is kept: the types of what waits are
    // then compared with what they were. Who may move a run is the rule of
    // the version it is on.
    let on = crate::versions::on_shared(program, journal).unwrap_or(None);
    if !by.is_empty() {
        let began = j.events[0]["data"]["by"].as_str().unwrap_or("");
        let rules = on
            .as_ref()
            .and_then(|p| p.file.workflow(&name))
            .unwrap_or(wf);
        if let Err(m) = crate::runtime::may_cancel(rules, by, began) {
            return Err(vec![m.replacen("may not stop", "may not carry over", 1)]);
        }
    }
    let ahead = points_of(program, wf, &j.events);
    let behind = on
        .as_ref()
        .and_then(|p| p.file.workflow(&name).map(|w| points_of(p, w, &j.events)));
    check_waiting(j, program, &ahead, behind.as_ref(), &now, &mut problems);
    let were = on
        .as_ref()
        .and_then(|p| p.file.workflow(&name).map(|w| Places::of(p, w, &j.events)));
    // What a person was asked about, or what the wait is for, was worked out
    // from the values before it: the steps after it are to read the same.
    for (addr, path, _) in waiting(j) {
        let at = addr.split('#').next().unwrap_or(&addr);
        let how = were
            .as_ref()
            .filter(|w| w.contains_key(at) && now.contains_key(at))
            .and_then(|w| unlike(&w.read_at(at), &now.read_at(at)));
        if let Some(how) = how {
            problems.push(format!("the run waits at `{path}` ({addr}), and {how}"));
        }
    }
    problems.dedup();
    let mut proof = Proof {
        from: old,
        to: program.plan.clone(),
        workflow: name,
        ..Proof::default()
    };
    for (addr, path, _) in waiting(j) {
        proof.waiting.push(format!("{path} ({addr})"));
    }
    for ev in &j.events {
        let addr = ev["addr"].as_str().unwrap_or("");
        let path = ev["path"].as_str().unwrap_or("");
        let d = &ev["data"];
        let seq = d["seq"].as_u64().unwrap_or(0);
        let kind = ev["kind"].as_str().unwrap_or("");
        // What each kind of record points at, and where it keeps its fingerprint.
        let (place, field, what) = match kind {
            "run.started" => ("@decl".to_string(), "decl", "in force when the run began"),
            "workflow.started" => (
                format!("{}@frame", open_loops(addr)),
                "frame",
                "in force when it began",
            ),
            "task.done" | "ask.done" => (open_loops(addr), "def", "played"),
            // The run's own workflow is still open: it is the one changing.
            "workflow.done" if addr != "1" => (open_loops(addr), "def", "played"),
            "loop.expanded" | "repeat.round" | "loop.broke" | "item.skipped" | "race.won"
            | "loop.enough" | "race.failed" | "block.left" | "tries.spent" => {
                (format!("{}#{seq}", open_loops(addr)), "def", "begun")
            }
            "branch.stopped" if d["while"].is_array() || d["by"].is_string() => (
                format!("{}#{seq}branch{}", open_loops(addr), d["branch"]),
                "def",
                "decided",
            ),
            "branch.begun" | "branch.skipped" | "branch.settled" | "branch.ended" => (
                format!("{}#{seq}branch{}", open_loops(addr), d["branch"]),
                "def",
                "decided",
            ),
            "branch.taken" => (
                format!(
                    "{}#{seq}{}",
                    open_loops(addr),
                    d["taken"].as_str().unwrap_or("")
                ),
                "def",
                "decided",
            ),
            // What gave a value, or did something.
            "call.done" | "uuid.made" | "now.read" | "events.counted" | "random.drawn"
            | "turn.given" | "least.given" | "worked.counted" | "run.named" | "version.read"
            | "env.read" | "text.sealed" | "text.unsealed" | "text.signed" | "mark.checked"
            | "note.written" | "queue.put" | "queue.closed" | "queue.taken" | "queue.looked"
            | "queue.marked" | "queue.handed" | "queue.refused" | "queue.counted"
            | "memory.recalled" | "memory.read" | "memory.written" | "memory.forgotten"
            | "rule.proposed" | "run.shown" | "run.looked" | "run.stopped" | "runs.stopped"
            | "work.moved" | "run.spoken" | "metric.posted" | "signal.emitted"
            | "signal.received" | "signal.timeout" | "follow.done" | "watch.done"
            | "undo.ready" | "branch.stopped" | "stop.said" | "together.kept"
                if d["def"].is_u64() =>
            {
                let at = open_loops(addr);
                // What a `watch` sends is numbered under it.
                let under = at.strip_suffix("[]").filter(|_| !now.contains_key(&at));
                (under.unwrap_or(&at).to_string(), "def", "played")
            }
            "signal.waiting" | "follow.started" if d["def"].is_u64() => {
                (open_loops(addr), "def", "begun")
            }
            // What was said, how long was waited, and the locks round some
            // steps: past, and read by nothing after. The words may change;
            // the step is still of its kind.
            "said" | "notify.sent" | "wait.done" | "lock.taken" if !addr.contains('#') => {
                (open_loops(addr), "", "played")
            }
            // A workflow's own check, passed. A task's checks are part of the task.
            "ensure.passed" if d["seq"].is_u64() => {
                (format!("{}#{seq}", open_loops(addr)), "def", "passed")
            }
            _ => continue,
        };
        // A place neither version has is the engine's own.
        if were.as_ref().is_some_and(|w| !w.contains_key(&place)) && !now.contains_key(&place) {
            continue;
        }
        let kinds = match kind {
            "said" => &["say", "show"][..],
            "notify.sent" => &["notify"],
            "wait.done" => &["wait"],
            "lock.taken" => &["hold"],
            _ => &[],
        };
        let of_kind = |label: &str| {
            let word = label.split_whitespace().next().unwrap_or("");
            kinds.is_empty() || kinds.contains(&word)
        };
        let was = match field {
            "" => Some(0),
            _ => d[field].as_u64(),
        };
        let Some(was) = was else {
            let p = "this run was recorded by an older Leash that kept no fingerprints: it cannot be carried over".to_string();
            if !problems.contains(&p) {
                problems.push(p);
            }
            continue;
        };
        let problem = match now.get(&place) {
            None => Some(format!(
                "`{path}` ({addr}) was {what}, and is no longer at that place in the program"
            )),
            // Said by what a step does when it fails (`on fail { notify ... }`):
            // its own place is that step's.
            Some((label, _))
                if !of_kind(label)
                    && !(were.as_ref())
                        .is_some_and(|w| (w.get(&place)).is_some_and(|(l, _)| !of_kind(l))) =>
            {
                Some(format!(
                    "`{path}` ({addr}) was {what}, and the program now has `{label}` at that place"
                ))
            }
            Some((label, def)) if !field.is_empty() && *def as u64 != was => Some(format!(
                "`{label}` ({addr}) was {what}, and has changed since"
            )),
            Some((label, _)) => were
                .as_ref()
                .and_then(|w| unlike(&w.read_at(&place), &now.read_at(&place)))
                .map(|how| format!("`{label}` ({addr}) was {what}, and {how}")),
        };
        match problem {
            Some(p) if !problems.contains(&p) => problems.push(p),
            Some(_) => {}
            None => {
                if what == "played" {
                    proof.played += 1;
                }
                let line = if path.is_empty() {
                    format!("{place} {what}")
                } else {
                    format!("{path} ({addr}) {what}")
                };
                if !proof.compared.contains(&line) {
                    proof.compared.push(line);
                }
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(proof)
}

/// Carries the run to `program`, if the compiler can show that it can go on
/// there. `by` is who asks: with a name, the workflow's access rules say
/// whether they may (whoever began the run, runs the workflow or decides in
/// it). With `dry`, nothing is written: the answer says what would happen.
pub fn migrate_by(
    program: &Program,
    journal: &str,
    by: &str,
    dry: bool,
) -> Result<String, Vec<String>> {
    migrate_as(program, journal, by, dry, None).map(|p| p.0)
}

/// As `migrate_by`, and the proof too. `note` is added to the `run.migrated`
/// line (what moved the run: the policy that said so).
///
/// The move is made under the mark that says a process plays the run, so
/// nobody plays it while the proof is made and the line is written; the new
/// version is kept beside the journal before the line is, so a run is never
/// on a version that is not kept. The line is the commit: written whole, the
/// run is on the new version; cut by a crash, it is cut off when the run is
/// next played and the run is on the one it was on, whole.
pub fn migrate_as(
    program: &Program,
    journal: &str,
    by: &str,
    dry: bool,
    note: Option<Value>,
) -> Result<(String, Proof), Vec<String>> {
    // Taken for the proof and the line; not for a dry run, which only reads.
    let mut j = if dry {
        Journal::existing_for_writing(journal).map_err(|e| vec![e])?
    } else {
        if !std::path::Path::new(journal).is_file() {
            return Err(vec![format!("{journal}: no such run")]);
        }
        Journal::play_signed(Some(journal), "", false, None).map_err(|e| {
            vec![if e.contains("being played") {
                "this run is being played by another process: carry it over when it waits"
                    .to_string()
            } else {
                e
            }]
        })?
    };
    let old = j.plan_now();
    if j.events.is_empty() {
        return Err(vec![format!("{journal}: no run in this journal")]);
    }
    j.plan = old.clone();
    if old == program.plan {
        return Ok((
            "this run is already on this version of the program".into(),
            Proof::default(),
        ));
    }
    if j.ended().is_some() {
        return Err(vec![
            "this run has ended: there is nothing to carry over".into()
        ]);
    }
    if dry {
        if let Some(who) = crate::journal::playing(journal) {
            return Err(vec![format!(
                "this run is being played by another process ({who}): carry it over when it waits"
            )]);
        }
    }
    let proof = prove(program, &j, journal, by)?;
    if dry {
        return Ok((
            format!("it can be carried over: {}", proof.summary()),
            proof,
        ));
    }
    // Kept before the line is written: a crash between the two leaves a
    // version no run is on, which pruning removes.
    crate::versions::keep(program, journal)
        .map_err(|e| vec![format!("the new version could not be kept: {e}")])?;
    // Numbered, so going to a version the run has been on before is a new
    // move and not one already made.
    let moves = j
        .events
        .iter()
        .filter(|e| e["kind"] == "run.migrated")
        .count() as u32;
    j.plan = program.plan.clone();
    let mut data = json!({"from": old, "to": program.plan, "by": by,
        "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
        "proof": proof.json()});
    if let Some(Value::Object(extra)) = note {
        for (k, v) in extra {
            data[k] = v;
        }
    }
    j.emit("1", &proof.workflow, "run.migrated", moves, data);
    if let Some(e) = j.broken.take() {
        return Err(vec![format!("the move could not be written: {e}")]);
    }
    Ok((
        format!(
            "carried over: {} step(s) already played are kept as they are; the rest will be played as the program now says",
            proof.played
        ),
        proof,
    ))
}
