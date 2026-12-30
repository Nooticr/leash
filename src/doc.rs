//! `leash doc`: the program's declarations as pages a person or an agent
//! reads, one for each module and an index: what each is called, its
//! signature as written, what its `///` lines say, where it is, and whether
//! it is `public`. `leash doc --check`: the public declarations that say
//! nothing of themselves.
//!
//! The program is read by the loader every other command uses, so modules
//! and packages are what the program reads. The pages hold nothing that
//! changes from one run to the next: no date, no absolute path, everything
//! sorted.

use crate::ast::{Type, EVERY};
use crate::real::Real as _;
use crate::{Program, FILE_SPAN};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Md,
    Html,
}

impl Format {
    pub fn parse(s: &str) -> Result<Format, String> {
        match s {
            "md" | "markdown" => Ok(Format::Md),
            "html" => Ok(Format::Html),
            other => Err(format!("--format {other}: `md` or `html`")),
        }
    }
    fn ext(self) -> &'static str {
        match self {
            Format::Md => "md",
            Format::Html => "html",
        }
    }
}

/// The order kinds are shown in on a page.
const KINDS: [&str; 17] = [
    "workflow", "task", "fn", "rule", "type", "enum", "trait", "signal", "lock", "rubric",
    "failures", "agent", "tools", "api", "db", "schedule", "role",
];

/// One line under a declaration: a field, a variant, a tool, a method.
#[derive(Clone, Debug, Default)]
struct Part {
    /// What it is called, and its type or form (`to: Text`, `get /orders/{id}`).
    head: String,
    /// What is said of it, in plain words.
    notes: Vec<String>,
    doc: Option<String>,
}

#[derive(Clone, Debug)]
struct Item {
    kind: &'static str,
    /// The name in its module.
    name: String,
    /// The name from the program's top (`tasks::classify`).
    full: String,
    module: String,
    file: String,
    line: usize,
    public: bool,
    signature: String,
    doc: Option<String>,
    /// What else is known of it, `key: value`, in order.
    facts: Vec<(String, String)>,
    parts_title: &'static str,
    parts: Vec<Part>,
    /// For a type: its methods, each as written.
    methods: Vec<Part>,
    /// The declared types it names, by their full name.
    uses: BTreeSet<String>,
}

#[derive(Debug)]
struct Module {
    /// `` for the program's top, `tasks::classify`, `greetings::tasks`.
    name: String,
    /// The package it is in, if any.
    package: Option<String>,
    files: BTreeSet<String>,
    items: Vec<Item>,
}

/// Everything there is to show: the modules, each with its declarations.
pub struct Docs {
    title: String,
    /// What the program says it is, `key: value`, and its summary.
    says: Vec<(String, String)>,
    summary: Option<String>,
    modules: Vec<Module>,
    /// Packages with what they come from.
    packages: Vec<(String, String)>,
}

/// A file of the program, read once: its lines, and what module it is.
struct Source {
    shown: String,
    lines: Vec<String>,
    module: String,
    package: Option<String>,
}

