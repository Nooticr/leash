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
    self, Borrowed, Expr, File, FnDecl, ImplDecl, RubricDecl, RuleDecl, SignalDecl, Step,
    TraitDecl, Type, TypeDecl, WorkspaceDecl,
};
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
        format!("{}:{line}", self.file.display())
    }
}

/// Reads the workspace file. A file that cannot be read at all is an error;
/// what is wrong with the members it lists is in `problems`.
pub fn read_layout(file: &Path) -> Result<Layout, Vec<String>> {
    let text = crate::read_source(file).map_err(|e| vec![format!("{}: {e}", file.display())])?;
    let decl = crate::parser::parse_workspace(&text).map_err(|e| {
        vec![
            match e.strip_prefix("line ").and_then(|r| r.split_once(':')) {
                Some((n, rest)) => format!("{}:{n}:{rest}", file.display()),
                None => format!("{}: {e}", file.display()),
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
                member_dir.display()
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
                .find(|m| m.dir.canonicalize().ok().as_deref() == Some(root))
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
    let root = Path::new(path)
        .canonicalize()
        .map_err(|e| format!("{path}: {e}"))?;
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
    /// An `impl` of the member, with the methods it writes. It is no name:
    /// it goes where its type goes.
    Impl(ImplDecl, Vec<FnDecl>),
}

impl Item {
    fn refs(&self) -> Vec<String> {
        let mut out = vec![];
        match self {
            Item::Type(t) => {
                t.fields.iter().for_each(|(_, ty)| walk(ty, &mut out));
                for v in &t.variants {
                    v.fields.iter().for_each(|(_, ty)| walk(ty, &mut out));
                }
            }
            Item::Signal(s) => walk(&s.ty, &mut out),
            Item::Rubric(_) => {}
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

    /// The methods its code calls (`x.label()`), by the name they are
    /// called by, each with the type of the value it is called on where an
    /// input says it (`fn f(p: Price)`, then `p.label()`); the rest is
    /// settled later, by the checker.
    fn calls(&self) -> Vec<(String, Option<Type>)> {
        let mut out = vec![];
        match self {
            Item::Fn(d) => fn_calls(d, &mut out),
            Item::Trait(t) => t.methods.iter().for_each(|d| fn_calls(d, &mut out)),
            Item::Impl(_, methods) => methods.iter().for_each(|d| fn_calls(d, &mut out)),
            Item::Rule(r) => {
                let typed: Vec<(String, Type)> = r
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone()))
                    .collect();
                each_call(&r.body, &typed, &[], &mut out);
            }
            Item::Type(_) | Item::Signal(_) | Item::Rubric(_) => {}
        }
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
fn fn_calls(d: &FnDecl, out: &mut Vec<(String, Option<Type>)>) {
    let typed: Vec<(String, Type)> = d
        .params
        .iter()
        .map(|p| (p.name.clone(), p.ty.clone()))
        .collect();
    for e in d.params.iter().filter_map(|p| p.default.as_ref()) {
        each_call(e, &[], &[], out);
    }
    let mut bound = vec![];
    for (name, e) in &d.body.lets {
        each_call(e, &typed, &bound, out);
        bound.push(name.clone());
    }
    each_call(&d.body.value, &typed, &bound, out);
}

/// A member read as its own files say it, with its `use`s not yet brought in.
struct Raw {
    file: std::rc::Rc<File>,
}

/// What one reading of a workspace keeps of its members, from the first
/// program it reads to the last: each member's files as they say it, what
/// each takes from the others, and each as its checker leaves it. Without
/// it, each member that takes from another read that member again, checked
/// it again, and worked out again what it takes, so that a workspace of n
/// members was read about n² times.
#[derive(Default)]
struct Session {
    /// How many readings are open: the outermost one forgets it all.
    depth: usize,
    /// By a member's folder.
    raw: HashMap<PathBuf, Result<std::rc::Rc<File>, String>>,
    /// By the workspace (its file, or a kept version's folder) and the member.
    gathered: HashMap<(PathBuf, String), std::rc::Rc<Gathered>>,
    /// By a member's folder.
    checked: HashMap<PathBuf, Result<std::rc::Rc<File>, String>>,
    /// The folders whose `use`s are being brought in.
    checking: Vec<PathBuf>,
}

thread_local! {
    static SESSION: std::cell::RefCell<Session> = std::cell::RefCell::new(Session::default());
}

/// While a workspace, or a program in one, is read: what is read of its
/// members is kept until the outermost reading is done.
pub(crate) struct Sitting(Option<PathBuf>);

impl Sitting {
    pub(crate) fn new() -> Self {
        Self::of(None)
    }

    /// The reading of the program in `dir`, whose `use`s are brought in.
    fn of(dir: Option<PathBuf>) -> Self {
        SESSION.with(|s| {
            let mut s = s.borrow_mut();
            s.depth += 1;
            if let Some(d) = &dir {
                s.checking.push(d.clone());
            }
        });
        Sitting(dir)
    }
}

impl Drop for Sitting {
    fn drop(&mut self) {
        SESSION.with(|s| {
            let mut s = s.borrow_mut();
            if let Some(d) = &self.0 {
                if let Some(at) = s.checking.iter().rposition(|x| x == d) {
                    s.checking.remove(at);
                }
            }
            s.depth -= 1;
            if s.depth == 0 {
                *s = Session::default();
            }
        });
    }
}

fn canonical(dir: &Path) -> PathBuf {
    dir.canonicalize().unwrap_or(dir.to_path_buf())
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
}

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
                        .map(|m| std::rc::Rc::new(m.file))
                        .map_err(|errs| errs.first().cloned().unwrap_or_default());
                        SESSION.with(|s| {
                            let mut s = s.borrow_mut();
                            if s.depth > 0 {
                                s.raw.insert(dir, read.clone());
                            }
                        });
                        read
                    });
                    read.map(|file| Raw { file })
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

    /// Whether two members use each other, by way of others or not.
    fn one_ring(&mut self, a: &str, b: &str) -> bool {
        a == b || (self.reach(a).contains(b) && self.reach(b).contains(a))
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
        };
        for (m, _) in &files {
            self.ring.remove(m);
        }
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

    /// Each method `member` has (`Text.shout`), by the `impl` that gives it:
    /// the member that writes it and its place there.
    fn homes(&mut self, member: &str) -> HashMap<String, (String, usize)> {
        let traits = self.traits_of(member);
        let traits: Vec<&TraitDecl> = traits.iter().collect();
        let mut out = HashMap::new();
        for (o, k, i) in self.impls_of(member) {
            for m in gives(&i, &traits) {
                out.entry(ast::method_name(&i.of, &m))
                    .or_insert((o.clone(), k));
            }
        }
        out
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

/// A member's program as the checker leaves it, with each method call
/// settled; none while its own `use`s are being brought in further out.
/// Asked only of a member outside the ring of the one asking (`gather`
/// reads a ring by names alone), so what it answers does not depend on
/// which program was read first.
fn checked(dir: &Path) -> Option<Result<std::rc::Rc<File>, String>> {
    let dir = canonical(dir);
    if let Some(done) = SESSION.with(|s| s.borrow().checked.get(&dir).cloned()) {
        return Some(done);
    }
    if SESSION.with(|s| s.borrow().checking.contains(&dir)) {
        return None;
    }
    let done = crate::aside(|| {
        let mut m = crate::merge(&dir.to_string_lossy(), false)?;
        let errs = crate::verify(&mut m.file);
        if errs.is_empty() {
            Ok(m.file)
        } else {
            Err(errs.iter().map(|e| crate::locate(e, &m.files)).collect())
        }
    })
    .map(std::rc::Rc::new)
    .map_err(|errs: Vec<String>| errs.first().cloned().unwrap_or_default());
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        if s.depth > 0 {
            s.checked.insert(dir, done.clone());
        }
    });
    Some(done)
}

/// The methods the code named `wanted` of a member calls, as its checker
/// settled them, by the name each goes by (`Text.shout`). An `fn` that takes
/// types is followed through each type its member writes it out for. None
/// when the checker cannot say: the member does not check, or the code is
/// written out for no type there.
fn calls_of(dir: &Path, wanted: &[String]) -> Option<Vec<String>> {
    let file = checked(dir)?.ok()?;
    let fns: HashMap<&str, &FnDecl> = file.fns.iter().map(|d| (d.name.as_str(), d)).collect();
    let rules: HashMap<&str, &RuleDecl> = file.rules.iter().map(|r| (r.name.as_str(), r)).collect();
    let mut todo: Vec<String> = vec![];
    for w in wanted {
        let generic = fns.get(w.as_str()).is_some_and(|d| !d.generics.is_empty());
        if generic {
            let written: Vec<String> = fns
                .keys()
                .filter(|n| n.starts_with(&format!("{w}<")))
                .map(|n| n.to_string())
                .collect();
            // Written out for no type: what it calls is settled only where
            // it is used.
            if written.is_empty() {
                return None;
            }
            todo.extend(written);
        } else if fns.contains_key(w.as_str()) || rules.contains_key(w.as_str()) {
            todo.push(w.clone());
        } else {
            return None;
        }
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    while let Some(n) = todo.pop() {
        if !seen.insert(n.clone()) {
            continue;
        }
        let mut named = vec![];
        if let Some(d) = fns.get(n.as_str()) {
            if let Some(m) = &d.method {
                out.push(ast::method_name(&m.of, &m.name));
            }
            for e in d.params.iter().filter_map(|p| p.default.as_ref()) {
                each_name(e, &mut named);
            }
            each_name(&d.body.value, &mut named);
            for (_, e) in &d.body.lets {
                each_name(e, &mut named);
            }
        } else if let Some(r) = rules.get(n.as_str()) {
            each_name(&r.body, &mut named);
        }
        todo.extend(
            named
                .into_iter()
                .filter(|x| fns.contains_key(x.as_str()) || rules.contains_key(x.as_str())),
        );
    }
    out.sort();
    out.dedup();
    Some(out)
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
    let _sitting = Sitting::of(
        at.me
            .as_ref()
            .and_then(|m| at.dirs.get(m))
            .map(|d| canonical(d)),
    );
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
    for (name, (owner, item, line)) in taken {
        let signal = matches!(item, Item::Signal(_));
        match item {
            Item::Type(mut t) => {
                let mut said = t.clone();
                said.line = 0;
                said.variants.iter_mut().for_each(|v| v.line = 0);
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
        methods.iter_mut().for_each(|d| d.line = line);
        file.impls.push(decl);
        file.fns.extend(methods);
    }
    Ok(plan)
}

/// The code that crossed: its member, the names it goes by there, the
/// methods it calls as written, what it names, and the line of the `use` it
/// came by.
type Code = (
    String,
    Vec<String>,
    Vec<(String, Option<Type>)>,
    Vec<String>,
    usize,
);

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
    /// Each `impl` offered: whether it is needed (settled by a checker, or
    /// with its type or its trait), or only a candidate.
    pushed: HashMap<ImplKey, bool>,
    /// The candidates: found by a call's name (and an input's type when it
    /// says one) where no checker says which `impl` the call needs. Each
    /// with the line of the `use` it came by.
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

    fn holds_impl(&self, owner: &str, decl: &ImplDecl) -> bool {
        self.alone
            && self.me == Some(owner)
            && self.file.impls.iter().any(|i| {
                i.of == decl.of && i.by_trait == decl.by_trait && i.methods == decl.methods
            })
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
/// What its `use`s name, what that is made of and calls, and the `impl`s it
/// needs are firm: taken, or refused when they cannot be. Where no checker
/// says which `impl` a call needs (in a ring, or from a member that does not
/// check), an `impl` found by the call's name is only a candidate. It is
/// kept when it and all it drags in cross; otherwise it is left out, and
/// what it would have dragged in with it. A candidate is left out without a
/// word only when no other method of its type and name is there to take its
/// place: a call that needed it then fails at the call, saying why. When one
/// is (another member's, or the program's own), the program is refused as it
/// would be if a checker had said the call needs the candidate: a ring or a
/// member that does not check never gives a call another meaning.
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
                    let public = reader
                        .raw(&owner)
                        .is_ok_and(|r| r.file.public.iter().any(|p| p == name));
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
    // offer more.
    let mut decided: HashSet<ImplKey> = HashSet::new();
    let mut left: BTreeMap<ImplKey, (ImplDecl, String, usize)> = BTreeMap::new();
    while st.errs.is_empty() && clashes(&taker, &st).is_empty() {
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
        for ((o, k), line) in fresh {
            decided.insert((o.clone(), k));
            let Some((decl, methods)) = impl_at(reader, &o, k) else {
                continue;
            };
            let item = Item::Impl(decl.clone(), methods);
            let why = match closed(reader, &o, &item, line).into_iter().next() {
                Some(why) => Some(why),
                None => {
                    let mut trial = st.clone();
                    close(
                        reader,
                        &taker,
                        &mut trial,
                        vec![Work::Impl(o.clone(), k, line)],
                    );
                    let mut errs = trial.errs.clone();
                    errs.extend(clashes(&taker, &trial));
                    errs.into_iter().next()
                }
            };
            match why {
                Some(why) => {
                    left.insert((o, k), (decl, why, line));
                }
                None => keep.push(Work::Impl(o, k, line)),
            }
        }
        // Each tried alone: two kept candidates whose dependencies clash
        // with each other are refused below, as needed code would be.
        close(reader, &taker, &mut st, keep);
    }
    // One needed after all is not left out.
    left.retain(|k, _| !st.impls.contains_key(k));
    st.errs.extend(clashes(&taker, &st));
    let traits = traits_here(&taker, &st);
    let mine = mine(&taker, &traits);
    // A candidate left out with another method of its type and name there
    // to take its place: refused, as it would be if a checker had said the
    // call needs it.
    // The methods each gives, a candidate's by its own member's traits:
    // its trait may not have come, and the code calls those methods all
    // the same.
    let mut names: BTreeMap<ImplKey, Vec<String>> = BTreeMap::new();
    for ((owner, k), (decl, _, _)) in &left {
        let theirs = reader.traits_of(owner);
        let theirs: Vec<&TraitDecl> = theirs.iter().collect();
        names.insert((owner.clone(), *k), gives(decl, &theirs));
    }
    for (key, (decl, _, _)) in &st.impls {
        names.insert(key.clone(), gives(decl, &traits));
    }
    let of = |key: &ImplKey| -> &str {
        st.impls
            .get(key)
            .map(|(d, _, _)| d)
            .or(left.get(key).map(|(d, _, _)| d))
            .map_or("", |d| d.of.as_str())
    };
    let mut refused = vec![];
    for (at, (decl, _, line)) in &left {
        let (owner, k) = at;
        for called in &names[at] {
            for (other_at, theirs) in &names {
                if other_at == at || of(other_at) != decl.of || !theirs.contains(called) {
                    continue;
                }
                let (other, j) = other_at;
                let (first, second) = if (other, *j) < (owner, *k) {
                    (other, owner)
                } else {
                    (owner, other)
                };
                refused.push(if first == second {
                    format!(
                        "line {line}: `{owner}` gives `{}` a method `{called}` twice, by two of its `impl`s, and this program takes both: a type has one method of a name",
                        decl.of
                    )
                } else {
                    format!(
                        "line {line}: `{first}` and `{second}` each give `{}` a method `{called}`, and this program takes both with what it uses: a type has one method of a name, so only one of them may",
                        decl.of
                    )
                });
            }
            if mine.contains(&(decl.of.clone(), called.clone())) {
                refused.push(format!(
                    "line {line}: `{owner}` gives `{}` a method `{called}`, which comes with what this program takes from it, and this program writes another `{called}` for `{0}`: a type has one method of a name, so rename this program's or drop it",
                    decl.of
                ));
            }
        }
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
    st.errs.extend(refused);
    Gathered {
        taken: st.taken,
        impls: st.impls,
        applied: st.applied,
        errs: st.errs,
        left,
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

/// The methods the program writes itself, by type and name.
fn mine(taker: &Taker, traits: &[&TraitDecl]) -> HashSet<(String, String)> {
    taker
        .file
        .impls
        .iter()
        .flat_map(|i| gives(i, traits).into_iter().map(|m| (i.of.clone(), m)))
        .collect()
}

/// A type has one method of a name, wherever its methods come from: those
/// an `impl` writes, and those its trait writes out that it leaves to the
/// trait. What the `impl`s taken give twice, or give that the program
/// writes itself.
fn clashes(taker: &Taker, st: &Found) -> Vec<String> {
    let traits = traits_here(taker, st);
    let mine = mine(taker, &traits);
    let mut errs = vec![];
    let mut given: BTreeMap<(String, String), String> = BTreeMap::new();
    for ((owner, _), (decl, _, line)) in &st.impls {
        for called in gives(decl, &traits) {
            let key = (decl.of.clone(), called.clone());
            match given.get(&key) {
                Some(other) if other != owner => errs.push(format!(
                    "line {line}: `{other}` and `{owner}` each give `{}` a method `{called}`, and this program takes both with what it uses: a type has one method of a name, so only one of them may",
                    decl.of
                )),
                Some(_) => errs.push(format!(
                    "line {line}: `{owner}` gives `{}` a method `{called}` twice, by two of its `impl`s, and this program takes both: a type has one method of a name",
                    decl.of
                )),
                None => {
                    given.insert(key.clone(), owner.clone());
                }
            }
            if mine.contains(&key) {
                errs.push(format!(
                    "line {line}: `{owner}` gives `{}` a method `{called}`, which comes with what this program takes from it, and this program writes another `{called}` for `{0}`: a type has one method of a name, so rename this program's or drop it",
                    decl.of
                ));
            }
        }
    }
    errs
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
                    if taker.own.contains(&name) {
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
                    if taker.holds_impl(&owner, &decl) {
                        continue;
                    }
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
            let wanted: Vec<String> = match &item {
                Item::Fn(d) => vec![d.name.clone()],
                Item::Rule(r) => vec![r.name.clone()],
                Item::Impl(_, methods) => methods.iter().map(|d| d.name.clone()).collect(),
                _ => vec![],
            };
            let calls = item.calls();
            if !calls.is_empty() || !named.is_empty() {
                st.code.push((owner, wanted, calls, named, line));
            }
        }
        // Of a type the member does not declare, an `impl` comes when that
        // type is here anyway (`here`): with the code that calls its
        // methods, as the member's own checker settled them, and with its
        // trait when that is taken. An impl the member has through its own
        // `use`s comes the same way, from the member that writes it.
        let mut more: Vec<Work> = vec![];
        let code = std::mem::take(&mut st.code);
        for (owner, wanted, calls, named, line) in &code {
            let asked: HashSet<String> = named
                .iter()
                .flat_map(|n| match st.taken.get(n) {
                    Some((_, Item::Trait(t), _)) => vec![t.name.clone()],
                    Some((_, Item::Fn(d), _)) => d
                        .generics
                        .iter()
                        .flat_map(|g| g.bounds.iter().cloned())
                        .collect(),
                    _ => vec![],
                })
                .collect();
            // The checker is asked only of code that calls methods of the
            // program's own or asks for a trait: which `impl`s it needs
            // depends on what it settles. Code that only calls fns needs
            // none, and a member that does not check for a reason of its own
            // takes nothing from the code that does not.
            let needs = calls
                .iter()
                .any(|(m, _)| !crate::generic::language_method(m))
                || !asked.is_empty();
            if !needs {
                continue;
            }
            // In a ring, what a member's checker settles depends on what the
            // ring takes, which is what is being worked out: a ring is read
            // by the calls as written.
            let in_ring = taker.me.is_some_and(|me| reader.one_ring(me, owner));
            let settled = match reader.at.dirs.get(owner) {
                Some(dir) if !wanted.is_empty() && !in_ring => calls_of(dir, wanted),
                _ => None,
            };
            if let Some(methods) = settled {
                let homes = reader.homes(owner);
                for m in methods {
                    let Some((o, k)) = homes.get(&m).cloned() else {
                        continue;
                    };
                    if st.pushed.get(&(o.clone(), k)) == Some(&true) {
                        continue;
                    }
                    let Ok(raw) = reader.raw(&o) else { continue };
                    let Some(i) = raw.file.impls.get(k).cloned() else {
                        continue;
                    };
                    if here(reader, taker, st, &o, &i) {
                        offer(taker, st, &mut more, o, k, *line, true);
                    }
                }
                continue;
            }
            // Where the checker cannot say (a ring, a member that does not
            // check, an `fn` that takes types written out for none), the
            // calls as written: a method of that name, of the type an input
            // says when it says one, and the traits the code asks for.
            let applied_there = reader
                .raw(owner)
                .map(|r| r.file.applied.clone())
                .unwrap_or_default();
            let traits = reader.traits_of(owner);
            for (o, k, i) in reader.impls_of(owner) {
                if st.pushed.contains_key(&(o.clone(), k)) || !here(reader, taker, st, &o, &i) {
                    continue;
                }
                // A trait's method that the `impl` leaves to the
                // trait is called by its name all the same.
                let mut names = i.methods.clone();
                if let Some(t) = traits.iter().find(|t| Some(&t.name) == i.by_trait.as_ref()) {
                    names.extend(t.methods.iter().map(|m| m.name.clone()));
                }
                let called = calls.iter().any(|(m, on)| {
                    names.contains(m)
                        && on
                            .as_ref()
                            .and_then(|t| looked_up_as(t, &applied_there))
                            .is_none_or(|of| of == i.of)
                });
                let answers = i.by_trait.as_ref().is_some_and(|t| asked.contains(t));
                // Found by a name, not settled: a candidate.
                if called || answers {
                    offer(taker, st, &mut more, o, k, *line, false);
                }
            }
        }
        st.code = code;
        let traits: Vec<(String, String, usize)> = st
            .taken
            .iter()
            .filter(|(_, (_, it, _))| matches!(it, Item::Trait(_)))
            .map(|(n, (o, _, l))| (n.clone(), o.clone(), *l))
            .collect();
        for (name, owner, line) in traits {
            for (o, k, i) in reader.impls_of(&owner) {
                if i.by_trait.as_deref() == Some(name.as_str())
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
        .collect();
    format!(
        "line {line}: `use {member} {{ {name} }}`: member `{member}` declares no signal, type, rubric, fn, rule or trait `{name}`{} (it makes public: {})",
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
        Item::Type(_) | Item::Signal(_) | Item::Rubric(_) => {}
    }
    errs
}

/// The files of the members a program uses, as a kept version holds them:
/// where each goes in the version's folder, and what it holds. A version is
/// then read back without the workspace, and with the interfaces it began on.
pub(crate) fn vendored(program: &Program) -> Result<Vec<(String, Vec<u8>)>, String> {
    if program.file.uses.is_empty() {
        return Ok(vec![]);
    }
    let root = program
        .root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", program.root.display()))?;
    let at = locate_members(&root)?.ok_or("the program is not in a workspace any more")?;
    let _sitting = Sitting::new();
    let mut reader = Reader::new(&at);
    let mut todo: Vec<String> = program.file.uses.iter().map(|u| u.member.clone()).collect();
    let mut done: HashSet<String> = HashSet::new();
    let mut out = vec![];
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
            .canonicalize()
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
    fn walk(steps: &[Step], wf: &str, f: &mut Facts) {
        for s in steps {
            match s {
                Step::Emit(e) => f.says.push(Says {
                    signal: e.signal.clone(),
                    workflow: wf.to_string(),
                    line: e.line,
                }),
                Step::Watch(w) => f.says.push(Says {
                    signal: w.signal.clone(),
                    workflow: wf.to_string(),
                    line: w.line,
                }),
                Step::WaitSignal(w) => f.hears.push(Hears {
                    signal: w.signal.clone(),
                    workflow: wf.to_string(),
                    how: "wait for signal",
                    role: None,
                    line: w.line,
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
                Step::Ask(a) => f.asks.push(Asks {
                    workflow: wf.to_string(),
                    role: a.role.clone(),
                    label: a.label.clone().unwrap_or_default(),
                    line: a.line,
                }),
                Step::Run(r) => f
                    .runs
                    .entry(wf.to_string())
                    .or_default()
                    .push(r.target.clone()),
                Step::Task(t) => {
                    if let Some(by) = &t.by {
                        let v = f.agents.entry(wf.to_string()).or_default();
                        if !v.contains(&by.name) {
                            v.push(by.name.clone());
                        }
                    }
                }
                _ => {}
            }
            if let Step::Workflow(w) = s {
                walk(&w.body.steps, wf, f);
            }
            for b in s.blocks() {
                walk(b, wf, f);
            }
        }
    }
    for w in &file.workflows {
        for l in &w.body.listens {
            f.hears.push(Hears {
                signal: l.signal.clone(),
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
                    self.layout.file.display(),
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

/// The methods an expression calls on a value, each with the type of that
/// value when it is an input (`typed`) that no name given since (`bound`)
/// hides. The language's own (`len`, `upper`) are among them, and match no
/// method a program writes, since a program's method does not take their
/// names.
fn each_call(
    e: &Expr,
    typed: &[(String, Type)],
    bound: &[String],
    out: &mut Vec<(String, Option<Type>)>,
) {
    if let Expr::Call(on, m, _) = e {
        let ty = match on.as_ref() {
            Expr::Var(v) if !bound.contains(v) => {
                typed.iter().find(|(n, _)| n == v).map(|(_, t)| t.clone())
            }
            _ => None,
        };
        out.push((m.clone(), ty));
    }
    for (inner, names) in e.inner() {
        let mut more = bound.to_vec();
        more.extend(names);
        each_call(inner, typed, &more, out);
    }
}

/// The type an `impl` of it is looked up under (`Order`, `Page`, `Text`),
/// when the type says which: not `Self`, nor a type an `fn` takes.
fn looked_up_as(t: &Type, applied: &ast::Applied) -> Option<String> {
    match t {
        Type::Named(n) if n == "Self" || n.is_empty() => None,
        Type::Named(n) => Some(applied.get(n).map_or(n.clone(), |(base, _)| base.clone())),
        Type::Param(_) => None,
        other => Some(crate::expr::type_name(other)),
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
