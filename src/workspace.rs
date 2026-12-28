//! A workspace: several programs, each an employee, in one organization.
//!
//! The root holds `workspace.leash`, which lists the members: folders that
//! each hold a program of their own (a `main.leash`), run alone exactly as
//! any program is. What a member lets the others see is what it marks
//! `public` (a signal, a type); what it takes from another is a line
//! `use finance { invoice_paid }`. Nothing else passes between members:
//! no member starts another's workflow, reads its notes, or sends it a
//! message. A signal is the only thing, it is typed, and it is on record.
//!
//! This module reads the workspace file, brings what a member `use`s into the
//! member (so that each member compiles on its own, the same declaration on
//! both sides of a signal), and checks what no single member can: that every
//! signal a member listens to is said by someone, that a signal is declared
//! once, and that the signals between members do not make a ring.

use crate::ast::{
    self, Borrowed, Expr, File, FnDecl, ImplDecl, LockDecl, RubricDecl, RuleDecl, SignalDecl, Step,
    TraitDecl, Type, TypeDecl, WorkspaceDecl,
};
use crate::real::shown;
use crate::real::Real as _;
use crate::{Program, FILE_SPAN};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The file at the root of a workspace.
pub const FILE: &str = "workspace.leash";
/// Where a kept version of a member holds the members it `use`s, so that it
/// reads as it did without the workspace around it.
pub const VENDOR: &str = ".members";
/// In a kept version's `.members/`: the member the version is, when one of
/// the members it uses uses it back.
const VENDOR_SELF: &str = ".member";

/// The words `use` already gives a meaning to: no member is called one.
const TAKEN: [&str; 3] = ["roles", "context", "tools"];

/// The workspace file a path names: a folder that holds one, or the file.
pub fn root_file(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if p.is_dir() {
        let f = p.join(FILE);
        f.is_file().then_some(f)
    } else if p.file_name().is_some_and(|n| n == FILE) && p.is_file() {
        Some(p.to_path_buf())
    } else {
        None
    }
}

pub fn is_workspace(path: &str) -> bool {
    root_file(path).is_some()
}

/// A member as the workspace file lists it.
#[derive(Debug, Clone)]
pub struct MemberRef {
    pub name: String,
    pub written: String,
    pub dir: PathBuf,
    pub line: usize,
}

/// The workspace file, read: what it says, and where each member is.
#[derive(Debug, Clone)]
pub struct Layout {
    pub decl: WorkspaceDecl,
    pub file: PathBuf,
    pub dir: PathBuf,
    pub members: Vec<MemberRef>,
    /// What is wrong with the file itself, each as `file:line: ...`.
    pub problems: Vec<String>,
}

impl Layout {
    pub fn at(&self, line: usize) -> String {
        format!("{}:{line}", shown(&self.file))
    }
}

/// Reads the workspace file. A file that cannot be read at all is an error;
/// what is wrong with the members it lists is in `problems`.
pub fn read_layout(file: &Path) -> Result<Layout, Vec<String>> {
    let text = crate::read_source(file).map_err(|e| vec![format!("{}: {e}", shown(file))])?;
    let decl = crate::parser::parse_workspace(&text).map_err(|e| {
        vec![
            match e.strip_prefix("line ").and_then(|r| r.split_once(':')) {
                Some((n, rest)) => format!("{}:{n}:{rest}", shown(file)),
                None => format!("{}: {e}", shown(file)),
            },
        ]
    })?;
    let dir = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut layout = Layout {
        decl: decl.clone(),
        file: file.to_path_buf(),
        dir: dir.clone(),
        members: vec![],
        problems: vec![],
    };
    if decl.members.is_empty() {
        layout.problems.push(format!(
            "{}: workspace `{}` lists no member: `members: [\"employees/care\"]`",
            layout.at(decl.line),
            decl.name
        ));
    }
    for (written, line) in &decl.members {
        let at = layout.at(*line);
        let trimmed = written.trim_end_matches('/');
        let name = trimmed
            .rsplit('/')
            .find(|c| !c.is_empty() && *c != ".")
            .unwrap_or("")
            .to_string();
        if name.is_empty() || name == ".." {
            layout.problems.push(format!(
                "{at}: member \"{written}\" is not the folder of a program"
            ));
            continue;
        }
        if TAKEN.contains(&name.as_str()) {
            layout.problems.push(format!(
                "{at}: a member cannot be called `{name}`: `use {name} {{ ... }}` already means something else"
            ));
            continue;
        }
        let member_dir = dir.join(trimmed);
        if let Some(other) = layout.members.iter().find(|m| m.name == name) {
            layout.problems.push(format!(
                "{at}: two members are called `{name}`: \"{}\" ({}) and \"{written}\": a member is named by the last folder of its path, and a name says one thing",
                other.written,
                layout.at(other.line)
            ));
            continue;
        }
        if !member_dir.join("main.leash").is_file() {
            layout.problems.push(format!(
                "{at}: member `{name}`: there is no program at \"{written}\" (no {}/main.leash)",
                shown(&member_dir)
            ));
        }
        layout.members.push(MemberRef {
            name,
            written: written.clone(),
            dir: member_dir,
            line: *line,
        });
    }
    Ok(layout)
}

/// The workspace around a folder, when one lists it as a member, and the
/// name it goes by there. A workspace file that cannot be read is said: it is
/// most likely the one this folder belongs to.
fn around(root: &Path) -> Result<Option<(Layout, String)>, String> {
    let mut at = root.parent();
    while let Some(dir) = at {
        let f = dir.join(FILE);
        if f.is_file() {
            let layout = read_layout(&f).map_err(|e| e.join("; "))?;
            let me = layout
                .members
                .iter()
                .find(|m| m.dir.real().ok().as_deref() == Some(root))
                .map(|m| m.name.clone());
            if let Some(me) = me {
                return Ok(Some((layout, me)));
            }
        }
        at = dir.parent();
    }
    Ok(None)
}

/// The workspace a program folder is a member of, and the name it goes by
/// there: what a member served alone needs to know to talk to the others.
pub fn membership(path: &str) -> Result<Option<(String, String)>, String> {
    let root = Path::new(path).real().map_err(|e| format!("{path}: {e}"))?;
    Ok(around(&root)?.map(|(layout, me)| (layout.decl.name, me)))
}

/// Where the members a program may `use` are.
struct Where {
    /// Which workspace: its file, or a kept version's folder of members.
    key: PathBuf,
    workspace: String,
    me: Option<String>,
    dirs: BTreeMap<String, PathBuf>,
}

fn locate_members(root: &Path) -> Result<Option<Where>, String> {
    // A kept version carries the members it used: it reads as it did.
    let vendored = root.join(VENDOR);
    if vendored.is_dir() {
        let mut dirs = BTreeMap::new();
        for e in std::fs::read_dir(&vendored)
            .map_err(|e| format!("{}: {e}", vendored.display()))?
            .flatten()
        {
            if e.path().join("main.leash").is_file() {
                dirs.insert(e.file_name().to_string_lossy().to_string(), e.path());
            }
        }
        // The member the version is, when the members it uses use it back:
        // its files are the version's own.
        let me = std::fs::read_to_string(vendored.join(VENDOR_SELF))
            .ok()
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());
        if let Some(m) = &me {
            dirs.insert(m.clone(), root.to_path_buf());
        }
        return Ok(Some(Where {
            key: canonical(&vendored),
            workspace: "the workspace".into(),
            me,
            dirs,
        }));
    }
    let Some((layout, me)) = around(root)? else {
        return Ok(None);
    };
    Ok(Some(Where {
        key: canonical(&layout.file),
        workspace: layout.decl.name.clone(),
        me: Some(me),
        dirs: layout
            .members
            .iter()
            .map(|m| (m.name.clone(), m.dir.clone()))
            .collect(),
    }))
}

#[derive(Clone)]
enum Item {
    Type(TypeDecl),
    Signal(SignalDecl),
    Rubric(RubricDecl),
    Fn(FnDecl),
    Rule(RuleDecl),
    Trait(TraitDecl),
    Lock(LockDecl),
    /// An `impl` of the member, with the methods it writes. It is no name:
    /// it goes where its type goes.
    Impl(ImplDecl, Vec<FnDecl>),
}

impl Item {
    fn refs(&self) -> Vec<String> {
        let mut out = vec![];
        match self {
            Item::Type(t) => {
                // What it must hold to comes with it.
                out.extend(t.guards.iter().map(|g| g.rule.clone()));
                t.fields.iter().for_each(|(_, ty)| walk(ty, &mut out));
                for v in &t.variants {
                    v.fields.iter().for_each(|(_, ty)| walk(ty, &mut out));
                }
            }
            Item::Signal(s) => walk(&s.ty, &mut out),
            Item::Rubric(_) => {}
            Item::Lock(l) => l.params.iter().for_each(|(_, ty)| walk(ty, &mut out)),
            Item::Fn(d) => fn_refs(d, &mut out),
            Item::Rule(r) => {
                r.params.iter().for_each(|p| walk(&p.ty, &mut out));
                each_name(&r.body, &mut out);
            }
            Item::Trait(t) => t.methods.iter().for_each(|d| fn_refs(d, &mut out)),
            Item::Impl(i, methods) => {
                walk(&i.target, &mut out);
                out.extend(i.by_trait.clone());
                methods.iter().for_each(|d| fn_refs(d, &mut out));
                out.retain(|n| !i.generics.iter().any(|g| g.name == *n));
            }
        }
        out
    }

    /// The names of the methods its code calls (`x.label()`, `x.label`),
    /// whatever they are called on: which value has which type is the
    /// checker's to say, and a method of the name on another type that comes
    /// for nothing is never called (`ast::Scoping`).
    fn calls(&self) -> Vec<String> {
        let mut out = vec![];
        match self {
            Item::Fn(d) => fn_calls(d, &mut out),
            Item::Trait(t) => t.methods.iter().for_each(|d| fn_calls(d, &mut out)),
            Item::Impl(_, methods) => methods.iter().for_each(|d| fn_calls(d, &mut out)),
            Item::Rule(r) => each_call(&r.body, &mut out),
            Item::Type(_) | Item::Signal(_) | Item::Rubric(_) | Item::Lock(_) => {}
        }
        out.sort();
        out.dedup();
        out
    }
}

fn walk(t: &Type, out: &mut Vec<String>) {
    match t {
        Type::Named(n) if !n.is_empty() => out.push(n.clone()),
        Type::List(i) | Type::Map(i) | Type::Optional(i) => walk(i, out),
        Type::Tuple(ts) => ts.iter().for_each(|t| walk(t, out)),
        _ => {}
    }
}

/// What an `fn` or a method names: the types it takes and gives, the traits
/// it asks of the types it takes, and what its body and the defaults of its
/// inputs call and build.
fn fn_refs(d: &FnDecl, out: &mut Vec<String>) {
    let mut mine = vec![];
    d.params.iter().for_each(|p| walk(&p.ty, &mut mine));
    walk(&d.out, &mut mine);
    for e in d.params.iter().filter_map(|p| p.default.as_ref()) {
        each_name(e, &mut mine);
    }
    each_name(&d.body.value, &mut mine);
    for (_, e) in &d.body.lets {
        each_name(e, &mut mine);
    }
    mine.retain(|n| !d.generics.iter().any(|g| g.name == *n));
    mine.extend(d.generics.iter().flat_map(|g| g.bounds.iter().cloned()));
    out.extend(mine);
}