/// Reads what the program declares. `all`: a package's names that are not
/// `public` too.
pub fn collect(program: &Program, all: bool) -> Docs {
    let f = &program.file;
    let root = program.root.real().unwrap_or(program.root.clone());
    let mounts: Vec<(String, PathBuf)> = f
        .packages_used
        .iter()
        .map(|p| (p.name.clone(), p.dir.real().unwrap_or(p.dir.clone())))
        .collect();
    let sources: Vec<Source> = program
        .files
        .iter()
        .map(|shown| {
            let p = Path::new(shown);
            let canon = p.real().unwrap_or(p.to_path_buf());
            let home = mounts
                .iter()
                .filter(|(_, d)| canon.starts_with(d))
                .max_by_key(|(_, d)| d.as_os_str().len());
            let (module, package) = match home {
                Some((name, dir)) => {
                    let inner = crate::module_of(dir, &canon);
                    let m = if inner.is_empty() {
                        name.clone()
                    } else {
                        format!("{name}::{inner}")
                    };
                    (m, Some(name.clone()))
                }
                None => (crate::module_of(&root, &canon), None),
            };
            let rel = canon
                .strip_prefix(&root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| shown.clone());
            let text = crate::read_source(p).unwrap_or_default();
            Source {
                shown: rel,
                lines: text
                    .split('\n')
                    .map(|l| l.trim_end_matches('\r').to_string())
                    .collect(),
                module,
                package,
            }
        })
        .collect();
    let public: BTreeSet<&str> = f.public.iter().map(String::as_str).collect();
    let mut items: Vec<Item> = vec![];
    // Where a declaration is: its file, and its line there, when the file
    // is one of the program's and the line says its name.
    let place = |line: usize, name: &str| -> Option<(usize, usize)> {
        let (i, l) = (line / FILE_SPAN, line % FILE_SPAN);
        let src = sources.get(i)?;
        let text = src.lines.get(l.checked_sub(1)?)?;
        let short = name.rsplit("::").next().unwrap_or(name);
        text.contains(short).then_some((i, l))
    };
    let add = |items: &mut Vec<Item>,
               kind: &'static str,
               full: &str,
               line: usize,
               mode: Cut|
     -> Option<usize> {
        let (i, l) = place(line, full)?;
        let src = &sources[i];
        let name = full.rsplit("::").next().unwrap_or(full).to_string();
        // A name from the program's top that a module file declares is
        // under that module's path.
        let full_name = if src.module.is_empty() || full.contains("::") {
            full.to_string()
        } else {
            format!("{}::{full}", src.module)
        };
        items.push(Item {
            kind,
            public: public.contains(full) || public.contains(full_name.as_str()),
            name,
            full: full_name,
            module: src.module.clone(),
            file: src.shown.clone(),
            line: l,
            signature: signature(&src.lines, l, mode),
            doc: doc_above(&src.lines, l),
            facts: vec![],
            parts_title: "",
            parts: vec![],
            methods: vec![],
            uses: BTreeSet::new(),
        });
        Some(items.len() - 1)
    };
    for w in &f.workflows {
        let kind = if w.from_task { "task" } else { "workflow" };
        let Some(at) = add(&mut items, kind, &w.name, w.line, Cut::Header) else {
            continue;
        };
        let it = &mut items[at];
        for p in &w.params {
            named_in(&p.ty, &mut it.uses);
        }
        // Those of which something is said: the signature has every input.
        for p in w.params.iter().filter(|p| p.doc.is_some()) {
            it.parts_title = "Inputs";
            it.parts.push(Part {
                head: format!("{}: {}", p.name, crate::expr::type_name(&p.ty)),
                notes: vec![],
                doc: p.doc.clone(),
            });
        }
        named_in(&w.out_type, &mut it.uses);
        it.facts.extend(marks_said(&w.body.marks));
        for s in &w.body.schedules {
            it.facts.push(("schedule".into(), s.src()));
        }
        for l in &w.body.listens {
            it.facts.push((
                "begins on".into(),
                format!("signal {} as {}", l.said(), l.role),
            ));
        }
        for l in &w.body.when_listens {
            let said = match l.holds {
                true => format!("when {} as {}", l.src, l.role),
                false => format!("a change of {} as {}", l.src, l.role),
            };
            it.facts.push(("begins on".into(), said));
        }
        // Whom a signal it hears comes from, outside the program.
        for h in &f.webhooks {
            for l in &h.lines {
                if w.body
                    .listens
                    .iter()
                    .any(|x| x.signals().any(|s| s == l.signal))
                {
                    let what = if l.events.is_empty() {
                        "any event".to_string()
                    } else {
                        l.events.join(", ")
                    };
                    it.facts.push((
                        "said by".into(),
                        match h.heard {
                            Some(_) => format!("events {} ({what})", h.path),
                            None => format!("webhook {} ({what})", h.path),
                        },
                    ));
                }
            }
        }
    }
    let mut methods: BTreeMap<String, Vec<(String, Option<String>)>> = BTreeMap::new();
    for x in &f.fns {
        if let Some(m) = &x.method {
            if let Some((i, l)) = place(x.line, &m.name) {
                methods.entry(m.of.clone()).or_default().push((
                    signature(&sources[i].lines, l, Cut::Header),
                    doc_above(&sources[i].lines, l),
                ));
            }
            continue;
        }
        let Some(at) = add(&mut items, "fn", &x.name, x.line, Cut::Header) else {
            continue;
        };
        for p in &x.params {
            named_in(&p.ty, &mut items[at].uses);
        }
        named_in(&x.out, &mut items[at].uses);
    }
    // (One that a `require` was made into is said where it stands.)
    let own = f.inner_rules();
    for r in (f.rules.iter()).filter(|r| !own.contains(r.name.as_str())) {
        let Some(at) = add(&mut items, "rule", &r.name, r.line, Cut::Whole) else {
            continue;
        };
        for p in &r.params {
            named_in(&p.ty, &mut items[at].uses);
        }
    }
    for t in &f.types {
        if t.origin.is_some() {
            continue;
        }
        let kind = if t.variants.is_empty() {
            "type"
        } else {
            "enum"
        };
        let Some(at) = add(&mut items, kind, &t.name, t.line, Cut::Whole) else {
            continue;
        };
        let (i, _) = place(t.line, &t.name).unwrap_or_default();
        let lines = &sources[i].lines;
        let it = &mut items[at];
        if t.variants.is_empty() {
            it.parts_title = match t.held.is {
                Some(_) => "Held to",
                None => "Fields",
            };
            for (n, ty) in &t.fields {
                named_in(ty, &mut it.uses);
                let mut notes = vec![];
                if t.untrusted.contains(n) {
                    notes.push("untrusted".to_string());
                }
                it.parts.push(Part {
                    head: format!(
                        "{}: {}",
                        crate::names::as_written(n),
                        crate::usual::typed(ty, n, &t.held)
                    ),
                    notes,
                    doc: t.docs.iter().find(|(d, _)| d == n).map(|(_, d)| d.clone()),
                });
            }
            if let Some(is) = &t.held.is {
                named_in(is, &mut it.uses);
                it.facts.push(("is".into(), crate::expr::type_name(is)));
            }
            if !t.held.known.is_empty() {
                let all = t.held.known.iter().map(|c| format!("\"{c}\" | "));
                let all = all.collect::<String>();
                it.facts
                    .push(("one of".into(), format!("{all}any other text")));
            }
            for g in &t.guards {
                it.parts.push(Part {
                    head: format!("require {}", g.src),
                    notes: vec![],
                    doc: Some(g.says.clone()),
                });
            }
            if !t.choices.is_empty() {
                it.facts.push((
                    "one of".into(),
                    t.choices
                        .iter()
                        .map(|c| format!("\"{c}\""))
                        .collect::<Vec<_>>()
                        .join(" | "),
                ));
            }
        } else {
            it.parts_title = "Variants";
            for v in &t.variants {
                let l = v.line % FILE_SPAN;
                let mut head = v.name.clone();
                if !v.fields.is_empty() {
                    let fs: Vec<String> = v
                        .fields
                        .iter()
                        .map(|(n, ty)| {
                            named_in(ty, &mut it.uses);
                            format!("{n}: {}", crate::expr::type_name(ty))
                        })
                        .collect();
                    head = format!("{head}({})", fs.join(", "));
                }
                let own_line = l != it.line;
                let doc = doc_after(lines, l, &v.name).or_else(|| {
                    if own_line {
                        doc_above(lines, l)
                    } else {
                        None
                    }
                });
                it.parts.push(Part {
                    head,
                    notes: vec![],
                    doc,
                });
            }
        }
        let short = t.name.rsplit("::").next().unwrap_or(&t.name);
        if let Some(ms) = methods.get(&t.name).or_else(|| methods.get(short)) {
            for (sig, doc) in ms {
                if it.methods.iter().any(|m| &m.head == sig) {
                    continue;
                }
                it.methods.push(Part {
                    head: sig.clone(),
                    notes: vec![],
                    doc: doc.clone(),
                });
            }
        }
    }
    for t in &f.traits {
        add(&mut items, "trait", &t.name, t.line, Cut::Whole);
    }
    for s in &f.signals {
        let Some(at) = add(&mut items, "signal", &s.name, s.line, Cut::Header) else {
            continue;
        };
        named_in(&s.ty, &mut items[at].uses);
        if let Some(p) = &s.priority {
            items[at].facts.push(("priority".into(), p.clone()));
        }
        if let Some(k) = &s.kept {
            items[at].facts.push(("kept".into(), k.clone()));
        }
    }
    for l in &f.locks {
        if let Some(at) = add(&mut items, "lock", &l.name, l.line, Cut::Header) {
            // One taken from another member is that member's to lend.
            items[at].public = l.public && !f.borrowed.iter().any(|b| b.name == l.name);
        }
    }
    for r in &f.rubrics {
        add(&mut items, "rubric", &r.name, r.line, Cut::Whole);
    }
    for r in &f.failures {
        add(&mut items, "failures", &r.name, r.line, Cut::Whole);
    }
    for a in &f.agents {
        // Never its source: an agent's block may say where its key is.
        let Some(at) = add(&mut items, "agent", &a.name, a.line, Cut::Header) else {
            continue;
        };
        let it = &mut items[at];
        let params: Vec<String> = a
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, crate::expr::type_name(&p.ty)))
            .collect();
        it.signature = if params.is_empty() {
            format!("agent {}", it.name)
        } else {
            format!("agent {}({})", it.name, params.join(", "))
        };
        if !a.provider.is_empty() {
            it.facts.push(("provider".into(), a.provider.clone()));
        }
        let model = if !a.model.is_empty() {
            Some(a.model.clone())
        } else if let Some(m) = &a.model_ref {
            Some(m.clone())
        } else {
            a.source
                .as_ref()
                .map(|(repo, file)| format!("{repo} {file}"))
        };
        if let Some(m) = model {
            it.facts.push(("model".into(), m));
        }
        if let Some((base, _)) = &a.base {
            it.facts.push(("from".into(), base.clone()));
        }
        it.facts.extend(told(&a.metadata));
    }
    for e in f.tools.iter().chain(f.handler_sets.iter()) {
        if e.hub || e.workflows {
            continue;
        }
        let kind = if e.db {
            "db"
        } else if !e.apis.is_empty() {
            "api"
        } else {
            "tools"
        };
        let Some(at) = add(&mut items, kind, &e.name, e.line, Cut::Header) else {
            continue;
        };
        let it = &mut items[at];
        it.parts_title = "Tools";
        if e.db {
            let what = match e.apis.iter().any(crate::taint::acts) {
                true => "a database",
                false => "a database, read only",
            };
            it.facts.push(("served by".into(), what.into()));
        } else if e.builtin {
            it.facts.push(("served by".into(), "the engine".into()));
        } else if let Some(img) = &e.image {
            let what = format!("containers of `{}`", img.shown());
            it.facts.push(("served by".into(), what));
        } else if e.cli {
            it.facts
                .push(("served by".into(), "programs of this machine".into()));
        } else if e.command.is_some() {
            it.facts.push((
                "served by".into(),
                "an MCP server started by the engine".into(),
            ));
        } else if kind == "tools" {
            it.facts.push(("served by".into(), "an MCP server".into()));
        } else if e.a2a.is_some() {
            let what = "an agent that speaks Agent2Agent";
            it.facts.push(("served by".into(), what.into()));
        } else if let Some(p) = &e.proto {
            it.facts.push((
                "served by".into(),
                format!("a gRPC service, as `{}` says", p.path),
            ));
        }
        if let Some(d) = &e.document {
            it.facts.push((
                "held to".into(),
                format!("its OpenAPI document, `{}`", d.path),
            ));
        }
        it.facts.extend(told(&e.metadata));
        let mut tools: Vec<Part> = vec![];
        for t in e.apis.iter().chain(e.contracts.iter()) {
            let inputs: Vec<String> = t
                .inputs
                .iter()
                .map(|(n, ty)| {
                    named_in(ty, &mut it.uses);
                    let place = match t.sent(n) {
                        None => String::new(),
                        Some((place, called)) => format!(" as {}", place.said(called)),
                    };
                    format!("{n}: {}{place}", crate::expr::type_name(ty))
                })
                .collect();
            let mut head = format!("{}({})", t.name, inputs.join(", "));
            if let Some(o) = &t.output {
                named_in(o, &mut it.uses);
                head = format!("{head} -> {}", crate::expr::type_name(o));
            }
            let acts = crate::taint::acts(t);
            let mut notes = vec![];
            if !t.method.is_empty() {
                let whole = (t.whole.as_ref().or(t.shaped().map(|m| &m.src))).map(|b| {
                    format!(
                        " body {}",
                        b.split_whitespace().collect::<Vec<_>>().join(" ")
                    )
                });
                let whole = whole.or(t.empty.then(|| " body none".to_string()));
                let form = t.body_as().map(|how| format!(" {how}"));
                notes.push(format!(
                    "{} {}{}{}",
                    t.verb(),
                    t.path,
                    whole.unwrap_or_default(),
                    form.unwrap_or_default()
                ));
            }
            notes.push(if acts { "acts" } else { "reads" }.to_string());
            if t.untrusted {
                notes.push("untrusted".into());
            }
            if t.once {
                match &t.once_by {
                    Some(by) => notes.push(format!("once by {by}")),
                    None => notes.push("once".into()),
                }
            }
            tools.push(Part {
                head,
                notes,
                doc: (!t.describe.is_empty()).then(|| t.describe.clone()),
            });
        }
        for n in &e.names {
            if tools
                .iter()
                .any(|t| t.head.split('(').next() == Some(n.as_str()))
            {
                continue;
            }
            let mut notes = vec![];
            if let Some((acts, untrusted)) = e.short_contract(n) {
                notes.push(if acts { "acts" } else { "reads" }.to_string());
                if untrusted {
                    notes.push("untrusted".into());
                }
            }
            tools.push(Part {
                head: match n == EVERY {
                    true => "every tool its server lists".to_string(),
                    false => n.clone(),
                },
                notes,
                doc: None,
            });
        }
        tools.sort_by(|a, b| a.head.cmp(&b.head));
        it.parts = tools;
    }
    for w in &f.workflows {
        for s in &w.body.schedules {
            let Some((i, l)) = place(s.line, "") else {
                continue;
            };
            let src = &sources[i];
            items.push(Item {
                kind: "schedule",
                name: w.name.rsplit("::").next().unwrap_or(&w.name).to_string(),
                full: w.name.clone(),
                module: src.module.clone(),
                file: src.shown.clone(),
                line: l,
                public: false,
                signature: format!("schedule {}", s.src()),
                doc: None,
                facts: vec![("begins".into(), w.name.clone())],
                parts_title: "",
                parts: vec![],
                methods: vec![],
                uses: BTreeSet::new(),
            });
        }
    }
    // The roles, where `use roles { ... }` names them.
    for src in sources.iter().filter(|s| s.package.is_none()) {
        for (n, line) in src.lines.iter().enumerate() {
            let Some(rest) = line.trim().strip_prefix("use roles") else {
                continue;
            };
            let inside = rest.trim().trim_start_matches('{');
            let inside = inside.split('}').next().unwrap_or("");
            for role in inside
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|r| !r.is_empty())
            {
                if items.iter().any(|i| i.kind == "role" && i.name == role) {
                    continue;
                }
                items.push(Item {
                    kind: "role",
                    name: role.to_string(),
                    full: role.to_string(),
                    module: src.module.clone(),
                    file: src.shown.clone(),
                    line: n + 1,
                    public: false,
                    signature: format!("use roles {{ {role} }}"),
                    doc: doc_above(&src.lines, n + 1),
                    facts: vec![],
                    parts_title: "",
                    parts: vec![],
                    methods: vec![],
                    uses: BTreeSet::new(),
                });
            }
        }
    }
    // Into modules: a package's names that are not public are its own.
    let mut modules: BTreeMap<String, Module> = BTreeMap::new();
    for s in &sources {
        if s.package.is_some() && !all {
            continue;
        }
        modules.entry(s.module.clone()).or_insert_with(|| Module {
            name: s.module.clone(),
            package: s.package.clone(),
            files: BTreeSet::new(),
            items: vec![],
        });
    }
    for s in &sources {
        if let Some(m) = modules.get_mut(&s.module) {
            m.files.insert(s.shown.clone());
        }
    }
    let package_of = |module: &str| {
        sources
            .iter()
            .find(|s| s.module == module)
            .and_then(|s| s.package.clone())
    };
    for it in items {
        let package = package_of(&it.module);
        if package.is_some() && !all && !it.public {
            continue;
        }
        let m = modules.entry(it.module.clone()).or_insert_with(|| Module {
            name: it.module.clone(),
            package: package.clone(),
            files: BTreeSet::new(),
            items: vec![],
        });
        if package.is_some() {
            m.files.insert(it.file.clone());
        }
        m.items.push(it);
    }
    let mut modules: Vec<Module> = modules
        .into_values()
        .filter(|m| m.package.is_none() || !m.items.is_empty())
        .collect();
    for m in &mut modules {
        m.items.sort_by(|a, b| {
            rank(a.kind)
                .cmp(&rank(b.kind))
                .then(a.name.cmp(&b.name))
                .then(a.file.cmp(&b.file))
                .then(a.line.cmp(&b.line))
        });
    }
    let own = f.program.clone().unwrap_or_default();
    let mut says = vec![];
    if !own.name.is_empty() {
        says.push(("program".into(), own.name.clone()));
    }
    says.extend(marks_said(&own.marks));
    let folder = (root.file_name()).map(|n| n.to_string_lossy().to_string());
    let title = (own.title.or(Some(own.name).filter(|n| !n.is_empty())))
        .or(folder)
        .unwrap_or_else(|| "program".into());
    let mut packages: Vec<(String, String)> = f
        .packages_used
        .iter()
        .map(|p| (p.name.clone(), p.source.clone()))
        .collect();
    packages.sort();
    Docs {
        title,
        says,
        summary: own.summary,
        modules,
        packages,
    }
}