/// The methods an `fn` or a method calls, in its body and in the defaults of
/// its inputs, as `Item::calls` gives them.
fn fn_calls(d: &FnDecl, out: &mut Vec<String>) {
    for e in d.params.iter().filter_map(|p| p.default.as_ref()) {
        each_call(e, out);
    }
    for (_, e) in &d.body.lets {
        each_call(e, out);
    }
    each_call(&d.body.value, out);
}

/// A member read as its own files say it, with its `use`s not yet brought in.
struct Raw {
    file: std::rc::Rc<File>,
    /// The files it was read from, as `merge_with` names them, the entry
    /// first: to point at a line of another member.
    files: std::rc::Rc<Vec<String>>,
}

/// A member as read: its program and its files.
type Read = (std::rc::Rc<File>, std::rc::Rc<Vec<String>>);

/// What one reading of a workspace keeps of its members, from the first
/// program it reads to the last: each member's files as they say it, and
/// what each takes from the others. Without it, each member that takes from
/// another read that member again and worked out again what it takes, so
/// that a workspace of n members was read about n² times.
#[derive(Default)]
struct Session {
    /// How many readings are open: the outermost one forgets it all.
    depth: usize,
    /// By a member's folder.
    raw: HashMap<PathBuf, Result<Read, String>>,
    /// By the workspace (its file, or a kept version's folder) and the member.
    gathered: HashMap<(PathBuf, String), std::rc::Rc<Gathered>>,
}

thread_local! {
    static SESSION: std::cell::RefCell<Session> = std::cell::RefCell::new(Session::default());
}

/// While a workspace, or a program in one, is read: what is read of its
/// members is kept until the outermost reading is done.
pub(crate) struct Sitting;

impl Sitting {
    pub(crate) fn new() -> Self {
        SESSION.with(|s| s.borrow_mut().depth += 1);
        Sitting
    }
}

impl Drop for Sitting {
    fn drop(&mut self) {
        SESSION.with(|s| {
            let mut s = s.borrow_mut();
            s.depth -= 1;
            if s.depth == 0 {
                *s = Session::default();
            }
        });
    }
}

fn canonical(dir: &Path) -> PathBuf {
    dir.real().unwrap_or(dir.to_path_buf())
}

struct Reader<'a> {
    at: &'a Where,
    cache: HashMap<String, Result<Raw, String>>,
    /// The members of the rings being worked out, each with what the last
    /// round found it takes (none before the first round).
    ring: HashMap<String, Option<std::rc::Rc<Gathered>>>,
    /// The members each member uses, through the members it uses.
    reach: HashMap<String, std::rc::Rc<HashSet<String>>>,
    /// What each member was found to take, here and in the session.
    done: HashMap<String, std::rc::Rc<Gathered>>,
    /// The `impl`s the code of each member may call (`Reader::callable`).
    callable: HashMap<String, std::rc::Rc<Vec<Callable>>>,
}

/// An `impl` the code of a member may call: by the member that writes it and
/// its place there, with the names of the methods it gives and the trait it
/// answers to.
type Callable = (String, usize, Vec<String>, Option<String>);

/// What a program takes from the other members.
#[derive(Default, Clone)]
struct Gathered {
    /// name -> (member that declares it, the declaration, the line of the `use`)
    taken: BTreeMap<String, (String, Item, usize)>,
    /// (member that writes it, its place among its `impl`s) -> (the impl, its
    /// methods, the line of the `use`)
    impls: BTreeMap<(String, usize), (ImplDecl, Vec<FnDecl>, usize)>,
    /// `Page<Order>`, as the member that wrote it gave it its types.
    applied: ast::Applied,
    errs: Vec<String>,
    /// The candidates left out (see `gather`).
    left: Vec<ast::LeftOut>,
    /// Which method each member's code reaches (see `scoping`).
    scoping: ast::Scoping,
}

impl Gathered {
    /// Whether two findings take the same names from the same members, and
    /// the same `impl`s.
    fn same(&self, other: &Gathered) -> bool {
        self.taken.len() == other.taken.len()
            && self
                .taken
                .iter()
                .zip(&other.taken)
                .all(|((a, (x, _, _)), (b, (y, _, _)))| a == b && x == y)
            && self.impls.keys().eq(other.impls.keys())
    }
}

/// How many times a ring of members is worked out again at most. Each round
/// takes more or stops, and what a ring can take is finite; this bounds a
/// mistake in that reasoning, not a real workspace, and reaching it is an
/// error rather than an answer.
const RING_ROUNDS: usize = 64;

impl<'a> Reader<'a> {
    fn new(at: &'a Where) -> Self {
        Reader {
            at,
            cache: HashMap::new(),
            ring: HashMap::new(),
            reach: HashMap::new(),
            done: HashMap::new(),
            callable: HashMap::new(),
        }
    }

    fn raw(&mut self, member: &str) -> Result<&Raw, String> {
        if !self.cache.contains_key(member) {
            let loaded = match self.at.dirs.get(member) {
                None => Err(format!("no member `{member}`")),
                Some(dir) => {
                    let dir = canonical(dir);
                    let kept = SESSION.with(|s| s.borrow().raw.get(&dir).cloned());
                    let read = kept.unwrap_or_else(|| {
                        let read = crate::aside(|| {
                            crate::merge_with(&dir.to_string_lossy(), false, false)
                        })
                        .map(|m| (std::rc::Rc::new(m.file), std::rc::Rc::new(m.files)))
                        .map_err(|errs| errs.first().cloned().unwrap_or_default());
                        SESSION.with(|s| {
                            let mut s = s.borrow_mut();
                            if s.depth > 0 {
                                s.raw.insert(dir, read.clone());
                            }
                        });
                        read
                    });
                    read.map(|(file, files)| Raw { file, files })
                        .map_err(|e| format!("member `{member}` cannot be read: {e}"))
                }
            };
            self.cache.insert(member.to_string(), loaded);
        }
        self.cache[member].as_ref().map_err(Clone::clone)
    }

    /// The members `member` uses, and those they use, and so on.
    fn reach(&mut self, member: &str) -> std::rc::Rc<HashSet<String>> {
        if let Some(r) = self.reach.get(member) {
            return r.clone();
        }
        let mut seen = HashSet::new();
        let mut todo = vec![member.to_string()];
        while let Some(m) = todo.pop() {
            let uses: Vec<String> = match self.raw(&m) {
                Ok(raw) => raw.file.uses.iter().map(|u| u.member.clone()).collect(),
                Err(_) => continue,
            };
            for u in uses {
                if self.at.dirs.contains_key(&u) && seen.insert(u.clone()) {
                    todo.push(u);
                }
            }
        }
        let r = std::rc::Rc::new(seen);
        self.reach.insert(member.to_string(), r.clone());
        r
    }

    /// What `member` takes from the others. While its ring is being worked
    /// out, what the ring's last round found, if there was one.
    fn gathered(&mut self, member: &str) -> Option<std::rc::Rc<Gathered>> {
        let key = (self.at.key.clone(), member.to_string());
        if let Some(g) = self.done.get(member) {
            return Some(g.clone());
        }
        if let Some(g) = SESSION.with(|s| s.borrow().gathered.get(&key).cloned()) {
            return Some(g);
        }
        if let Some(p) = self.ring.get(member) {
            return p.clone();
        }
        let file = self.raw(member).ok()?.file.clone();
        if !self.reach(member).contains(member) {
            // No ring through it: what it uses is worked out first.
            let g = std::rc::Rc::new(gather(self, Some(member), false, &file));
            self.keep(member, g.clone());
            return Some(g);
        }
        // A ring of members that use each other: every member of it worked
        // out again, each round from what the round before found of all of
        // them, until a round finds of each what the one before did. What
        // each takes then does not depend on which member was read first.
        let mut ring: Vec<String> = self.reach(member).iter().cloned().collect();
        ring.retain(|m| self.reach(m).contains(member));
        ring.sort();
        let files: Vec<(String, std::rc::Rc<File>)> = ring
            .iter()
            .filter_map(|m| self.raw(m).ok().map(|r| (m.clone(), r.file.clone())))
            .collect();
        for (m, _) in &files {
            self.ring.insert(m.clone(), None);
        }
        let mut rounds = 0;
        let mut found = loop {
            rounds += 1;
            let now: Vec<(String, Gathered)> = files
                .iter()
                .map(|(m, f)| (m.clone(), gather(self, Some(m), false, f)))
                .collect();
            let settled = now
                .iter()
                .all(|(m, g)| matches!(self.ring.get(m), Some(Some(p)) if p.same(g)));
            if settled {
                break now;
            }
            if rounds >= RING_ROUNDS {
                let names: Vec<&str> = files.iter().map(|(m, _)| m.as_str()).collect();
                let mut now = now;
                for ((_, g), (_, f)) in now.iter_mut().zip(&files) {
                    g.errs.push(format!(
                        "line {}: the members {} use each other, and what they take from each other did not settle in {RING_ROUNDS} rounds: write what each takes without the ring, or report this as a fault of Leash",
                        f.uses.first().map_or(1, |u| u.line),
                        names.join(", ")
                    ));
                }
                break now;
            }
            for (m, g) in now {
                self.ring.insert(m, Some(std::rc::Rc::new(g)));
            }
            // What the members have changed with the round.
            self.callable.clear();
        };
        for (m, _) in &files {
            self.ring.remove(m);
        }
        self.callable.clear();
        let mut out = None;
        for (m, g) in found.drain(..) {
            let g = std::rc::Rc::new(g);
            if m == member {
                out = Some(g.clone());
            }
            self.keep(&m, g);
        }
        out
    }

    fn keep(&mut self, member: &str, g: std::rc::Rc<Gathered>) {
        self.done.insert(member.to_string(), g.clone());
        SESSION.with(|s| {
            let mut s = s.borrow_mut();
            if s.depth > 0 {
                s.gathered
                    .insert((self.at.key.clone(), member.to_string()), g);
            }
        });
    }

    /// The `impl`s `member` has: its own, and those that came to it with
    /// what it takes. Each by the member that writes it and its place there.
    fn impls_of(&mut self, member: &str) -> Vec<(String, usize, ImplDecl)> {
        let mut out: Vec<(String, usize, ImplDecl)> = match self.raw(member) {
            Ok(raw) => raw
                .file
                .impls
                .iter()
                .enumerate()
                .map(|(k, i)| (member.to_string(), k, i.clone()))
                .collect(),
            Err(_) => return vec![],
        };
        if let Some(g) = self.gathered(member) {
            out.extend(
                g.impls
                    .iter()
                    .map(|((o, k), (i, _, _))| (o.clone(), *k, i.clone())),
            );
        }
        out
    }

    /// The traits `member` has: its own, and those it takes.
    fn traits_of(&mut self, member: &str) -> Vec<TraitDecl> {
        let mut out: Vec<TraitDecl> = match self.raw(member) {
            Ok(raw) => raw.file.traits.clone(),
            Err(_) => return vec![],
        };
        if let Some(g) = self.gathered(member) {
            out.extend(g.taken.values().filter_map(|(_, it, _)| match it {
                Item::Trait(t) => Some(t.clone()),
                _ => None,
            }));
        }
        out
    }

    /// The `impl`s the code of `member` may call, as its own program has
    /// them: those it writes, and those that come with a type or a trait,
    /// written by the member that declares it. Not those that came to it
    /// only with the code of another member: that code calls them, and it
    /// crosses with them on its own.
    fn callable(&mut self, member: &str) -> std::rc::Rc<Vec<Callable>> {
        if let Some(c) = self.callable.get(member) {
            return c.clone();
        }
        let traits = self.traits_of(member);
        let traits: Vec<&TraitDecl> = traits.iter().collect();
        let mut out = vec![];
        for (o, k, i) in self.impls_of(member) {
            if o == member || self.attached(&o, &i) {
                let names = gives(&i, &traits);
                out.push((o, k, names, i.by_trait.clone()));
            }
        }
        let out = std::rc::Rc::new(out);
        self.callable.insert(member.to_string(), out.clone());
        out
    }

    /// Whether `owner` declares the type or the trait of its `impl`: then
    /// the `impl` comes wherever that type or that trait does, and any code
    /// that has it calls its methods.
    fn attached(&mut self, owner: &str, i: &ImplDecl) -> bool {
        let Ok(raw) = self.raw(owner) else {
            return false;
        };
        raw.file.types.iter().any(|t| t.name == i.of)
            || i.by_trait
                .as_ref()
                .is_some_and(|b| raw.file.traits.iter().any(|t| &t.name == b))
    }

    /// Where a line of `member` is, as its file under the workspace's folder
    /// and the line (`a/main.leash:4`): to point at what another member
    /// wrote from an error said in this program.
    fn place(&mut self, member: &str, line: usize) -> String {
        let root = self.at.key.parent().map(canonical);
        let Ok(raw) = self.raw(member) else {
            return String::new();
        };
        let Some(file) = raw.files.get(line / crate::FILE_SPAN) else {
            return String::new();
        };
        let path = canonical(Path::new(file));
        let from = root.as_deref().and_then(|r| path.strip_prefix(r).ok());
        format!(
            "{}:{}",
            shown(from.unwrap_or(&path)),
            line % crate::FILE_SPAN
        )
    }

    /// The member that declares the type an `impl` of `member` is for, as
    /// `member` sees it.
    fn home_of_type(&mut self, member: &str, of: &str) -> Option<String> {
        self.item(member, of, &mut HashSet::new())
            .ok()
            .flatten()
            .map(|(o, _)| o)
    }

    /// The declaration of this name as `member` sees it: its own, or the
    /// one it takes from another member. Gives the member that declares it.
    fn item(
        &mut self,
        member: &str,
        name: &str,
        seen: &mut HashSet<(String, String)>,
    ) -> Result<Option<(String, Item)>, String> {
        if !seen.insert((member.to_string(), name.to_string())) {
            return Ok(None);
        }
        // A member that is not one: its own program says so, where it says it.
        if !self.at.dirs.contains_key(member) {
            return Ok(None);
        }
        let raw = self.raw(member)?;
        if let Some(t) = raw.file.types.iter().find(|t| t.name == name) {
            return Ok(Some((member.to_string(), Item::Type(t.clone()))));
        }
        if let Some(s) = raw.file.signals.iter().find(|s| s.name == name) {
            return Ok(Some((member.to_string(), Item::Signal(s.clone()))));
        }
        if let Some(r) = raw.file.rubrics.iter().find(|r| r.name == name) {
            return Ok(Some((member.to_string(), Item::Rubric(r.clone()))));
        }
        if let Some(d) = raw
            .file
            .fns
            .iter()
            .find(|d| d.name == name && d.method.is_none())
        {
            return Ok(Some((member.to_string(), Item::Fn(d.clone()))));
        }
        if let Some(r) = raw.file.rules.iter().find(|r| r.name == name) {
            return Ok(Some((member.to_string(), Item::Rule(r.clone()))));
        }
        if let Some(t) = raw.file.traits.iter().find(|t| t.name == name) {
            return Ok(Some((member.to_string(), Item::Trait(t.clone()))));
        }
        if let Some(place) = raw.file.locks.iter().position(|l| l.name == name) {
            let mut l = raw.file.locks[place].clone();
            // What it guards there is that member's own.
            l.guards.clear();
            l.of = Some(ast::LockOf {
                member: member.to_string(),
                place,
            });
            return Ok(Some((member.to_string(), Item::Lock(l))));
        }
        // Taken: from the member its `use`s brought it from, not the first
        // of them that happens to declare a name of the same spelling.
        let naming: Vec<String> = raw
            .file
            .uses
            .iter()
            .filter(|u| u.names.iter().any(|n| n == name))
            .map(|u| u.member.clone())
            .collect();
        if let Some(g) = self.gathered(member) {
            return Ok(g.taken.get(name).map(|(o, i, _)| (o.clone(), i.clone())));
        }
        // The first round of a ring: only what its `use`s name; what comes
        // with that is found in the rounds after.
        for u in naming {
            if let Some(found) = self.item(&u, name, seen)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
}

/// The names of the methods an `impl` gives its type: those it writes, and
/// those its trait writes out that it leaves to the trait.
fn gives(decl: &ImplDecl, traits: &[&TraitDecl]) -> Vec<String> {
    let mut out = decl.methods.clone();
    if let Some(t) = decl
        .by_trait
        .as_ref()
        .and_then(|b| traits.iter().find(|t| &t.name == b))
    {
        out.extend(
            t.methods
                .iter()
                .filter(|m| !t.required.contains(&m.name) && !decl.methods.contains(&m.name))
                .map(|m| m.name.clone()),
        );
    }
    out
}

/// What `use` brings in: the names a program takes from other members, each
/// as that member declares it, with what it is made of and calls, and each
/// type with the `impl`s its member writes for it. Puts them among the
/// program's own declarations and says, in `file.borrowed`, where each came
/// from. Answers the text that stands for them in the program's plan, or
/// what is wrong, each as `line N: ...`.
///
/// `whole`: `file` is the member's program as its folder holds it (its
/// `main.leash` and every file below), which is what the other members read
/// of it; a file of the folder read alone is not, and takes what it says.
pub(crate) fn bring_in(
    file: &mut File,
    root: &Path,
    whole: bool,
) -> Result<Vec<String>, Vec<String>> {
    let at = match locate_members(root) {
        Ok(Some(at)) => at,
        found => {
            let why = match found {
                Err(e) => format!("the workspace file above it cannot be read ({e})"),
                _ => format!("no `{FILE}` above it lists this folder as a member"),
            };
            return Err(file
                .uses
                .iter()
                .map(|u| {
                    format!(
                        "line {}: `use {} {{ ... }}`: this program is not in a workspace: {why}",
                        u.line, u.member
                    )
                })
                .collect());
        }
    };
    let _sitting = Sitting::new();
    let mut reader = Reader::new(&at);
    // A member takes what the session finds it takes, from its files as they
    // say it, which are this program's: the same answer, worked out once.
    let found = match at.me.clone() {
        Some(me) if whole => reader
            .gathered(&me)
            .unwrap_or_else(|| std::rc::Rc::new(gather(&mut reader, Some(&me), false, file))),
        me => std::rc::Rc::new(gather(&mut reader, me.as_deref(), true, file)),
    };
    let Gathered {
        taken,
        impls,
        applied,
        mut errs,
        left,
        mut scoping,
    } = std::rc::Rc::try_unwrap(found).unwrap_or_else(|rc| (*rc).clone());
    if !errs.is_empty() {
        errs.sort();
        errs.dedup();
        return Err(errs);
    }
    for (k, v) in applied {
        file.applied.entry(k).or_insert(v);
    }
    file.left_out = left;
    // The same declarations, in the same order, whatever order they came in.
    let mut plan = vec![];
    for (name, (owner, item, _)) in &taken {
        match item {
            Item::Fn(_) | Item::Rule(_) => {
                scoping.origin.insert(name.clone(), owner.clone());
            }
            Item::Trait(_) => {
                scoping.traits.insert(name.clone(), owner.clone());
            }
            _ => {}
        }
    }
    for (name, (owner, item, line)) in taken {
        let signal = matches!(item, Item::Signal(_));
        match item {
            Item::Type(mut t) => {
                let mut said = t.clone();
                said.line = 0;
                said.variants.iter_mut().for_each(|v| v.line = 0);
                said.guards.iter_mut().for_each(|g| g.line = 0);
                plan.push(format!("use {owner}::{name} {said:?}"));
                t.line = line;
                t.variants.iter_mut().for_each(|v| v.line = line);
                file.types.push(t);
            }
            Item::Signal(mut s) => {
                let mut said = s.clone();
                said.line = 0;
                plan.push(format!("use {owner}::{name} {said:?}"));
                s.line = line;
                file.signals.push(s);
            }
            Item::Rubric(mut r) => {
                let mut said = r.clone();
                said.line = 0;
                plan.push(format!("use {owner}::{name} {said:?}"));
                r.line = line;
                file.rubrics.push(r);
            }
            Item::Fn(mut d) => {
                let mut said = d.clone();
                said.line = 0;
                plan.push(format!("use {owner}::{name} {said:?}"));
                d.line = line;
                file.fns.push(d);
            }
            Item::Rule(mut r) => {
                let mut said = r.clone();
                said.line = 0;
                plan.push(format!("use {owner}::{name} {said:?}"));
                r.line = line;
                file.rules.push(r);
            }
            Item::Trait(mut t) => {
                let mut said = t.clone();
                said.line = 0;
                said.methods.iter_mut().for_each(|d| d.line = 0);
                plan.push(format!("use {owner}::{name} {said:?}"));
                t.line = line;
                t.methods.iter_mut().for_each(|d| d.line = line);
                file.traits.push(t);
            }
            Item::Lock(mut l) => {
                let mut said = l.clone();
                said.line = 0;
                plan.push(format!("use {owner}::{name} {said:?}"));
                l.line = line;
                file.locks.push(l);
            }
            // Not a name: they are taken below, by the member and the place
            // they hold in it.
            Item::Impl(..) => continue,
        }
        file.borrowed.push(Borrowed {
            name,
            member: owner,
            signal,
        });
    }
    for ((owner, _), (mut decl, mut methods, line)) in impls {
        let mut said = (decl.clone(), methods.clone());
        said.0.line = 0;
        said.1.iter_mut().for_each(|d| d.line = 0);
        plan.push(format!("use {owner}::impl {:?} {:?}", said.0, said.1));
        decl.line = line;
        decl.from = Some(owner.clone());
        for d in &mut methods {
            d.line = line;
            if let Some(m) = &d.method {
                d.name = ast::scoped_name(&m.of, &m.name, Some(&owner));
            }
            scoping.origin.insert(d.name.clone(), owner.clone());
        }
        file.impls.push(decl);
        file.fns.extend(methods);
    }
    file.scoping = scoping;
    Ok(plan.into_iter().map(as_it_was).collect())
}

/// What crossed, in the words 2.8.0 had for it, where it says nothing that
/// version could not: the plan of a run that waits since then is the same.
fn as_it_was(said: String) -> String {
    let held = format!("held: {:?}, ", ast::Held::default());
    [
        "guards: [], ",
        held.as_str(),
        "from: None, ",
        ", kept: None",
        ", doc: None",
        ", known: []",
    ]
    .iter()
    .fold(said, |said, new| said.replace(new, ""))
}

/// The code that crossed: its member, the names of the methods it calls
/// (whatever they are called on), what it names, and the line of the `use`
/// it came by.
type Code = (String, Vec<String>, Vec<String>, usize);

/// An `impl`, by the member that writes it and its place among its `impl`s.
type ImplKey = (String, usize);

/// What `gather` has found of a program so far: what it takes, and what is
/// wrong with that. Cloned to try a candidate: what the candidate drags in
/// is kept only if the candidate is.
#[derive(Default, Clone)]
struct Found {
    taken: BTreeMap<String, (String, Item, usize)>,
    impls: BTreeMap<ImplKey, (ImplDecl, Vec<FnDecl>, usize)>,
    applied: ast::Applied,
    errs: Vec<String>,
    code: Vec<Code>,
    /// How much of `code` has been read for the methods it calls.
    read: usize,
    /// The `impl`s a call of code here names, whose type is not here (yet).
    waiting: BTreeMap<ImplKey, usize>,
    /// How many traits the program had when `code` was last read: an
    /// `impl` the code's member writes of a trait that comes later may be
    /// what a bound of the code asks for.
    traits_seen: usize,
    /// Each `impl` offered: whether it is needed (it comes with its type or
    /// its trait), or only a candidate.
    pushed: HashMap<ImplKey, bool>,
    /// The candidates: `impl`s of the member that wrote a piece of code that
    /// give a method of a name the code calls. Each with the line of the
    /// `use` it came by.
    offered: BTreeMap<ImplKey, usize>,
}

/// Who is taking: the program `file`, the member `me` when it is one, and
/// whether `file` is that member's whole program or one of its files read
/// alone. The member's own declarations are the program's own only when it
/// is the whole of it; a file read alone takes them like another member's.
struct Taker<'a> {
    me: Option<&'a str>,
    alone: bool,
    file: &'a File,
    own: HashSet<String>,
}

impl Taker<'_> {
    /// Whether `owner` is the program itself, so that what it declares and
    /// writes is the program's own and is not taken.
    fn is_me(&self, owner: &str) -> bool {
        self.me == Some(owner) && !self.alone
    }