/// A version, tags and metadata, as they are shown.
/// `metadata: { team: "care" }`, as lines of the page.
fn told(all: &[(String, serde_json::Value)]) -> impl Iterator<Item = (String, String)> + '_ {
    let shown = |v: &serde_json::Value| v.as_str().map_or(v.to_string(), str::to_string);
    all.iter().map(move |(k, v)| (k.clone(), shown(v)))
}

fn marks_said(m: &crate::ast::Marks) -> Vec<(String, String)> {
    let mut out = vec![];
    if let Some(v) = &m.version {
        out.push(("version".to_string(), v.clone()));
    }
    if !m.tags.is_empty() {
        out.push(("tags".to_string(), m.tags.join(", ")));
    }
    out.extend(told(&m.metadata));
    out
}

fn rank(kind: &str) -> usize {
    KINDS.iter().position(|k| *k == kind).unwrap_or(KINDS.len())
}

/// The declared types a type names.
fn named_in(t: &Type, out: &mut BTreeSet<String>) {
    match t {
        // `Checked<Section>`: the type it is made from, and what it is given.
        Type::Named(n) => {
            for w in n.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')) {
                let w = w.trim_matches(':');
                if !w.is_empty() {
                    out.insert(w.to_string());
                }
            }
        }
        Type::List(i) | Type::Map(i) | Type::Optional(i) => named_in(i, out),
        Type::Tuple(ps) => ps.iter().for_each(|p| named_in(p, out)),
        _ => {}
    }
}