    /// A declaration of the member itself that a file read alone holds: it
    /// is the file's own, not a second one.
    fn holds(&self, owner: &str, name: &str) -> bool {
        self.alone && self.me == Some(owner) && self.own.contains(name)
    }
}

/// The `impl` at place `k` among those `owner` writes, with its methods.
fn impl_at(reader: &mut Reader, owner: &str, k: usize) -> Option<(ImplDecl, Vec<FnDecl>)> {
    let raw = reader.raw(owner).ok()?;
    let decl = raw.file.impls.get(k)?.clone();
    let methods: Vec<FnDecl> = raw
        .file
        .fns
        .iter()
        .filter(|d| {
            d.method.as_ref().is_some_and(|m| {
                m.of == decl.of && m.by_trait == decl.by_trait && decl.methods.contains(&m.name)
            })
        })
        .cloned()
        .collect();
    Some((decl, methods))
}

/// What the program `file` (the member `me`, when it is one) takes from the
/// other members, and what is wrong with it. `alone`: `file` is one file of
/// the member `me`, read alone.
///
/// What its `use`s name, what that is made of and calls, and the `impl`s
/// that come with a type or a trait are firm: taken, or refused when they
/// cannot be. Code that crosses calls methods: of the `impl`s its own member
/// has, each that gives a method of a name the code calls, on whatever
/// value, is a candidate. It is kept when it and all it drags in cross, and
/// left out otherwise, with what it would have dragged in. A method of
/// another member is never reached by a call of the program's own code, nor
/// by the code of a third member: each member's code reaches the methods
/// its own program has (`ast::Scoping`), so a candidate kept that its code
/// did not need is never called, and one left out that it did is said at
/// the call. No checker is asked, so a ring, or a member that does not
/// check, reads the same as one that does.
fn gather(reader: &mut Reader, me: Option<&str>, alone: bool, file: &File) -> Gathered {
    let at = reader.at;
    let taker = Taker {
        me,
        alone,
        file,
        own: crate::parser::declared_list(file).into_iter().collect(),
    };
    let mut st = Found::default();
    let known: Vec<&str> = at.dirs.keys().map(String::as_str).collect();
    let mut queue: Vec<Work> = vec![];
    for u in &file.uses {
        if me == Some(u.member.as_str()) {
            st.errs.push(format!(
                "line {}: `use {} {{ ... }}`: a member does not use itself",
                u.line, u.member
            ));
            continue;
        }
        if !at.dirs.contains_key(&u.member) {
            st.errs.push(format!(
                "line {}: `use {} {{ ... }}`: {} has no member `{}`{} (its members: {})",
                u.line,
                u.member,
                at.workspace,
                u.member,
                crate::check::near(&u.member, known.iter().copied()),
                known.join(", ")
            ));
            continue;
        }
        for name in &u.names {
            let found = match reader.item(&u.member, name, &mut HashSet::new()) {
                Ok(f) => f,
                Err(m) => {
                    st.errs
                        .push(format!("line {}: `use {}`: {m}", u.line, u.member));
                    break;
                }
            };
            match found {
                None => st.errs.push(not_there(reader, &u.member, name, u.line)),
                Some((owner, _)) if owner != u.member => st.errs.push(format!(
                    "line {}: `use {} {{ {name} }}`: `{}` does not declare `{name}`, it takes it from `{owner}`: write `use {owner} {{ {name} }}`",
                    u.line, u.member, u.member
                )),
                Some((owner, _)) => {
                    let public = reader.raw(&owner).is_ok_and(|r| {
                        r.file.public.iter().any(|p| p == name)
                            || r.file.locks.iter().any(|l| l.public && &l.name == name)
                    });
                    if !public {
                        st.errs.push(format!(
                            "line {}: `use {owner} {{ {name} }}`: `{name}` is not public in `{owner}`: write `public` before its declaration there to let the other members use it",
                            u.line
                        ));
                    } else {
                        queue.push(Work::Name(owner, name.clone(), u.line));
                    }
                }
            }
        }
    }
    close(reader, &taker, &mut st, queue);
    // The candidates, a round at a time: each tried on what is firm, with
    // all it drags in, and kept if that crosses. What the kept ones call may
    // offer more. Each round is first tried whole: in a workspace whose
    // candidates all cross, that is one try a round.
    let mut decided: HashSet<ImplKey> = HashSet::new();
    let mut left: BTreeMap<ImplKey, (ImplDecl, String, usize)> = BTreeMap::new();
    while st.errs.is_empty() {
        let fresh: Vec<(ImplKey, usize)> = st
            .offered
            .iter()
            .filter(|(k, _)| !st.impls.contains_key(*k) && !decided.contains(*k))
            .map(|(k, l)| (k.clone(), *l))
            .collect();
        if fresh.is_empty() {
            break;
        }
        let mut keep = vec![];
        let mut why_not: Vec<(ImplKey, usize, ImplDecl, String)> = vec![];
        for ((o, k), line) in fresh {
            decided.insert((o.clone(), k));
            let Some((decl, methods)) = impl_at(reader, &o, k) else {
                continue;
            };
            let item = Item::Impl(decl.clone(), methods);
            match closed(reader, &o, &item, line).into_iter().next() {
                Some(why) => why_not.push(((o, k), line, decl, why)),
                None => keep.push(Work::Impl(o, k, line)),
            }
        }
        let mut whole = st.clone();
        close(reader, &taker, &mut whole, keep.clone());
        if whole.errs.is_empty() {
            st = whole;
        } else {
            // One at a time, each on what is firm.
            let mut kept = vec![];
            for work in keep {
                let Work::Impl(o, k, line) = &work else {
                    continue;
                };
                let mut trial = st.clone();
                close(reader, &taker, &mut trial, vec![work.clone()]);
                match trial.errs.into_iter().next() {
                    Some(why) => {
                        if let Some((decl, _)) = impl_at(reader, o, *k) {
                            why_not.push(((o.clone(), *k), *line, decl, why));
                        }
                    }
                    None => kept.push(work),
                }
            }
            // Two kept that clash with each other are refused, as needed
            // code would be.
            close(reader, &taker, &mut st, kept);
        }
        for (key, line, decl, why) in why_not {
            left.insert(key, (decl, why, line));
        }
    }
    // One needed after all is not left out.
    left.retain(|k, _| !st.impls.contains_key(k));
    let scoping = scoping(reader, &taker, &mut st, &left);
    let mut names: BTreeMap<ImplKey, Vec<String>> = BTreeMap::new();
    for ((owner, k), (decl, _, _)) in &left {
        let theirs = reader.traits_of(owner);
        let theirs: Vec<&TraitDecl> = theirs.iter().collect();
        names.insert((owner.clone(), *k), gives(decl, &theirs));
    }
    let left = left
        .iter()
        .map(|(at, (decl, why, _))| ast::LeftOut {
            of: decl.of.clone(),
            methods: names[at].clone(),
            member: at.0.clone(),
            why: middle(why).to_string(),
        })
        .collect();
    Gathered {
        taken: st.taken,
        impls: st.impls,
        applied: st.applied,
        errs: st.errs,
        left,
        scoping,
    }
}

/// The traits the program has: its own, and those it takes.
fn traits_here<'a>(taker: &'a Taker, st: &'a Found) -> Vec<&'a TraitDecl> {
    taker
        .file
        .traits
        .iter()
        .chain(st.taken.values().filter_map(|(_, it, _)| match it {
            Item::Trait(t) => Some(t),
            _ => None,
        }))
        .collect()
}

/// Which method each member's code reaches by a key (`Text.shout`): the
/// ones that come with a type or a trait, from the member that declares it,
/// for any code; before those, for each member's code, the methods that
/// member writes. A type has one method of a name in each of these: two
/// members that each give one with a type or a trait, or one member that
/// gives one twice, are refused, naming them.
fn scoping(
    reader: &mut Reader,
    taker: &Taker,
    st: &mut Found,
    left: &BTreeMap<ImplKey, (ImplDecl, String, usize)>,
) -> ast::Scoping {
    let mut sc = ast::Scoping::default();
    if st.taken.is_empty() && st.impls.is_empty() {
        return sc;
    }
    let traits = traits_here(taker, st);
    let mut errs = vec![];
    // Who gave each key, in each layer: to name both of two.
    // Who gave each key, in each layer, and where its `impl` is: to name
    // both of two, at their `impl`s.
    let mut by: HashMap<(Option<String>, String), (String, usize, String)> = HashMap::new();
    let mut put = |layer: Option<&str>,
                   key: String,
                   reach: ast::Reach,
                   who: &str,
                   line: usize,
                   place: String,
                   map: &mut HashMap<String, ast::Reach>,
                   errs: &mut Vec<String>| {
        if let ast::Reach::Left(..) = reach {
            map.entry(key).or_insert(reach);
            return;
        }
        let at = (layer.map(str::to_string), key.clone());
        match by.get(&at) {
            Some((other, first, there)) => {
                let (of, m) = key.split_once('.').unwrap_or((&key, ""));
                let name = |w: &str, place: &str| {
                    if w.is_empty() {
                        "this program".to_string()
                    } else if place.is_empty() {
                        format!("`{w}`")
                    } else {
                        format!("`{w}` (`{place}`)")
                    }
                };
                // Said at the program's own `impl` when one of the two is.
                let line = if who.is_empty() {
                    line
                } else if other.is_empty() {
                    *first
                } else {
                    line
                };
                errs.push(if other == who {
                    let places = if place.is_empty() {
                        String::new()
                    } else {
                        format!(" (`{there}` and `{place}`)")
                    };
                    format!(
                        "line {line}: {} gives `{of}` a method `{m}` twice, by two of its `impl`s{places}, and this program takes both: a type has one method of a name",
                        name(who, "")
                    )
                } else {
                    let (a, b) = if other.as_str() < who {
                        ((other.as_str(), there.as_str()), (who, place.as_str()))
                    } else {
                        ((who, place.as_str()), (other.as_str(), there.as_str()))
                    };
                    format!(
                        "line {line}: {} and {} each give `{of}` a method `{m}` with its type or its trait, and this program has both: a type has one method of a name, so only one of them may",
                        name(a.0, a.1),
                        name(b.0, b.1)
                    )
                });
            }
            None => {
                by.insert(at, (who.to_string(), line, place));
                map.insert(key, reach);
            }
        }
    };
    let mut common = HashMap::new();
    let mut mine = HashMap::new();
    // The program's own.
    for i in &taker.file.impls {
        let attached = taker.file.types.iter().any(|t| t.name == i.of)
            || i.by_trait
                .as_ref()
                .is_some_and(|b| taker.file.traits.iter().any(|t| &t.name == b));
        for m in gives(i, &traits) {
            let key = ast::method_name(&i.of, &m);
            mine.insert(key.clone(), ast::Reach::Fn(key.clone()));
            if attached {
                put(
                    None,
                    key.clone(),
                    ast::Reach::Fn(key),
                    "",
                    i.line,
                    String::new(),
                    &mut common,
                    &mut errs,
                );
            }
        }
    }
    let mut own: HashMap<String, HashMap<String, ast::Reach>> = HashMap::new();
    for ((w, _), (decl, _, line)) in &st.impls {
        let attached = reader.attached(w, decl);
        for m in gives(decl, &traits) {
            let key = ast::method_name(&decl.of, &m);
            let to = ast::Reach::Fn(ast::scoped_name(&decl.of, &m, Some(w)));
            let theirs = own.entry(w.clone()).or_default();
            let place = reader.place(w, decl.line);
            put(
                Some(w),
                key.clone(),
                to.clone(),
                w,
                *line,
                place.clone(),
                theirs,
                &mut errs,
            );
            if attached {
                put(None, key, to, w, *line, place, &mut common, &mut errs);
            }
        }
    }
    // Left out: a call that would reach one is told why, and reaches no
    // other in its place.
    for ((w, _), (decl, why, _)) in left {
        let attached = reader.attached(w, decl);
        let theirs = reader.traits_of(w);
        let theirs: Vec<&TraitDecl> = theirs.iter().collect();
        for m in gives(decl, &theirs) {
            let key = ast::method_name(&decl.of, &m);
            let to = ast::Reach::Left(w.clone(), middle(why).to_string());
            own.entry(w.clone())
                .or_default()
                .entry(key.clone())
                .or_insert(to.clone());
            if attached {
                common.entry(key).or_insert(to);
            }
        }
    }
    // A type answers to a trait once in a program: code that asks for the
    // trait (`fn show<T: Describe>`) is written out once for the type, and
    // could not tell two `impl`s apart.
    let mut answers: BTreeMap<(String, String), Vec<(String, usize)>> = BTreeMap::new();
    for i in taker.file.impls.iter() {
        if let Some(t) = &i.by_trait {
            answers
                .entry((i.of.clone(), t.clone()))
                .or_default()
                .push((String::new(), i.line));
        }
    }
    for ((w, _), (decl, _, line)) in &st.impls {
        if let Some(t) = &decl.by_trait {
            answers
                .entry((decl.of.clone(), t.clone()))
                .or_default()
                .push((w.clone(), *line));
        }
    }
    for ((of, t), who) in answers {
        let mut names: Vec<&str> = who.iter().map(|(w, _)| w.as_str()).collect();
        names.sort();
        names.dedup();
        if names.len() < 2 {
            continue;
        }
        let shown: Vec<String> = names
            .iter()
            .map(|w| {
                if w.is_empty() {
                    "this program".to_string()
                } else {
                    format!("`{w}`")
                }
            })
            .collect();
        let line = who.iter().map(|(_, l)| *l).max().unwrap_or(1);
        errs.push(format!(
            "line {line}: {} each make `{of}` answer to `{t}`, and this program has both: a type answers to a trait once in a program, since the code that asks for `{t}` could not tell which is meant",
            shown.join(" and ")
        ));
    }
    // Each member whose code is here has a layer, empty or not.
    for (owner, _, _) in st.taken.values() {
        own.entry(owner.clone()).or_default();
    }
    own.insert(String::new(), mine);
    sc.common = common;
    sc.own = own;
    st.errs.extend(errs);
    sc
}

/// Of a type the member does not declare (Text, or one it takes), an `impl`
/// comes only when that type is here anyway: the same type (declared by the
/// same member), not one spelt the same.
fn here(reader: &mut Reader, taker: &Taker, st: &Found, o: &str, i: &ImplDecl) -> bool {
    if !matches!(i.target, Type::Named(_)) {
        return true;
    }
    let home = reader.home_of_type(o, &i.of);
    match st.taken.get(&i.of) {
        Some((owner, Item::Type(_), _)) => home.as_deref() == Some(owner.as_str()),
        Some(_) => false,
        // This program's own type, which another member writes an `impl`
        // for (they use each other).
        None => {
            taker.own.contains(&i.of)
                && home.is_some()
                && !taker.alone
                && home.as_deref() == taker.me
        }
    }
}

/// Offers the `impl` at place `k` of `o`: one needed is followed, a
/// candidate is put aside for `gather` to try.
fn offer(
    taker: &Taker,
    st: &mut Found,
    more: &mut Vec<Work>,
    o: String,
    k: usize,
    line: usize,
    firm: bool,
) {
    if taker.is_me(&o) {
        return;
    }
    let key = (o.clone(), k);
    let was = st.pushed.get(&key).copied();
    if firm {
        if was != Some(true) {
            st.pushed.insert(key, true);
            more.push(Work::Impl(o, k, line));
        }
    } else if was.is_none() {
        st.pushed.insert(key.clone(), false);
        st.offered.insert(key, line);
    }
}

/// Follows `queue` to the end: each name with what it is made of and calls,
/// each type with its `impl`s, each piece of code with the `impl`s it needs.
/// Candidates are only put aside.
fn close(reader: &mut Reader, taker: &Taker, st: &mut Found, mut queue: Vec<Work>) {
    loop {
        while let Some(work) = queue.pop() {
            let (owner, item, line) = match work {
                Work::Name(from, name, line) => {
                    let found = match reader.item(&from, &name, &mut HashSet::new()) {
                        Ok(f) => f,
                        Err(m) => {
                            st.errs.push(format!("line {line}: {m}"));
                            continue;
                        }
                    };
                    // A name no member declares is a type of the language,
                    // or a mistake the member itself is told of.
                    let Some((owner, item)) = found else { continue };
                    // What this very program declares came back round by way
                    // of another member: it is its own.
                    if taker.is_me(&owner) || taker.holds(&owner, &name) {
                        continue;
                    }
                    if let Some((have, _, _)) = st.taken.get(&name) {
                        if *have != owner {
                            st.errs.push(format!(
                                "line {line}: `{name}` is declared by two of the members this program uses, `{have}` and `{owner}`: only one may"
                            ));
                        }
                        continue;
                    }
                    let own_lock = || taker.file.locks.iter().any(|l| l.name == name);
                    if taker.own.contains(&name) || matches!(&item, Item::Lock(_)) && own_lock() {
                        st.errs.push(format!(
                            "line {line}: this program declares `{name}` itself, and `use {owner}` brings in another: rename one of them, or take the one `{owner}` declares and drop this program's own"
                        ));
                        continue;
                    }
                    st.taken.insert(name, (owner.clone(), item.clone(), line));
                    (owner, item, line)
                }
                Work::Impl(owner, k, line) => {
                    let key = (owner.clone(), k);
                    if taker.is_me(&owner) || st.impls.contains_key(&key) {
                        continue;
                    }
                    st.pushed.insert(key.clone(), true);
                    let Some((decl, methods)) = impl_at(reader, &owner, k) else {
                        continue;
                    };
                    let item = Item::Impl(decl.clone(), methods.clone());
                    st.impls.insert(key, (decl, methods, line));
                    (owner, item, line)
                }
            };
            // A type that takes types crosses as it is written, `Page<T>`:
            // each program that uses it makes its own `Page<Order>` of it, as
            // it would of one it declared.
            let params: Vec<String> = match &item {
                Item::Type(t) => t.params.clone(),
                _ => vec![],
            };
            // Code (an `fn`, a rule, a method, a trait's methods) crosses
            // with the fns and rules it calls and the traits it asks for,
            // which must be as open as it is: a private helper would become a
            // name of every program that uses it.
            st.errs.extend(closed(reader, &owner, &item, line));
            let mut refs = item.refs();
            let named = refs.clone();
            while let Some(r) = refs.pop() {
                if params.contains(&r) {
                    continue;
                }
                if r.contains('<') {
                    // `Page<Order>`, as the member that wrote it gave it its
                    // types: made here the same way, of the same declarations.
                    let given = reader
                        .raw(&owner)
                        .ok()
                        .and_then(|raw| raw.file.applied.get(&r).cloned());
                    let Some((base, args)) = given else {
                        st.errs.push(format!(
                            "line {line}: `{}` is made of `{r}`, which `{owner}` does not say how to make",
                            item.shown()
                        ));
                        continue;
                    };
                    let mut names = vec![];
                    for a in &args {
                        collect_names(a, &mut names);
                    }
                    st.applied.entry(r).or_insert((base.clone(), args));
                    queue.push(Work::Name(owner.clone(), base, line));
                    refs.extend(names);
                } else {
                    queue.push(Work::Name(owner.clone(), r, line));
                }
            }
            // A type comes with the `impl`s the member that declares it
            // writes for it.
            if let Item::Type(t) = &item {
                if let Ok(raw) = reader.raw(&owner) {
                    for (k, i) in raw.file.impls.iter().enumerate() {
                        if i.of == t.name
                            && st.pushed.insert((owner.clone(), k), true) != Some(true)
                        {
                            queue.push(Work::Impl(owner.clone(), k, line));
                        }
                    }
                }
            }
            let calls = item.calls();
            if !calls.is_empty() || !named.is_empty() {
                st.code.push((owner, calls, named, line));
            }
        }
        // The code read since: of the `impl`s its member may call
        // (`Reader::callable`), each that gives a method of a name it calls,
        // on whatever value, or answers to a trait it asks for, is a
        // candidate once its type is here (`here`).
        // A trait here may be what a bound of any code asks for (`fn
        // show<T: Describe>`, called with a `Text` whose `impl Describe` the
        // code's member writes): each of those `impl`s is a candidate too.
        let traits_here: HashSet<String> = taker
            .file
            .traits
            .iter()
            .map(|t| t.name.clone())
            .chain(
                st.taken
                    .iter()
                    .filter(|(_, (_, it, _))| matches!(it, Item::Trait(_)))
                    .map(|(n, _)| n.clone()),
            )
            .collect();
        if traits_here.len() != st.traits_seen {
            st.traits_seen = traits_here.len();
            st.read = 0;
        }
        let mut more: Vec<Work> = vec![];
        let fresh: Vec<Code> = st.code[st.read..].to_vec();
        st.read = st.code.len();
        for (owner, calls, _, line) in &fresh {
            let calls: HashSet<&String> = calls
                .iter()
                .filter(|m| !crate::generic::language_method(m))
                .collect();
            for (o, k, names, by) in reader.callable(owner).iter() {
                let key = (o.clone(), *k);
                if st.pushed.contains_key(&key) || st.waiting.contains_key(&key) {
                    continue;
                }
                let called = names.iter().any(|m| calls.contains(m));
                let answers = by.as_ref().is_some_and(|t| traits_here.contains(t));
                if called || answers {
                    st.waiting.insert(key, *line);
                }
            }
        }
        let waiting = std::mem::take(&mut st.waiting);
        for ((o, k), line) in waiting {
            if st.pushed.contains_key(&(o.clone(), k)) {
                continue;
            }
            let Some(i) = reader
                .raw(&o)
                .ok()
                .and_then(|r| r.file.impls.get(k).cloned())
            else {
                continue;
            };
            if here(reader, taker, st, &o, &i) {
                offer(taker, st, &mut more, o, k, line, false);
            } else {
                st.waiting.insert((o, k), line);
            }
        }
        let traits: Vec<(String, String, usize)> = st
            .taken
            .iter()
            .filter(|(_, (_, it, _))| matches!(it, Item::Trait(_)))
            .map(|(n, (o, _, l))| (n.clone(), o.clone(), *l))
            .collect();
        for (name, owner, line) in traits {
            for (o, k, i) in reader.impls_of(&owner) {
                if o == owner
                    && i.by_trait.as_deref() == Some(name.as_str())
                    && st.pushed.get(&(o.clone(), k)) != Some(&true)
                    && here(reader, taker, st, &o, &i)
                {
                    offer(taker, st, &mut more, o, k, line, true);
                }
            }
        }
        if more.is_empty() {
            break;
        }
        queue = more;
    }
}