/// How much of a declaration its signature is.
#[derive(Clone, Copy)]
enum Cut {
    /// Up to its body: what comes before `{` or `=`.
    Header,
    /// All of it, its comments left out.
    Whole,
}

/// The declaration at `line` (from 1) as it is written, laid out by `leash
/// fmt`.
fn signature(lines: &[String], line: usize, cut: Cut) -> String {
    let mut out: Vec<String> = vec![];
    let mut depth: i64 = 0;
    let mut brace: i64 = 0;
    let mut started = false;
    let from = line.saturating_sub(1);
    'lines: for (n, raw) in lines.iter().enumerate().skip(from) {
        let code = code_part(raw);
        // A schema that stands in the program is part of its type.
        if n == from && code.contains(" from ") && code.matches("\"\"\"").count() == 1 {
            let rest = &lines[n + 1..];
            let end = rest.iter().position(|l| l.contains("\"\"\""));
            out.push(code.trim_end().to_string());
            out.extend(rest.iter().take(end.map_or(0, |e| e + 1)).cloned());
            break 'lines;
        }
        let b = code.as_bytes();
        let mut i = 0;
        let mut cut_at: Option<usize> = None;
        let mut done = false;
        while i < b.len() {
            match b[i] {
                b'"' => {
                    i += 1;
                    while i < b.len() && b[i] != b'"' {
                        if b[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'{' if depth == 0 => match cut {
                    Cut::Header => {
                        cut_at = Some(i);
                        done = true;
                        break;
                    }
                    Cut::Whole => {
                        brace += 1;
                        started = true;
                    }
                },
                b'{' => depth += 1,
                b'}' if depth == 0 && brace > 0 => {
                    brace -= 1;
                    if brace == 0 {
                        cut_at = Some(i + 1);
                        done = true;
                        break;
                    }
                }
                b'}' => depth -= 1,
                b'=' if depth == 0 && brace == 0 && matches!(cut, Cut::Header) => {
                    let prev = if i > 0 { b[i - 1] } else { b' ' };
                    let next = b.get(i + 1).copied().unwrap_or(b' ');
                    if !matches!(prev, b'=' | b'<' | b'>' | b'!') && !matches!(next, b'=' | b'>') {
                        cut_at = Some(i);
                        done = true;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let piece = match cut_at {
            Some(at) => &code[..at],
            None => code,
        };
        out.push(piece.trim_end().to_string());
        if done
            || (depth <= 0
                && brace == 0
                && (!started || matches!(cut, Cut::Header))
                && !code.trim().is_empty()
                && !continues(code))
        {
            break 'lines;
        }
        if out.len() > 200 {
            break;
        }
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let out: Vec<String> = out.into_iter().filter(|l| !l.trim().is_empty()).collect();
    // The margin the declaration stands at is not its own.
    let margin = out
        .iter()
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let text: String = out
        .iter()
        .map(|l| format!("{}\n", l.get(margin..).unwrap_or(l.trim_start())))
        .collect();
    match crate::format::format(&text) {
        Ok(laid) => laid.trim_end().to_string(),
        Err(_) => text.trim_end().to_string(),
    }
}

/// A line that leaves its declaration's header unfinished.
fn continues(code: &str) -> bool {
    let t = code.trim_end();
    t.ends_with("->") || t.ends_with(',') || t.ends_with(':') || t.ends_with('|')
}

/// The line without its comment, a `//` inside a string kept.
fn code_part(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// What the `///` lines just above a declaration say, line by line: as the
/// parser reads them, over blank lines and plain comments, up to the code
/// before. A `///` line with nothing on it parts two paragraphs.
pub(crate) fn doc_above(lines: &[String], line: usize) -> Option<String> {
    let mut out: Vec<String> = vec![];
    let mut n = line.checked_sub(1)?;
    while n > 0 {
        let l = lines.get(n - 1).map(|l| l.trim()).unwrap_or("");
        if let Some(d) = l.strip_prefix("///") {
            out.push(d.strip_prefix(' ').unwrap_or(d).trim_end().to_string());
        } else if !(l.is_empty() || l.starts_with("//") || l == "public" || l == "private") {
            break;
        }
        n -= 1;
    }
    out.reverse();
    while out.first().is_some_and(|l| l.is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

/// What is said to be on its way out, and what to use in its place: a
/// sentence of its words that begins `Deprecated:`, to the end of that
/// paragraph. An OpenAPI document that marks a call so gives a tool whose
/// words begin `Deprecated.`, and no advice.
pub(crate) fn going(doc: &str) -> Option<String> {
    if doc.trim_start().starts_with("Deprecated. ") {
        return Some(String::new());
    }
    let mut lines = doc.lines().map(str::trim);
    let first = lines.find_map(|l| {
        let mut at = l
            .match_indices("Deprecated:")
            .map(|(i, w)| (i, i + w.len()));
        let begins = |s: &str| s.is_empty() || s.ends_with(['.', '!', '?', ')']);
        at.find(|(i, _)| begins(l[..*i].trim_end()))
            .map(|(_, end)| &l[end..])
    })?;
    let rest = lines.take_while(|l| !l.is_empty());
    let all: Vec<&str> = std::iter::once(first.trim()).chain(rest).collect();
    Some(all.join(" ").trim().to_string())
}

/// A `///` after a name on its own line: `Skipped  /// nothing was sent`.
fn doc_after(lines: &[String], line: usize, name: &str) -> Option<String> {
    let l = lines.get(line.checked_sub(1)?)?;
    let at = l.find(name)?;
    let rest = &l[at..];
    let d = rest.find("///").map(|i| rest[i + 3..].trim())?;
    // Only when it is this name's, not that of a name after it.
    let between = &rest[..rest.find("///")?];
    let words = between
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty() && w.chars().next().is_some_and(char::is_uppercase))
        .count();
    (words <= 1 && !d.is_empty()).then(|| d.to_string())
}

impl Docs {
    /// The public declarations of the program's own modules that have no
    /// `///`, each as `file:line: kind name`.
    pub fn undocumented(&self) -> Vec<String> {
        let mut out = vec![];
        for m in self.modules.iter().filter(|m| m.package.is_none()) {
            for it in m.items.iter().filter(|i| i.public && i.doc.is_none()) {
                out.push(format!(
                    "{}:{}: public {} `{}` has no `///`",
                    it.file, it.line, it.kind, it.full
                ));
            }
        }
        out.sort();
        out
    }

    /// The pages, by file name, and the index's name.
    pub fn render(&self, format: Format) -> (Vec<(String, String)>, String) {
        let pages = Pages::new(self, format);
        let mut out = vec![];
        for m in &self.modules {
            out.push((pages.page_of(&m.name), pages.module(m)));
        }
        let index = format!("index.{}", format.ext());
        out.push((index.clone(), pages.index()));
        if format == Format::Html {
            out.push(("style.css".into(), STYLE.to_string()));
        }
        out.sort();
        (out, index)
    }
}

/// Writes the pages into `out`. Returns the index's path.
pub fn write(docs: &Docs, format: Format, out: &Path, fresh: bool) -> Result<PathBuf, String> {
    if fresh && out.is_dir() {
        std::fs::remove_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let (pages, index) = docs.render(format);
    for (name, text) in pages {
        let p = out.join(&name);
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(out.join(index))
}

struct Pages<'a> {
    docs: &'a Docs,
    format: Format,
    /// Each declared type by its full name: its page and anchor.
    types: BTreeMap<String, (String, String)>,
}

fn anchor(kind: &str, name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{kind}-{clean}")
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// The first sentence of a text, on one line.
fn first_sentence(doc: &str) -> String {
    let para = doc.split("\n\n").next().unwrap_or("").replace('\n', " ");
    match para.find(". ") {
        Some(i) => para[..=i].to_string(),
        None => para,
    }
}

/// The text of a heading for a module.
fn module_title(name: &str) -> String {
    if name.is_empty() {
        "the program's top".into()
    } else {
        format!("`{name}`")
    }
}

impl<'a> Pages<'a> {
    fn new(docs: &'a Docs, format: Format) -> Self {
        let mut p = Pages {
            docs,
            format,
            types: BTreeMap::new(),
        };
        let mut types = BTreeMap::new();
        for m in &docs.modules {
            for it in m.items.iter().filter(|i| matches!(i.kind, "type" | "enum")) {
                types.insert(
                    it.full.clone(),
                    (p.page_of(&m.name), anchor(it.kind, &it.name)),
                );
                // A type of the program's top is named by its name alone.
                if m.name.is_empty() {
                    types.insert(
                        it.name.clone(),
                        (p.page_of(&m.name), anchor(it.kind, &it.name)),
                    );
                }
            }
        }
        p.types = types;
        p
    }

    fn page_of(&self, module: &str) -> String {
        let base = if module.is_empty() {
            "program".to_string()
        } else {
            let b = module.replace("::", ".");
            if b == "program" || b == "index" || b == "style" {
                format!("_{b}")
            } else {
                b
            }
        };
        format!("{base}.{}", self.format.ext())
    }

    fn link_of(&self, ty: &str) -> Option<String> {
        self.types.get(ty).map(|(page, a)| format!("{page}#{a}"))
    }

    fn index(&self) -> String {
        let d = self.docs;
        let own: Vec<&Module> = d.modules.iter().filter(|m| m.package.is_none()).collect();
        let theirs: Vec<&Module> = d.modules.iter().filter(|m| m.package.is_some()).collect();
        match self.format {
            Format::Md => {
                let mut s = String::new();
                let _ = writeln!(s, "# {}\n", d.title);
                if let Some(says) = &d.summary {
                    let _ = writeln!(s, "{says}\n");
                }
                for (k, v) in &d.says {
                    let _ = writeln!(s, "- {k}: {v}");
                }
                if !d.says.is_empty() {
                    s.push('\n');
                }
                let _ = writeln!(s, "The declarations of the program, one page for each module. Written by `leash doc`.\n");
                let _ = writeln!(s, "## Modules\n");
                for m in &own {
                    self.md_module_entry(&mut s, m);
                }
                if !d.packages.is_empty() {
                    let _ = writeln!(s, "## Packages\n");
                    for (name, source) in &d.packages {
                        let _ = writeln!(s, "### `{name}`\n\nFrom `{source}`.\n");
                        for m in theirs.iter().filter(|m| m.package.as_deref() == Some(name)) {
                            self.md_module_entry(&mut s, m);
                        }
                    }
                }
                s
            }
            Format::Html => {
                let mut s = String::new();
                let _ = writeln!(s, "<h1>{}</h1>", esc(&d.title));
                if let Some(says) = &d.summary {
                    let _ = writeln!(s, "<p>{}</p>", esc(says));
                }
                if !d.says.is_empty() {
                    s.push_str("<ul>\n");
                    for (k, v) in &d.says {
                        let _ = writeln!(s, "<li>{}: {}</li>", esc(k), esc(v));
                    }
                    s.push_str("</ul>\n");
                }
                let _ = writeln!(s, "<p>The declarations of the program, one page for each module. Written by <code>leash doc</code>.</p>");
                let _ = writeln!(s, "<h2>Modules</h2>");
                for m in &own {
                    self.html_module_entry(&mut s, m);
                }
                if !d.packages.is_empty() {
                    let _ = writeln!(s, "<h2>Packages</h2>");
                    for (name, source) in &d.packages {
                        let _ = writeln!(
                            s,
                            "<h3><code>{}</code></h3>\n<p>From <code>{}</code>.</p>",
                            esc(name),
                            esc(source)
                        );
                        for m in theirs.iter().filter(|m| m.package.as_deref() == Some(name)) {
                            self.html_module_entry(&mut s, m);
                        }
                    }
                }
                html_page(&d.title, "", &s)
            }
        }
    }

    fn md_module_entry(&self, s: &mut String, m: &Module) {
        let page = self.page_of(&m.name);
        let title = if m.name.is_empty() {
            "The program's top".to_string()
        } else {
            format!("`{}`", m.name)
        };
        let _ = writeln!(s, "- [{title}]({page})");
        for it in &m.items {
            let summary = it.doc.as_deref().map(first_sentence).unwrap_or_default();
            let public = if it.public { " (public)" } else { "" };
            let dash = if summary.is_empty() {
                String::new()
            } else {
                format!(": {summary}")
            };
            let _ = writeln!(
                s,
                "  - {} [`{}`]({page}#{}){public}{dash}",
                it.kind,
                it.name,
                anchor(it.kind, &it.name)
            );
        }
        let _ = writeln!(s);
    }

    fn html_module_entry(&self, s: &mut String, m: &Module) {
        let page = self.page_of(&m.name);
        let title = if m.name.is_empty() {
            "The program's top".to_string()
        } else {
            format!("<code>{}</code>", esc(&m.name))
        };
        let _ = writeln!(s, "<h3><a href=\"{}\">{title}</a></h3>\n<ul>", esc(&page));
        for it in &m.items {
            let summary = it.doc.as_deref().map(first_sentence).unwrap_or_default();
            let public = if it.public {
                " <span class=\"public\">public</span>"
            } else {
                ""
            };
            let dash = if summary.is_empty() {
                String::new()
            } else {
                format!(": {}", esc(&summary))
            };
            let _ = writeln!(
                s,
                "<li><span class=\"kind\">{}</span> <a href=\"{}#{}\"><code>{}</code></a>{public}{dash}</li>",
                esc(it.kind),
                esc(&page),
                esc(&anchor(it.kind, &it.name)),
                esc(&it.name)
            );
        }
        let _ = writeln!(s, "</ul>");
    }

    fn module(&self, m: &Module) -> String {
        match self.format {
            Format::Md => self.md_module(m),
            Format::Html => self.html_module(m),
        }
    }

    fn md_module(&self, m: &Module) -> String {
        let mut s = String::new();
        let title = module_title(&m.name);
        let _ = writeln!(
            s,
            "# {}\n",
            if m.name.is_empty() {
                "The program's top".to_string()
            } else {
                format!("Module {title}")
            }
        );
        let _ = writeln!(s, "[Index](index.md)\n");
        if let Some(p) = &m.package {
            let _ = writeln!(s, "In the package `{p}`.\n");
        }
        let files: Vec<String> = m.files.iter().map(|f| format!("`{f}`")).collect();
        let _ = writeln!(s, "Files: {}\n", files.join(", "));
        let mut last = "";
        for it in &m.items {
            if it.kind != last {
                let _ = writeln!(s, "## {}\n", plural(it.kind));
                last = it.kind;
            }
            let _ = writeln!(s, "<a id=\"{}\"></a>", anchor(it.kind, &it.name));
            let public = if it.public { " · public" } else { "" };
            let _ = writeln!(s, "### {} `{}`{public}\n", it.kind, it.name);
            let _ = writeln!(s, "`{}:{}`\n", it.file, it.line);
            let _ = writeln!(s, "```leash\n{}\n```\n", it.signature);
            if let Some(d) = &it.doc {
                let _ = writeln!(s, "{d}\n");
            }
            for (k, v) in &it.facts {
                let _ = writeln!(s, "- {k}: `{v}`");
            }
            if !it.facts.is_empty() {
                let _ = writeln!(s);
            }
            if !it.parts.is_empty() {
                let _ = writeln!(s, "{}:\n", it.parts_title);
                for p in &it.parts {
                    let notes = if p.notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", p.notes.join(", "))
                    };
                    let doc = p
                        .doc
                        .as_deref()
                        .map(|d| format!(": {}", d.replace('\n', " ")))
                        .unwrap_or_default();
                    let _ = writeln!(s, "- `{}`{notes}{doc}", p.head);
                }
                let _ = writeln!(s);
            }
            if !it.methods.is_empty() {
                let _ = writeln!(s, "Methods:\n");
                for p in &it.methods {
                    let doc = p
                        .doc
                        .as_deref()
                        .map(|d| format!(": {}", d.replace('\n', " ")))
                        .unwrap_or_default();
                    let _ = writeln!(s, "- `{}`{doc}", p.head);
                }
                let _ = writeln!(s);
            }
            let links: Vec<String> = it
                .uses
                .iter()
                .filter_map(|t| self.link_of(t).map(|l| format!("[`{t}`]({l})")))
                .collect();
            if !links.is_empty() {
                let _ = writeln!(s, "Types: {}\n", links.join(", "));
            }
        }
        s
    }

    fn html_module(&self, m: &Module) -> String {
        let mut s = String::new();
        let title = if m.name.is_empty() {
            "The program's top".to_string()
        } else {
            format!("Module {}", m.name)
        };
        let _ = writeln!(s, "<h1>{}</h1>", esc(&title));
        if let Some(p) = &m.package {
            let _ = writeln!(s, "<p>In the package <code>{}</code>.</p>", esc(p));
        }
        let files: Vec<String> = m
            .files
            .iter()
            .map(|f| format!("<code>{}</code>", esc(f)))
            .collect();
        let _ = writeln!(s, "<p>Files: {}</p>", files.join(", "));
        let mut last = "";
        for it in &m.items {
            if it.kind != last {
                let _ = writeln!(s, "<h2>{}</h2>", esc(&plural(it.kind)));
                last = it.kind;
            }
            let public = if it.public {
                " <span class=\"public\">public</span>"
            } else {
                ""
            };
            let _ = writeln!(s, "<section id=\"{}\">", esc(&anchor(it.kind, &it.name)));
            let _ = writeln!(
                s,
                "<h3><span class=\"kind\">{}</span> <code>{}</code>{public}</h3>",
                esc(it.kind),
                esc(&it.name)
            );
            let _ = writeln!(s, "<p class=\"where\">{}:{}</p>", esc(&it.file), it.line);
            let _ = writeln!(s, "<pre>{}</pre>", self.linked(&it.signature, &it.uses));
            if let Some(d) = &it.doc {
                for para in d.split("\n\n") {
                    let _ = writeln!(s, "<p>{}</p>", esc(para));
                }
            }
            if !it.facts.is_empty() {
                let _ = writeln!(s, "<dl>");
                for (k, v) in &it.facts {
                    let _ = writeln!(s, "<dt>{}</dt><dd><code>{}</code></dd>", esc(k), esc(v));
                }
                let _ = writeln!(s, "</dl>");
            }
            if !it.parts.is_empty() {
                let _ = writeln!(s, "<h4>{}</h4>\n<ul>", esc(it.parts_title));
                for p in &it.parts {
                    let notes = if p.notes.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " <span class=\"notes\">({})</span>",
                            esc(&p.notes.join(", "))
                        )
                    };
                    let doc = p
                        .doc
                        .as_deref()
                        .map(|d| format!(": {}", esc(&d.replace('\n', " "))))
                        .unwrap_or_default();
                    let _ = writeln!(
                        s,
                        "<li><code>{}</code>{notes}{doc}</li>",
                        self.linked(&p.head, &it.uses)
                    );
                }
                let _ = writeln!(s, "</ul>");
            }
            if !it.methods.is_empty() {
                let _ = writeln!(s, "<h4>Methods</h4>\n<ul>");
                for p in &it.methods {
                    let doc = p
                        .doc
                        .as_deref()
                        .map(|d| format!(": {}", esc(&d.replace('\n', " "))))
                        .unwrap_or_default();
                    let _ = writeln!(
                        s,
                        "<li><code>{}</code>{doc}</li>",
                        self.linked(&p.head, &it.uses)
                    );
                }
                let _ = writeln!(s, "</ul>");
            }
            let _ = writeln!(s, "</section>");
        }
        html_page(&title, "<a href=\"index.html\">Index</a>", &s)
    }

    /// Code, escaped, with each type it names linked to where it is declared.
    fn linked(&self, code: &str, uses: &BTreeSet<String>) -> String {
        let mut out = String::new();
        let mut word = String::new();
        let flush = |word: &mut String, out: &mut String| {
            if word.is_empty() {
                return;
            }
            let hit = uses
                .iter()
                .find(|u| *u == word || u.rsplit("::").next() == Some(word.as_str()));
            match hit.and_then(|u| self.link_of(u)) {
                Some(l) => {
                    let _ = write!(out, "<a href=\"{}\">{}</a>", esc(&l), esc(word));
                }
                None => out.push_str(&esc(word)),
            }
            word.clear();
        };
        let mut in_str = false;
        for c in code.chars() {
            if c == '"' {
                flush(&mut word, &mut out);
                in_str = !in_str;
                out.push_str("&quot;");
                continue;
            }
            if !in_str && (c.is_alphanumeric() || c == '_' || c == ':') {
                word.push(c);
            } else {
                flush(&mut word, &mut out);
                out.push_str(&esc(&c.to_string()));
            }
        }
        flush(&mut word, &mut out);
        out
    }
}

fn plural(kind: &str) -> String {
    match kind {
        "workflow" => "Workflows",
        "task" => "Tasks",
        "fn" => "Functions",
        "rule" => "Rules",
        "type" => "Types",
        "enum" => "Enums",
        "trait" => "Traits",
        "signal" => "Signals",
        "lock" => "Locks",
        "rubric" => "Rubrics",
        "failures" => "What is done about failures",
        "agent" => "Agents",
        "tools" => "Tool sets",
        "api" => "API tools",
        "db" => "Databases",
        "schedule" => "Schedules",
        "role" => "Roles",
        other => other,
    }
    .to_string()
}

fn html_page(title: &str, nav: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n<nav>{nav}</nav>\n<main>\n{body}</main>\n</body>\n</html>\n",
        esc(title)
    )
}

const STYLE: &str = "body { font-family: system-ui, sans-serif; line-height: 1.5; margin: 0; color: #1b1b1b; background: #fff; }
nav { padding: .6em 2em; border-bottom: 1px solid #ddd; background: #f6f6f4; }
main { max-width: 52em; margin: 0 auto; padding: 1em 2em 4em; }
h1 { font-size: 1.7em; }
h2 { margin-top: 2em; border-bottom: 1px solid #ddd; }
h3 { margin-bottom: .2em; }
section { margin: 1.6em 0; }
pre { background: #f4f4f0; padding: .8em 1em; overflow-x: auto; border-radius: 4px; }
code, pre { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: .92em; }
a { color: #1d4f91; }
.kind { color: #6b6b6b; font-weight: normal; font-size: .85em; }
.public { background: #e3efe3; color: #255f25; border-radius: 3px; padding: 0 .4em; font-size: .75em; font-weight: normal; vertical-align: middle; }
.where { color: #6b6b6b; font-size: .85em; margin: 0; font-family: ui-monospace, monospace; }
.notes { color: #6b6b6b; }
dl { display: grid; grid-template-columns: max-content auto; gap: .2em 1em; }
dt { color: #6b6b6b; }
dd { margin: 0; }
@media (prefers-color-scheme: dark) {
  body { background: #161616; color: #e6e6e6; }
  nav { background: #1f1f1f; border-color: #333; }
  pre { background: #222; }
  h2 { border-color: #333; }
  a { color: #8ab4f8; }
  .public { background: #213a21; color: #b5e0b5; }
}
";