/// Why an `impl` was left out, as the program's checker tells it at a
/// call: of `line N: method ... is not public there: a type crosses ...`,
/// the middle.
fn middle(why: &str) -> &str {
    let why = why.split_once(": ").map_or(why, |(_, r)| r);
    why.split_once(": ").map_or(why, |(w, _)| w)
}

/// Why `name` cannot be taken from `member`, which does not declare it as
/// something that crosses.
fn not_there(reader: &mut Reader, member: &str, name: &str, line: usize) -> String {
    let Ok(r) = reader.raw(member) else {
        return format!("line {line}: `use {member}`: member `{member}` cannot be read");
    };
    // A rule of a member's policy speaks of that member's tools and roles,
    // and what its people set of it is on that member's board: it has no
    // meaning in another program.
    if r.file.autonomy_rules.iter().any(|a| a.name == name) {
        return format!(
            "line {line}: `use {member} {{ {name} }}`: `{name}` is a rule of the policy of `{member}`, and such a rule does not cross: it speaks of the calls to the tools of `{member}`, its bounds name the roles of `{member}`, and what its people set of it is on the board of `{member}`. Write a rule of this program's own policy"
        );
    }
    // What a queue or shared notes hold is on the board of that member.
    let kept = r.file.queues.iter().map(|q| (&q.name, "a queue"));
    let kept = kept.chain(
        r.file
            .shared_notes
            .iter()
            .map(|n| (&n.name, "shared notes")),
    );
    if let Some((_, what)) = kept.into_iter().find(|(n, _)| *n == name) {
        return format!(
            "line {line}: `use {member} {{ {name} }}`: `{name}` is {what} of `{member}`, kept on the board of `{member}`, and does not cross: `{member}` tells the others of what it keeps with a signal"
        );
    }
    // A set of house rules may `check` its member's tools and `judge` with
    // its models.
    if r.file.rule_sets.iter().any(|s| s.name == name) {
        return format!(
            "line {line}: `use {member} {{ {name} }}`: `{name}` is a set of house rules of `{member}`, and such a set does not cross: its lines may `check` the tools of `{member}` and `judge` with its models, which another program does not have. Write the set in this program, or share its conditions as `public rule`s"
        );
    }
    let public: Vec<String> = r
        .file
        .public
        .iter()
        .filter(|n| {
            r.file.signals.iter().any(|s| &s.name == *n)
                || r.file.rubrics.iter().any(|t| &t.name == *n)
                || r.file.fns.iter().any(|d| &d.name == *n)
                || r.file.rules.iter().any(|d| &d.name == *n)
                || r.file.traits.iter().any(|d| &d.name == *n)
                || r.file.types.iter().any(|t| &t.name == *n)
        })
        .cloned()
        .chain(
            r.file
                .locks
                .iter()
                .filter(|l| l.public)
                .map(|l| l.name.clone()),
        )
        .collect();
    format!(
        "line {line}: `use {member} {{ {name} }}`: member `{member}` declares no signal, type, rubric, fn, rule, trait or lock `{name}`{} (it makes public: {})",
        crate::check::near(name, public.iter().map(String::as_str)),
        if public.is_empty() {
            "nothing".to_string()
        } else {
            public.join(", ")
        }
    )
}

/// What `bring_in` follows: a name a member declares (or takes), or the
/// `impl` at a place among those a member writes.
#[derive(Clone)]
enum Work {
    Name(String, String, usize),
    /// One needed: a candidate is put aside, not followed (`offer`).
    Impl(String, usize, usize),
}

impl Item {
    /// How a message names it.
    fn shown(&self) -> String {
        match self {
            Item::Type(t) => t.name.clone(),
            Item::Signal(s) => s.name.clone(),
            Item::Rubric(r) => r.name.clone(),
            Item::Fn(d) => d.name.clone(),
            Item::Rule(r) => r.name.clone(),
            Item::Trait(t) => t.name.clone(),
            Item::Lock(l) => l.name.clone(),
            Item::Impl(i, _) => match &i.by_trait {
                Some(t) => format!("impl {t} for {}", i.of),
                None => format!("impl {}", i.of),
            },
        }
    }
}

/// What code of `owner` that crosses calls, asks or answers to that `owner`
/// keeps private: each is refused where the code is taken.
fn closed(reader: &mut Reader, owner: &str, item: &Item, line: usize) -> Vec<String> {
    let Ok(raw) = reader.raw(owner) else {
        return vec![];
    };
    let private = |n: &str| -> Option<&'static str> {
        let kind = if raw
            .file
            .fns
            .iter()
            .any(|f| f.method.is_none() && f.name == n)
        {
            "fn"
        } else if raw.file.rules.iter().any(|r| r.name == n) {
            "rule"
        } else if raw.file.traits.iter().any(|t| t.name == n) {
            "trait"
        } else {
            return None;
        };
        (!raw.file.public.iter().any(|p| p == n)).then_some(kind)
    };
    let mut errs = vec![];
    let mut refuse = |what: String, refs: Vec<String>, why: &str, answers: Option<&str>| {
        for n in refs {
            let Some(kind) = private(&n) else { continue };
            let verb = match kind {
                "fn" => "calls",
                "rule" => "asks",
                _ if answers == Some(n.as_str()) => "answers to",
                _ => "asks for",
            };
            errs.push(format!(
                "line {line}: {what} of `{owner}` {verb} `{n}`, which is not public there: {why}, so write `public` before `{n}` in `{owner}`"
            ));
        }
    };
    match item {
        Item::Fn(d) => refuse(
            format!("fn `{}`", d.name),
            item.refs(),
            "an fn crosses with the fns and rules it calls and the traits it asks for",
            None,
        ),
        Item::Rule(r) => refuse(
            format!("rule `{}`", r.name),
            item.refs(),
            "a rule crosses with the rules and fns it asks",
            None,
        ),
        Item::Trait(t) => refuse(
            format!("trait `{}`", t.name),
            item.refs(),
            "a trait crosses with what its methods call",
            None,
        ),
        Item::Impl(i, methods) => {
            if let Some(t) = &i.by_trait {
                refuse(
                    format!("`{}`", item.shown()),
                    vec![t.clone()],
                    &format!("a type crosses with its methods and the traits they answer to, and `{}` comes with what this program takes", i.of),
                    Some(t),
                );
            }
            for d in methods {
                let mut refs = vec![];
                fn_refs(d, &mut refs);
                let called = d
                    .method
                    .as_ref()
                    .map_or(d.name.as_str(), |m| m.name.as_str());
                refuse(
                    format!("method `{called}` of `{}`", i.of),
                    refs,
                    "a type crosses with its methods, and a method with what it calls",
                    None,
                );
            }
        }
        Item::Type(_) | Item::Signal(_) | Item::Rubric(_) | Item::Lock(_) => {}
    }
    errs
}

/// Whether a program has locks of its own that the other members may hold.
fn lends(file: &File) -> bool {
    file.locks
        .iter()
        .any(|l| l.public && !file.borrowed.iter().any(|b| b.name == l.name))
}

/// Says of the public locks of a program which member's they are, and puts
/// its locks in the order they are taken in: the workspace's first, by the
/// member that declares them and as it declares them, which is one order for
/// every member; then the program's own.
pub(crate) fn whose_locks(file: &mut File, root: &Path) -> Result<(), String> {
    if lends(file) {
        if let Some(me) = locate_members(root)?.and_then(|at| at.me) {
            let own = file.locks.iter_mut().filter(|l| l.of.is_none());
            for (place, l) in own.enumerate().filter(|(_, l)| l.public) {
                l.of = Some(ast::LockOf {
                    member: me.clone(),
                    place,
                });
            }
        }
    }
    file.locks.sort_by_key(|l| (l.of.is_none(), l.of.clone()));
    Ok(())
}

/// The files of the members a program uses, as a kept version holds them:
/// where each goes in the version's folder, and what it holds. A version is
/// then read back without the workspace, and with the interfaces it began on.
pub(crate) fn vendored(program: &Program) -> Result<Vec<(String, Vec<u8>)>, String> {
    let lends = lends(&program.file);
    if program.file.uses.is_empty() && !lends {
        return Ok(vec![]);
    }
    let root = program
        .root
        .real()
        .map_err(|e| format!("{}: {e}", program.root.display()))?;
    let at = locate_members(&root)?.ok_or("the program is not in a workspace any more")?;
    let _sitting = Sitting::new();
    let mut reader = Reader::new(&at);
    let mut todo: Vec<String> = program.file.uses.iter().map(|u| u.member.clone()).collect();
    let mut done: HashSet<String> = HashSet::new();
    let mut out = vec![];
    // Its own public locks are held under the name of the member it is.
    if lends {
        todo.extend(at.me.clone());
    }
    while let Some(m) = todo.pop() {
        if !done.insert(m.clone()) {
            continue;
        }
        // The program itself, reached round a ring: it is the version, and
        // the version says which member it is, so that it is read back as
        // that member and not as a program that declares that member's
        // names a second time.
        if at.me.as_deref() == Some(m.as_str()) {
            out.push((
                format!("{VENDOR}/{VENDOR_SELF}"),
                format!("{m}\n").into_bytes(),
            ));
            continue;
        }
        let uses: Vec<String> = reader
            .raw(&m)?
            .file
            .uses
            .iter()
            .map(|u| u.member.clone())
            .collect();
        todo.extend(uses);
        let dir = at.dirs[&m]
            .real()
            .map_err(|e| format!("{}: {e}", at.dirs[&m].display()))?;
        let merged =
            crate::merge_with(&dir.to_string_lossy(), false, false).map_err(|e| e.join("; "))?;
        for rel in crate::versions::files_of(&dir, &merged.files)? {
            let bytes = std::fs::read(dir.join(&rel)).map_err(|e| format!("{rel}: {e}"))?;
            out.push((format!("{VENDOR}/{m}/{rel}"), bytes));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// What a program says and hears

/// A signal a workflow says.
#[derive(Debug, Clone)]
pub struct Says {
    pub signal: String,
    pub workflow: String,
    pub line: usize,
}

/// A signal a workflow hears: it begins because of it, or waits for it.
#[derive(Debug, Clone)]
pub struct Hears {
    pub signal: String,
    pub workflow: String,
    /// `on signal`, `wait for signal` or `wake on`.
    pub how: &'static str,
    pub role: Option<String>,
    pub line: usize,
}

/// A step that asks a person.
#[derive(Debug, Clone)]
pub struct Asks {
    pub workflow: String,
    pub role: String,
    pub label: String,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub says: Vec<Says>,
    pub hears: Vec<Hears>,
    pub asks: Vec<Asks>,
    /// The agents each workflow names, by workflow.
    pub agents: BTreeMap<String, Vec<String>>,
    /// The workflows each one runs or spawns, by workflow.
    pub runs: BTreeMap<String, Vec<String>>,
}

/// What each workflow of a program says, hears, asks and runs.
pub fn facts(file: &File) -> Facts {
    let mut f = Facts::default();
    for h in &file.webhooks {
        f.says.extend(h.lines.iter().map(|l| Says {
            signal: l.signal.clone(),
            workflow: match h.heard {
                Some(_) => format!("events {}", h.path),
                None => format!("webhook {}", h.path),
            },
            line: l.line,
        }));
    }
    fn hooks(b: &ast::Body, wf: &str, f: &mut Facts) {
        let says = b.hooks.iter().flat_map(ast::Hook::says);
        f.says.extend(says.map(|e| Says {
            signal: e.signal.clone(),
            workflow: wf.to_string(),
            line: e.line,
        }));
    }
    fn walk(steps: &[Step], wf: &str, f: &mut Facts) {
        for s in steps {
            match s {
                Step::Emit(e) => f.says.push(Says {
                    signal: e.signal.clone(),
                    workflow: wf.to_string(),
                    line: e.line,
                }),
                Step::Keep(k) => {
                    f.says.extend(k.later_signals().map(|(signal, _)| Says {
                        signal: signal.clone(),
                        workflow: wf.to_string(),
                        line: k.line,
                    }));
                }
                Step::Watch(w) => f.says.push(Says {
                    signal: w.signal.clone(),
                    workflow: wf.to_string(),
                    line: w.line,
                }),
                Step::WaitSignal(w) => f.hears.extend(w.each().map(|(signal, _)| Hears {
                    signal: signal.to_string(),
                    workflow: wf.to_string(),
                    how: "wait for signal",
                    role: None,
                    line: w.line,
                })),
                Step::For(crate::ast::For { more: Some(m), .. }) => f.hears.push(Hears {
                    signal: m.signal.clone(),
                    workflow: wf.to_string(),
                    how: "each signal",
                    role: None,
                    line: m.line,
                }),
                Step::Follow(fo) => {
                    if let Some(w) = &fo.wake {
                        f.hears.push(Hears {
                            signal: w.signal.clone(),
                            workflow: wf.to_string(),
                            how: "wake on",
                            role: None,
                            line: fo.line,
                        });
                    }
                }
                Step::Ask(a) => f.asks.extend(a.asked().map(|(role, _)| Asks {
                    workflow: wf.to_string(),
                    role: role.to_string(),
                    label: a.label.clone().unwrap_or_default(),
                    line: a.line,
                })),
                Step::Run(r) => f
                    .runs
                    .entry(wf.to_string())
                    .or_default()
                    .push(r.target.clone()),
                Step::Task(t) => {
                    let asked = t.hands.iter().flat_map(|h| h.asked());
                    f.asks.extend(asked.map(|(role, _)| Asks {
                        workflow: wf.to_string(),
                        role: role.to_string(),
                        label: format!("to speak in `{}`", t.name),
                        line: t.line,
                    }));
                    let to = t.hands.iter().flat_map(|h| &h.to);
                    for by in t.by.iter().chain(to) {
                        let v = f.agents.entry(wf.to_string()).or_default();
                        if !v.contains(&by.name) {
                            v.push(by.name.clone());
                        }
                    }
                }
                _ => {}
            }
            if let Step::Workflow(w) = s {
                hooks(&w.body, wf, f);
                walk(&w.body.steps, wf, f);
            }
            for b in s.blocks() {
                walk(b, wf, f);
            }
        }
    }
    for w in &file.workflows {
        let all = w.body.listens.iter();
        for (l, signal) in all.flat_map(|l| l.signals().map(move |s| (l, s))) {
            f.hears.push(Hears {
                signal: signal.to_string(),
                workflow: w.name.clone(),
                how: "on signal",
                role: Some(l.role.clone()),
                line: l.line,
            });
        }
        let v = f.agents.entry(w.name.clone()).or_default();
        for a in &w.body.agents {
            if !v.contains(&a.name) {
                v.push(a.name.clone());
            }
        }
        hooks(&w.body, &w.name, &mut f);
        walk(&w.body.steps, &w.name, &mut f);
        if let Some(a) = &w.body.autonomy {
            if *a == ast::Autonomy::Ask {
                f.asks.push(Asks {
                    workflow: w.name.clone(),
                    role: w
                        .body
                        .access
                        .as_ref()
                        .and_then(|x| x.decide.first().cloned())
                        .unwrap_or_default(),
                    label: "autonomy: ask".into(),
                    line: w.line,
                });
            }
        }
    }
    f
}

// ---------------------------------------------------------------------------
// The workspace, loaded

/// One member, loaded as a program.
pub struct Member {
    pub name: String,
    pub written: String,
    pub dir: PathBuf,
    pub program: Program,
    pub facts: Facts,
}

impl Member {
    /// `employees/care/main.leash:12`: where a line of this member is.
    pub fn at(&self, line: usize) -> String {
        place(&self.program, line)
    }

    /// A member with no workflow: it only holds what the others share.
    pub fn is_library(&self) -> bool {
        self.program.file.workflows.is_empty()
    }

    /// The signals this member declares itself, not the ones it `use`s.
    pub fn declares(&self) -> Vec<&SignalDecl> {
        self.program
            .file
            .signals
            .iter()
            .filter(|s| {
                !self
                    .program
                    .file
                    .borrowed
                    .iter()
                    .any(|b| b.signal && b.name == s.name)
            })
            .collect()
    }
}

pub struct Workspace {
    pub layout: Layout,
    pub members: Vec<Member>,
}

pub fn place(p: &Program, line: usize) -> String {
    format!(
        "{}:{}",
        p.files
            .get(line / FILE_SPAN)
            .or(p.files.first())
            .map(String::as_str)
            .unwrap_or(""),
        line % FILE_SPAN
    )
}

impl Workspace {
    pub fn name(&self) -> &str {
        &self.layout.decl.name
    }

    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// Every signal of the organization: who declares it, who says it, who
    /// hears it, and whether it comes from outside.
    pub fn signals(&self) -> Vec<SignalRow> {
        let outside: HashSet<&str> = self
            .layout
            .decl
            .outside
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        let mut rows: BTreeMap<String, SignalRow> = BTreeMap::new();
        for m in &self.members {
            for s in m.declares() {
                rows.insert(
                    s.name.clone(),
                    SignalRow {
                        name: s.name.clone(),
                        ty: crate::expr::type_name(&s.ty),
                        declared_in: m.name.clone(),
                        public: m.program.file.public.contains(&s.name),
                        outside: outside.contains(s.name.as_str()),
                        said_by: vec![],
                        heard_by: vec![],
                    },
                );
            }
        }
        for m in &self.members {
            for s in &m.facts.says {
                if let Some(r) = rows.get_mut(&s.signal) {
                    r.said_by.push((m.name.clone(), s.workflow.clone()));
                }
            }
            for h in &m.facts.hears {
                if let Some(r) = rows.get_mut(&h.signal) {
                    r.heard_by.push(Heard {
                        member: m.name.clone(),
                        workflow: h.workflow.clone(),
                        how: h.how,
                        role: h.role.clone(),
                    });
                }
            }
        }
        for r in rows.values_mut() {
            r.said_by.sort();
            r.said_by.dedup();
        }
        rows.into_values().collect()
    }
}

#[derive(Debug, Clone)]
pub struct Heard {
    pub member: String,
    pub workflow: String,
    pub how: &'static str,
    pub role: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SignalRow {
    pub name: String,
    pub ty: String,
    pub declared_in: String,
    pub public: bool,
    pub outside: bool,
    pub said_by: Vec<(String, String)>,
    pub heard_by: Vec<Heard>,
}

/// A workspace read and checked: every member compiles, and the members fit.
pub fn load(path: &str) -> Result<Workspace, Vec<String>> {
    let file = root_file(path).ok_or_else(|| {
        vec![format!(
            "{path}: no {FILE} here: a workspace is a folder with a `{FILE}` at its root"
        )]
    })?;
    let layout = read_layout(&file)?;
    if !layout.problems.is_empty() {
        return Err(layout.problems);
    }
    // Each member is read once for all the members that take from it.
    let _sitting = Sitting::new();
    let mut errs = vec![];
    let mut members = vec![];
    for m in &layout.members {
        match Program::load(&m.dir.to_string_lossy()) {
            Ok(program) => members.push(Member {
                name: m.name.clone(),
                written: m.written.clone(),
                dir: m.dir.clone(),
                facts: facts(&program.file),
                program,
            }),
            Err(e) => errs.extend(e),
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    let ws = Workspace { layout, members };
    let errs = ws.check();
    if errs.is_empty() {
        Ok(ws)
    } else {
        Err(errs)
    }
}

impl Workspace {
    /// What no member can know of itself.
    pub fn check(&self) -> Vec<String> {
        let mut errs = vec![];
        let ws = self.name();
        // A signal is declared once: where two members declare one, they
        // would each mean something, and the compiler could not hold them to
        // the same type.
        let mut declared: BTreeMap<&str, Vec<(&Member, &SignalDecl)>> = BTreeMap::new();
        for m in &self.members {
            for s in m.declares() {
                declared.entry(&s.name).or_default().push((m, s));
            }
        }
        for (name, who) in &declared {
            if who.len() > 1 {
                let said: Vec<String> = who
                    .iter()
                    .map(|(m, s)| {
                        format!(
                            "`{}` ({}) as {}",
                            m.name,
                            m.at(s.line),
                            crate::expr::type_name(&s.ty)
                        )
                    })
                    .collect();
                let (first, rest) = (who[0].0, &who[1..]);
                errs.push(format!(
                    "{}: signal `{name}` is declared by more than one member of workspace {ws}: {}. A signal is declared once, by one member, made `public`, and the others `use {} {{ {name} }}`{}",
                    first.at(who[0].1.line),
                    said.join(" and "),
                    first.name,
                    if rest.iter().any(|(_, s)| crate::expr::type_name(&s.ty) != crate::expr::type_name(&who[0].1.ty)) {
                        " (they do not even agree on its type)"
                    } else {
                        ""
                    }
                ));
            }
        }
        // `outside` names signals that exist.
        let outside: HashSet<&str> = self
            .layout
            .decl
            .outside
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        for (n, line) in &self.layout.decl.outside {
            if !declared.contains_key(n.as_str()) {
                let all: Vec<&str> = declared.keys().copied().collect();
                errs.push(format!(
                    "{}: `outside` lists `{n}`, and no member declares a signal of that name{} (declared: {})",
                    self.layout.at(*line),
                    crate::check::near(n, all.iter().copied()),
                    all.join(", ")
                ));
            }
        }
        // What a member hears is said by someone, or comes from outside.
        let said: HashSet<&str> = self
            .members
            .iter()
            .flat_map(|m| m.facts.says.iter().map(|s| s.signal.as_str()))
            .collect();
        for m in &self.members {
            for h in &m.facts.hears {
                if said.contains(h.signal.as_str()) || outside.contains(h.signal.as_str()) {
                    continue;
                }
                let owner = m
                    .program
                    .file
                    .borrowed
                    .iter()
                    .find(|b| b.signal && b.name == h.signal)
                    .map(|b| b.member.as_str());
                errs.push(format!(
                    "{}: member `{}`: workflow `{}` ({}) hears `{}`, and no member of workspace {ws} says it{}. A member must `emit {}`, or {} must list it in `outside: [{}]` if it comes from outside (a webhook, `leash emit`)",
                    m.at(h.line),
                    m.name,
                    h.workflow,
                    h.how,
                    h.signal,
                    match owner {
                        Some(o) => format!(" (it is declared by `{o}`)"),
                        None => String::new(),
                    },
                    h.signal,
                    shown(&self.layout.file),
                    h.signal
                ));
            }
        }
        // What a member makes public is made of what it makes public.
        for m in &self.members {
            let f = &m.program.file;
            for s in m.declares() {
                if !f.public.contains(&s.name) {
                    continue;
                }
                let mut t = vec![];
                collect_names(&s.ty, &mut t);
                made_of(f, &mut t);
                for n in t {
                    if f.type_decl(&n).is_some()
                        && !f.public.contains(&n)
                        && !f.borrowed.iter().any(|b| b.name == n)
                    {
                        errs.push(format!(
                            "{}: member `{}`: public signal `{}` is a {}, and `{n}` is not public: the members that use the signal could not read what it carries. Write `public` before `{n}`",
                            m.at(s.line),
                            m.name,
                            s.name,
                            crate::expr::type_name(&s.ty)
                        ));
                    }
                }
            }
            for l in &f.locks {
                if !l.public || f.borrowed.iter().any(|b| b.name == l.name) {
                    continue;
                }
                for (_, ty) in &l.params {
                    let mut refs = vec![];
                    collect_names(ty, &mut refs);
                    for n in refs {
                        if f.type_decl(&n).is_some()
                            && !f.public.contains(&n)
                            && !f.borrowed.iter().any(|b| b.name == n)
                        {
                            errs.push(format!(
                                "{}: member `{}`: public lock `{}` is held by its key, a `{n}`, and `{n}` is not public: write `public` before `{n}`",
                                m.at(l.line),
                                m.name,
                                l.name
                            ));
                        }
                    }
                }
            }
            for t in &f.types {
                if !f.public.contains(&t.name) || f.borrowed.iter().any(|b| b.name == t.name) {
                    continue;
                }
                let mut refs = vec![];
                for (_, ty) in t
                    .fields
                    .iter()
                    .chain(t.variants.iter().flat_map(|v| v.fields.iter()))
                {
                    collect_names(ty, &mut refs);
                }
                if let Some(is) = &t.held.is {
                    collect_names(is, &mut refs);
                }
                made_of(f, &mut refs);
                for n in refs {
                    if n != t.name
                        && !t.params.contains(&n)
                        && f.type_decl(&n).is_some()
                        && !f.public.contains(&n)
                        && !f.borrowed.iter().any(|b| b.name == n)
                    {
                        errs.push(format!(
                            "{}: member `{}`: public type `{}` is made of `{n}`, which is not public: write `public` before `{n}`",
                            m.at(t.line),
                            m.name,
                            t.name
                        ));
                    }
                }
            }
        }
        errs.extend(self.rings());
        errs
    }

    /// A ring of signals between members would begin runs without end. The
    /// compiler already refuses one inside a program; this follows the
    /// signals that cross from one member to another.
    fn rings(&self) -> Vec<String> {
        // A workflow is (member, name). It leads to the workflows that listen
        // to what it says, in any member, and to those it runs or spawns.
        let mut nodes: Vec<(usize, String)> = vec![];
        let mut index: HashMap<(usize, String), usize> = HashMap::new();
        for (i, m) in self.members.iter().enumerate() {
            for w in &m.program.file.workflows {
                index.insert((i, w.name.clone()), nodes.len());
                nodes.push((i, w.name.clone()));
            }
        }
        // (to, how, line)
        let mut edges: Vec<Vec<(usize, String, usize)>> = vec![vec![]; nodes.len()];
        for (i, m) in self.members.iter().enumerate() {
            for s in &m.facts.says {
                let Some(&from) = index.get(&(i, s.workflow.clone())) else {
                    continue;
                };
                for (j, other) in self.members.iter().enumerate() {
                    for (w, _) in other.program.file.listeners(&s.signal) {
                        if let Some(&to) = index.get(&(j, w.name.clone())) {
                            edges[from].push((to, s.signal.clone(), s.line));
                        }
                    }
                }
            }
            for (wf, targets) in &m.facts.runs {
                let Some(&from) = index.get(&(i, wf.clone())) else {
                    continue;
                };
                for t in targets {
                    if let Some(&to) = index.get(&(i, t.clone())) {
                        edges[from].push((to, String::new(), 0));
                    }
                }
            }
        }
        let mut errs = vec![];
        let mut seen_rings: HashSet<Vec<usize>> = HashSet::new();
        // 0: not yet, 1: on the path, 2: no ring through it.
        let mut state = vec![0u8; nodes.len()];
        #[allow(clippy::too_many_arguments)]
        fn go(
            at: usize,
            edges: &[Vec<(usize, String, usize)>],
            state: &mut [u8],
            path: &mut Vec<(usize, usize)>,
            rings: &mut Vec<Vec<(usize, usize)>>,
        ) {
            state[at] = 1;
            for (k, (to, _, _)) in edges[at].iter().enumerate() {
                path.push((at, k));
                match state[*to] {
                    0 => go(*to, edges, state, path, rings),
                    1 => {
                        if let Some(start) = path.iter().position(|(n, _)| n == to) {
                            rings.push(path[start..].to_vec());
                        }
                    }
                    _ => {}
                }
                path.pop();
            }
            state[at] = 2;
        }
        let mut rings = vec![];
        for n in 0..nodes.len() {
            if state[n] == 0 {
                go(n, &edges, &mut state, &mut vec![], &mut rings);
            }
        }
        for ring in rings {
            let members: HashSet<usize> = ring.iter().map(|(n, _)| nodes[*n].0).collect();
            if members.len() < 2 {
                continue;
            }
            let mut key: Vec<usize> = ring.iter().map(|(n, _)| *n).collect();
            key.sort();
            if !seen_rings.insert(key) {
                continue;
            }
            let mut parts = vec![];
            for (n, k) in &ring {
                let (mi, wf) = &nodes[*n];
                let m = &self.members[*mi];
                let (to, how, line) = &edges[*n][*k];
                let next = &nodes[*to];
                if how.is_empty() {
                    parts.push(format!(
                        "`{}.{wf}` runs `{}.{}`",
                        m.name, self.members[next.0].name, next.1
                    ));
                } else {
                    parts.push(format!(
                        "`{}.{wf}` says `{how}` ({}), which begins `{}.{}`",
                        m.name,
                        m.at(*line),
                        self.members[next.0].name,
                        next.1
                    ));
                }
            }
            let first = &nodes[ring[0].0];
            let first_line = self.members[first.0]
                .program
                .file
                .workflow(&first.1)
                .map(|w| w.line)
                .unwrap_or(0);
            errs.push(format!(
                "{}: the signals between the members of workspace {} form a ring: {}; and so on, without end. A signal that leads back to the workflow that said it would begin runs for ever",
                self.members[first.0].at(first_line),
                self.name(),
                parts.join("; ")
            ));
        }
        errs
    }

    /// Plays every member's tests.
    pub fn test(&self) -> Vec<(String, Vec<crate::TestReport>)> {
        self.members
            .iter()
            .map(|m| (m.name.clone(), m.program.test()))
            .collect()
    }
}

/// The names an expression calls or builds: the fns, rules and agents it
/// names and the records it makes. Those a member declares come with an fn
/// of it that crosses; the rest are the language's or the parameters'.
fn each_name(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Rule(n, _) | Expr::Struct(n, _) => out.push(n.clone()),
        Expr::Agent(r) => out.push(r.name.clone()),
        _ => {}
    }
    for (inner, _) in e.inner() {
        each_name(inner, out);
    }
}

/// The names of the methods an expression calls on a value, with brackets
/// or without. The language's own (`len`, `upper`) are among them, and match
/// no method a program writes, since a program's method does not take their
/// names; so are the fields it reads, which match one only when a method
/// has the name, and then it is a candidate like any other.
fn each_call(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Call(_, m, _) | Expr::Field(_, m) => out.push(m.clone()),
        _ => {}
    }
    for (inner, _) in e.inner() {
        each_call(inner, out);
    }
}

/// `Page<Order>` in a list of names becomes `Page` and `Order`: a type made
/// from one that takes types is public when what it is made of is.
fn made_of(f: &File, names: &mut Vec<String>) {
    let mut i = 0;
    while i < names.len() {
        match f.type_decl(&names[i]).and_then(|d| d.origin.clone()) {
            Some((base, args)) => {
                names.remove(i);
                names.push(base);
                args.iter().for_each(|a| collect_names(a, names));
            }
            None => i += 1,
        }
    }
}

fn collect_names(t: &Type, out: &mut Vec<String>) {
    match t {
        Type::Named(n) if !n.is_empty() => out.push(n.clone()),
        Type::List(i) | Type::Map(i) | Type::Optional(i) => collect_names(i, out),
        Type::Tuple(ts) => ts.iter().for_each(|t| collect_names(t, out)),
        _ => {}
    }
}
