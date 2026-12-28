use crate::ast::*;
use crate::lexer::{lex, Tok, Token, CLOSE, OPEN};
use serde_json::Value;
use std::collections::HashSet;

mod branches;
pub(crate) mod habits;
mod image;
mod kept;
mod recover;
mod sandbox;

pub use recover::parse_whole;

/// What is said of an `await` and of `calls` when what they are of is not
/// there.
const AWAITS_NONE: &str = "`await` with nothing started";
const LISTEN: &str = "listen timeout 7d { on order_placed -> o { ... }  until signal closed -> c }";
pub(crate) const AROUND: &str =
    "around call when step.name != \"clock.now\" { run told(\"begins\", step.name)  proceed  run told(\"ended\", step.name) }";
pub(crate) const STAGES: &str =
    "stages { draft { ... go to review(text: text) }  review(text: Text) { ... } }";
const CALLS_NONE: &str = "`calls` is what every `call` of this workflow does, and it has none";

pub type PResult<T> = Result<T, String>;

pub struct Parser<'s> {
    src: &'s str,
    toks: Vec<Token>,
    pos: usize,
    /// Added to token lines when parsing an expression inside a string.
    line_off: usize,
    /// The tokens of what the program only says of itself (`version:`,
    /// `tags:`, `metadata:`, `program ... { }`): no part of what a step is.
    aside: Vec<std::ops::Range<usize>>,
    /// Blocks (`for`, `if`, `repeat`, workflow-level `ensure`) seen so far in
    /// the workflow being read.
    blocks: usize,
    /// How many steps have said something of themselves that they do not
    /// carry (`with metadata`).
    noted: usize,
    /// `explore: N` and `pick: "..."` of the task just read, if it had them.
    explore: (Option<i64>, Option<String>),
    /// `explore: 3 at least 1`: how many of them have to pass.
    explore_least: Option<i64>,
    /// `note: Text = task draft { ... }`: what the task about to be read
    /// hands in, said before it.
    named: Option<(String, Type)>,
    /// Where that began: the name of the result is part of what the task is.
    named_at: Option<usize>,
    /// A step asked the hub for a model: the file gets its `huggingface` set.
    uses_hub: bool,
    /// The hidden name of the `else if` about to be read, when the chain it
    /// belongs to has a name on its left.
    chained: Option<String>,
    /// How many ways of a `race` the steps being read stand in.
    racing: usize,
    /// The value being read stands before a block: `if move == Closing { ... }`.
    heads: bool,
    /// The full name of each name, in a module (`workflows::email`).
    resolve: Option<&'s Resolve<'s>>,
    /// What the code in each string's braces may not resolve.
    str_locals: StrLocals,
    /// Those of the string read last.
    last_str: Option<std::rc::Rc<std::collections::HashSet<String>>>,
    /// The types the declaration being read takes (`<T, U>`), by name.
    type_params: Vec<String>,
    /// What `Self` is, inside a `trait` or an `impl`.
    self_ty: Option<Type>,
    /// The types made from a type that takes types, as they are written.
    applied: Applied,
    /// The program declares a type named `Money`: the name is that type's.
    own_money: bool,
    own_duration: bool,
    own_secret: bool,
    own_json: bool,
    /// The same of `Number`.
    own_number: bool,
    /// Whether `work(...)` is a function, a rule or an agent of the program,
    /// and not what the agent of a task did.
    own_work: std::cell::OnceCell<bool>,
    /// The same for `received`.
    own_received: std::cell::OnceCell<bool>,
    /// The named policies used: `on fail as patient`.
    used_failures: std::collections::BTreeSet<String>,
    /// The tasks whose work is read: `work(triage)`.
    asked: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// `person: clerk(handler)`, of the workflow being read, and those of the
    /// ones around it.
    persons: Vec<(String, Vec<AskedOf>, usize)>,
    /// Steps a step stood for more than one of (`let (a, b) = ...`): those
    /// after the first, for whoever gathers the steps.
    queued: Vec<Step>,
    /// What the workflows being read hand back, innermost last, and how
    /// many `return task "..."` the innermost has had: each is a task with
    /// a name of its own.
    out_types: Vec<Type>,
    /// The workflows being read, innermost last: the name, the inputs, and
    /// whether it stands on its own (what `begin again` begins).
    inside: Vec<(String, Vec<String>, bool)>,
    returned: usize,
    /// `run x() -> r { on fail { skip } }`: the results that may be none
    /// because what gives them failed (`work(r).failed` says why).
    gone: HashSet<String>,
    /// Where the last value read ended: what follows it on its line, when
    /// nothing can, was meant to go on with it.
    value_end: usize,
    /// Where the text read last begins in the source: the values written in
    /// it are found again from there.
    str_at: usize,
    /// The source is a value written inside a text, between its braces.
    in_text: bool,
    /// How deep what is read now is, in levels ([`DEEPEST`]).
    deep: std::cell::Cell<usize>,
    /// How many levels what was last read has under it.
    tall: std::cell::Cell<usize>,
    /// How many of the levels it is in are blocks'.
    in_blocks: std::cell::Cell<usize>,
    /// Where the `*` of a `wait n * 30s` stands, while its `n` is read.
    nap_unit: Option<usize>,
    /// Where the `=>` of an arm stands, while the condition before it is
    /// read: `"regular" if sum < 100 EUR => 2`.
    arrow: Option<usize>,
    /// The tokens of the whole file, when some were taken out to read on
    /// after an error: what they declare is still declared.
    whole: Option<std::rc::Rc<Vec<Token>>>,
}

/// The name `lead?.company` gives the lead while it reads its field: one
/// no program can write.
pub const MAYBE: &str = "\u{b7}it";

/// What a name in a module stands for: its full path, when it has one.
pub type Resolve<'r> = dyn Fn(&str, usize) -> Option<String> + 'r;

/// Paths joined into names, and each name given its full path.
/// What a string's `{...}` may not resolve: the names its item binds itself,
/// by where the string's token starts in the source. Not by its index: the
/// parser later takes tokens out (a task's inputs) and puts some in (`main`).
type StrLocals = std::collections::HashMap<usize, std::rc::Rc<std::collections::HashSet<String>>>;

/// `hidden`: names bound by the item around the code being read (the code
/// inside a string's braces), which stay its own.
fn named(
    toks: Vec<Token>,
    resolve: Option<&Resolve<'_>>,
    hidden: &std::collections::HashSet<String>,
) -> (Vec<Token>, StrLocals) {
    named_seen(toks, resolve, hidden, None)
}

/// What the naming of a file made of one of its tokens: for an editor,
/// which asks what a name stands for and where else it is written.
/// A model of the hub, as it is written where a model is named.
struct HubModel {
    kind: crate::catalogue::Kind,
    repo: String,
    file: String,
    with: Option<String>,
    serve: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Seen {
    /// The token as it is written.
    pub tok: Token,
    /// The declaration it names, by its full path (`m::Outcome::Sent` when
    /// a shape is said with its enum).
    pub full: Option<String>,
    /// The item of the file it is part of.
    pub block: usize,
    /// It is the name a declaration gives.
    pub declares: bool,
    /// It is where its item binds a name (`let x`, `for x in`, `x =>`).
    pub binds: bool,
    /// It reads a name its item binds.
    pub local: bool,
    /// Inside a string: the name is bound by the item around the string.
    pub outer: bool,
}

/// A run of tokens read together: a file, or the code between the braces
/// of one of its strings (`within`: which token of the file that string is).
#[derive(Debug, Clone)]
pub struct Stretch {
    pub toks: Vec<Seen>,
    pub within: Option<usize>,
}

/// Every name of a file and what it stands for, the code inside its
/// strings included, placed where it is written.
pub fn mentions(src: &str, resolve: &Resolve<'_>) -> Vec<Stretch> {
    let Ok(lexed) = lex(src) else {
        return vec![];
    };
    let mut seen = vec![];
    let (_, strs) = named_seen(lexed, Some(resolve), &Default::default(), Some(&mut seen));
    let mut out = vec![Stretch {
        toks: seen.clone(),
        within: None,
    }];
    for (i, s) in seen.iter().enumerate() {
        if !matches!(s.tok.tok, Tok::Str(_)) || s.tok.end < s.tok.start + 2 {
            continue;
        }
        let hidden = strs.get(&s.tok.start).cloned().unwrap_or_default();
        let base = s.tok.start + 1;
        let body = &src[base..s.tok.end - 1];
        let b = body.as_bytes();
        let mut k = 0;
        while k < b.len() {
            match b[k] {
                b'\\' => k += 2,
                b'{' => {
                    let Some(j) = closing(&body[k..]) else {
                        break;
                    };
                    let at = base + k + 1;
                    if let Ok(toks) = lex(&body[k + 1..k + j]) {
                        let mut inner = vec![];
                        named_seen(toks, Some(resolve), &hidden, Some(&mut inner));
                        let lines = src[s.tok.start..at].matches('\n').count();
                        for t in &mut inner {
                            t.tok.start += at;
                            t.tok.end += at;
                            t.tok.line += s.tok.line + lines - 1;
                        }
                        out.push(Stretch {
                            toks: inner,
                            within: Some(i),
                        });
                    }
                    k += j + 1;
                }
                _ => k += 1,
            }
        }
    }
    out
}

fn named_seen(
    toks: Vec<Token>,
    resolve: Option<&Resolve<'_>>,
    hidden: &std::collections::HashSet<String>,
    mut seen: Option<&mut Vec<Seen>>,
) -> (Vec<Token>, StrLocals) {
    let mut toks = crate::lexer::join_paths(toks);
    crate::brings::rename(&mut toks);
    let Some(resolve) = resolve else {
        return (toks, Default::default());
    };
    let written = if seen.is_some() { toks.clone() } else { vec![] };
    let mut binds = vec![false; toks.len()];
    let ident = |t: Option<&Token>| match t.map(|t| &t.tok) {
        Some(Tok::Ident(n)) => Some(n.clone()),
        _ => None,
    };
    let sym =
        |t: Option<&Token>, s: &str| matches!(t.map(|t| &t.tok), Some(Tok::Sym(x)) if *x == s);
    // Where the file declares something: the name after `workflow`, `type`,
    // ..., and at the top of the file only, after `task` or `let`, or `main`.
    let mut declares = vec![false; toks.len()];
    // Each top-level item of the file is a block: its header and its body.
    // What a block binds for itself (inputs, results, `let`, `for`, `=>`,
    // `run ... -> name`, keys) is its own, and hides a declaration of the
    // same name only inside that block, and only where a value is read.
    let mut block = vec![0usize; toks.len()];
    let mut locals: std::collections::HashSet<(usize, String)> = Default::default();
    let mut depth = 0i32;
    let mut parens = 0i32;
    let mut squares = 0i32;
    let mut current = 0usize;
    for (i, slot) in declares.iter_mut().enumerate() {
        block[i] = current;
        if sym(toks.get(i), "(") {
            parens += 1;
        } else if sym(toks.get(i), ")") {
            parens -= 1;
        }
        if sym(toks.get(i), "[") {
            squares += 1;
        } else if sym(toks.get(i), "]") {
            squares -= 1;
        }
        if sym(toks.get(i), "{") {
            depth += 1;
        } else if sym(toks.get(i), "}") {
            depth -= 1;
            // An item written after `=` goes on past a brace that closes
            // inside it: `= if n > 0 { a } else { b }`, `= [Lead { ... },
            // other]`, `= Lead { ... }.label()`.
            let goes_on = parens > 0
                || squares > 0
                || ident(toks.get(i + 1)).as_deref() == Some("else")
                || matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Sym(s)) if *s != "}");
            if depth == 0 && !goes_on {
                current += 1;
            }
        }
        // `let (a, b) = ...`, `for (a, b) in ...`, `(a, b) => ...`, `(0, name)
        // if name != "" => ...`: the names a tuple is taken apart into are
        // the item's own.
        if sym(toks.get(i), "(") {
            let taken = i > 0 && matches!(ident(toks.get(i - 1)).as_deref(), Some("let" | "for"));
            let called =
                i > 0 && !taken && (ident(toks.get(i - 1)).is_some() || sym(toks.get(i - 1), ")"));
            let mut k = i;
            let mut d = 0i32;
            while k < toks.len() {
                if sym(toks.get(k), "(") {
                    d += 1;
                } else if sym(toks.get(k), ")") {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                k += 1;
            }
            if taken || (!called && arm_follows(&toks, k + 1)) {
                #[allow(clippy::needless_range_loop)]
                for j in i + 1..k {
                    if let Some(n) = ident(toks.get(j)) {
                        let small = n.chars().next().is_some_and(|c| !c.is_uppercase());
                        if small
                            && !n.contains("::")
                            && !sym(toks.get(j + 1), ":")
                            && !sym(toks.get(j + 1), "(")
                        {
                            locals.insert((block[i], n));
                            binds[j] = true;
                        }
                    }
                }
            }
        }
        let Some(name) = ident(toks.get(i)) else {
            continue;
        };
        // An item with no braces of its own (`rule r(x: T) = ...`, `type K
        // = "a" | "b"`, `let m = ...`) ends where the next item begins: what
        // it binds stays with it.
        // Where an item can begin: outside any brace and bracket, not a
        // field (`e.signal`), not an input (`rule ok(n: Int, team: Int)`).
        // An item is a keyword followed by what it declares (a name, a
        // string, a brace, `main(`), where no value is awaited: after an
        // operator, `=`, `(` or `,`, the same word is a value
        // (`= n > team`, `&&\n  team > crew`).
        let awaits_value = i > 0
            && matches!(&toks[i - 1].tok, Tok::Sym(s) if matches!(*s,
                "=" | "==" | "!=" | ">" | "<" | ">=" | "<=" | "&&" | "||" | "+" | "-"
                    | "*" | "/" | "%" | "!" | "->" | "=>" | "(" | "," | "[" | "|"));
        let declares_next = matches!(
            toks.get(i + 1).map(|t| &t.tok),
            Some(Tok::Ident(_)) | Some(Tok::Str(_))
        ) || sym(toks.get(i + 1), "{")
            || (name == "main" && sym(toks.get(i + 1), "("));
        if depth == 0
            && parens == 0
            && !awaits_value
            && declares_next
            && !(i > 0 && sym(toks.get(i - 1), "."))
            && !sym(toks.get(i + 1), ":")
            && matches!(
                name.as_str(),
                "workflow"
                    | "agent"
                    | "type"
                    | "rule"
                    | "fn"
                    | "enum"
                    | "tools"
                    | "api"
                    | "db"
                    | "signal"
                    | "handlers"
                    | "trait"
                    | "impl"
                    | "task"
                    | "let"
                    | "main"
                    | "test"
                    | "use"
                    | "policy"
                    | "team"
                    | "import"
                    | "public"
                    | "private"
            )
            && !(i > 0
                && matches!(
                    ident(toks.get(i - 1)).as_deref(),
                    Some("public" | "private")
                ))
        {
            current += 1;
            block[i] = current;
        }
        let before = if i > 0 { ident(toks.get(i - 1)) } else { None };
        let kw = before.as_deref().unwrap_or("");
        let opens =
            sym(toks.get(i + 1), "{") || sym(toks.get(i + 1), "(") || sym(toks.get(i + 1), "->");
        // A method (an `fn` inside an `impl` or a `trait`) is its type's:
        // it is not a name of the module.
        let declared = matches!(
            kw,
            "workflow"
                | "agent"
                | "type"
                | "rule"
                | "enum"
                | "tools"
                | "api"
                | "db"
                | "signal"
                | "handlers"
        ) || (depth == 0 && matches!(kw, "task" | "let" | "fn" | "trait"))
            || (depth == 0
                && matches!(
                    kw,
                    "failures" | "oauth" | "basic" | "digest" | "aws" | "oci"
                )
                && sym(toks.get(i + 1), "{"))
            || (depth == 0
                && (name == "main" || name.ends_with("::main"))
                && opens
                && !matches!(kw, "workflow" | "run" | "spawn" | "start"));
        if declared {
            *slot = true;
            continue;
        }
        // `run draft(x) -> d`, `call page(x) -> p`: the name after the arrow
        // of a step is what it binds. After a type's arrow (`-> Page get`)
        // it is a type.
        let bound_by_step = i >= 2 && sym(toks.get(i - 1), "->") && {
            let mut k = i - 2;
            if sym(toks.get(k), ")") {
                let mut d = 0i32;
                loop {
                    if sym(toks.get(k), ")") {
                        d += 1;
                    } else if sym(toks.get(k), "(") {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    if k == 0 {
                        break;
                    }
                    k -= 1;
                }
                k = k.saturating_sub(1);
            }
            k >= 1
                && matches!(
                    ident(toks.get(k - 1)).as_deref(),
                    Some("run" | "call" | "spawn" | "start" | "follow")
                )
        };
        // The shape of an enum begins with a capital: before `=>` it is
        // what an arm takes, not a name the arm gives.
        let shape = name
            .rsplit("::")
            .next()
            .and_then(|n| n.chars().next())
            .is_some_and(|c| c.is_uppercase());
        // `Sent(to, at) =>`, `Sent(to) | Kept(to) =>`, `Sent(to) if to != "" =>`:
        // the names inside a shape an arm takes are the arm's own.
        if shape && sym(toks.get(i + 1), "(") {
            let mut k = i + 1;
            let mut d = 0i32;
            while k < toks.len() {
                if sym(toks.get(k), "(") {
                    d += 1;
                } else if sym(toks.get(k), ")") {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                k += 1;
            }
            if arm_follows(&toks, k + 1) {
                #[allow(clippy::needless_range_loop)]
                for j in i + 2..k {
                    if let Some(n) = ident(toks.get(j)) {
                        let small = n.chars().next().is_some_and(|c| !c.is_uppercase());
                        if small
                            && !n.contains("::")
                            && !sym(toks.get(j + 1), ":")
                            && !sym(toks.get(j + 1), "(")
                        {
                            locals.insert((block[i], n));
                            binds[j] = true;
                        }
                    }
                }
            }
        }
        // (`impl Describe for Lead`, outside any brace, names a type.)
        let binder = kw == "let"
            || (kw == "for" && depth > 0)
            || (sym(toks.get(i + 1), "=>") && !shape)
            || (!shape && guarded(&toks, i + 1).is_some())
            || bound_by_step;
        if sym(toks.get(i + 1), ":") || binder || name == "result" {
            locals.insert((block[i], name));
            binds[i] = binder && !sym(toks.get(i + 1), ":");
        }
    }
    // `agents: [small(company), senior]`: inside the list, and outside what
    // each agent is given, a name is an agent's.
    let mut in_agents = false;
    let mut inner = 0i32;
    let mut resolved = vec![false; toks.len()];
    for i in 0..toks.len() {
        if sym(toks.get(i), "[")
            && i >= 2
            && sym(toks.get(i - 1), ":")
            && ident(toks.get(i - 2)).as_deref() == Some("agents")
        {
            in_agents = true;
            inner = 0;
        } else if in_agents {
            if sym(toks.get(i), "(") || sym(toks.get(i), "[") {
                inner += 1;
            } else if sym(toks.get(i), ")") {
                inner -= 1;
            } else if sym(toks.get(i), "]") {
                if inner == 0 {
                    in_agents = false;
                } else {
                    inner -= 1;
                }
            }
        }
        let Tok::Ident(name) = &toks[i].tok else {
            continue;
        };
        // A field, a method, or the key of a setting or an argument is not
        // a name of the program.
        let after_dot = i > 0 && matches!(toks[i - 1].tok, Tok::Sym("." | "?."));
        let a_key = sym(toks.get(i + 1), ":");
        // For an editor: the name is one its item binds, read here.
        if let Some(seen) = seen.as_deref_mut() {
            let method = i > 0 && ident(toks.get(i - 1)).as_deref() == Some("fn") && !declares[i];
            let own = locals.contains(&(block[i], name.clone()));
            if !declares[i] && !after_dot && !a_key && !method && (own || hidden.contains(name)) {
                while seen.len() <= i {
                    let k = seen.len();
                    seen.push(Seen {
                        tok: written[k].clone(),
                        full: None,
                        block: block[k],
                        declares: declares[k],
                        binds: binds[k],
                        local: false,
                        outer: false,
                    });
                }
                seen[i].local = true;
                seen[i].outer = !own;
            }
        }
        if hidden.contains(name) && !wants_call(&toks, i) {
            continue;
        }
        if !declares[i] && (after_dot || a_key) {
            continue;
        }
        // Where only a declaration can stand: what a step runs, starts or
        // emits, who it is escalated to, an agent or a model by name. There a
        // local of the same name hides nothing.
        let before = if i > 0 { ident(toks.get(i - 1)) } else { None };
        // The name of a method, where it is declared: its type's, not the
        // module's, whatever else the module calls by that name.
        if before.as_deref() == Some("fn") && !declares[i] {
            continue;
        }
        let setting = if i >= 2 && sym(toks.get(i - 1), ":") {
            ident(toks.get(i - 2))
        } else {
            None
        };
        let wants_declaration = matches!(
            before.as_deref(),
            Some("run" | "spawn" | "start" | "emit" | "to")
        ) || matches!(setting.as_deref(), Some("by" | "agent" | "model"))
            || (in_agents && inner == 0)
            || wants_call(&toks, i);
        if !declares[i] && !wants_declaration && locals.contains(&(block[i], name.clone())) {
            continue;
        }
        if let Some(full) = resolve(name, toks[i].line) {
            toks[i].tok = Tok::Ident(full);
            resolved[i] = true;
        } else if let Some((of, shape)) = name.rsplit_once("::") {
            // `Outcome::Sent`: a shape said with its enum before it. The
            // enum is the name that resolves; the shape goes with it.
            if shape.chars().next().is_some_and(|c| c.is_uppercase()) {
                if let Some(full) = resolve(of, toks[i].line) {
                    toks[i].tok = Tok::Ident(format!("{full}::{shape}"));
                    resolved[i] = true;
                }
            }
        }
    }
    // A string's code is read later, on its own: it is given what its item
    // binds, so `"got {u}"` reads the input `u`, not a rule `u` of the module.
    let mut by_block: std::collections::HashMap<usize, std::collections::HashSet<String>> =
        Default::default();
    for (b, n) in &locals {
        by_block.entry(*b).or_default().insert(n.clone());
    }
    let by_block: std::collections::HashMap<_, _> = by_block
        .into_iter()
        .map(|(b, mut set)| {
            set.extend(hidden.iter().cloned());
            (b, std::rc::Rc::new(set))
        })
        .collect();
    let mut strs = StrLocals::new();
    for (i, t) in toks.iter().enumerate() {
        if matches!(t.tok, Tok::Str(_)) {
            if let Some(set) = by_block.get(&block[i]) {
                strs.insert(t.start, set.clone());
            } else if !hidden.is_empty() {
                strs.insert(t.start, std::rc::Rc::new(hidden.clone()));
            }
        }
    }
    if let Some(seen) = seen {
        for (k, w) in written.into_iter().enumerate() {
            if seen.len() <= k {
                seen.push(Seen {
                    tok: w.clone(),
                    full: None,
                    block: block[k],
                    declares: declares[k],
                    binds: binds[k],
                    local: false,
                    outer: false,
                });
            }
            // What the token was made to say, when it was given a path.
            if w.tok != toks[k].tok || resolved[k] {
                if let Tok::Ident(full) = &toks[k].tok {
                    seen[k].full = Some(full.clone());
                    seen[k].local = false;
                }
            }
        }
    }
    (toks, strs)
}

/// Whether a word is a request's, as a tool of an `api` writes it.
fn named_method(word: &str) -> bool {
    matches!(
        word,
        "get"
            | "post"
            | "put"
            | "patch"
            | "delete"
            | "head"
            | "options"
            | "sql"
            | "rpc"
            | "operation"
            | "method"
    )
}

/// `lim(v)`: a name called is a rule (or a function), never a value a block
/// binds, so a local `lim` hides nothing there.
fn wants_call(toks: &[Token], i: usize) -> bool {
    matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Sym("(")))
        && !(i > 0 && matches!(toks[i - 1].tok, Tok::Sym(".")))
}

/// Whether the head of an arm goes on at `at`: `=>`, another pattern after
/// `|`, or `if` and its condition before the `=>`.
fn arm_follows(toks: &[Token], at: usize) -> bool {
    match toks.get(at).map(|t| &t.tok) {
        Some(Tok::Sym("=>")) | Some(Tok::Sym("|")) => true,
        _ => guarded(toks, at).is_some(),
    }
}

/// `if` at `at`, with `=>` after its condition and before any brace: the
/// condition of an arm, not the `if` of a step. Where the `=>` stands.
fn guarded(toks: &[Token], at: usize) -> Option<usize> {
    if !matches!(toks.get(at).map(|t| &t.tok), Some(Tok::Ident(n)) if n == "if") {
        return None;
    }
    let mut d = 0i32;
    for (i, t) in toks[at + 1..].iter().enumerate() {
        match &t.tok {
            Tok::Sym("(") | Tok::Sym("[") => d += 1,
            Tok::Sym(")") | Tok::Sym("]") => d -= 1,
            Tok::Sym("{") | Tok::Sym("}") => return None,
            Tok::Sym("=>") if d == 0 => return Some(at + 1 + i),
            _ => {}
        }
        if d < 0 {
            return None;
        }
    }
    None
}

/// One condition, read on its own: what a person writes after `when` on
/// the command line, or what the store keeps of it.
/// A type by its name, as [`crate::expr::type_name`] says it.
pub fn parse_type(src: &str) -> PResult<Type> {
    let wrapped = format!("rule __t(v: {src}) = true");
    let f = parse_file(&wrapped)?;
    match f
        .rules
        .into_iter()
        .next()
        .and_then(|r| r.params.into_iter().next())
    {
        Some(p) => Ok(p.ty),
        None => Err(format!("`{src}` is not a type")),
    }
}

pub fn parse_condition(src: &str) -> PResult<Expr> {
    let wrapped = format!("rule __c() = {src}");
    let f = parse_file(&wrapped)?;
    match f.rules.into_iter().next() {
        Some(r) => Ok(r.body),
        None => Err(format!("`{src}` is not a condition")),
    }
}

/// The queues (`queue name:`), rules (`rule name(`) and memories (`memory
/// name:`) of some files, by every name they may be written with.
#[derive(Debug, Clone, Default)]
pub struct Declares {
    pub queues: std::collections::HashSet<String>,
    pub rules: std::collections::HashSet<String>,
    pub memories: std::collections::HashSet<String>,
    pub workflows: std::collections::HashSet<String>,
    /// `use roles { owner, clerk }`.
    pub roles: std::collections::HashSet<String>,
    /// `failures patient { ... }`, and what each says once its file is read.
    pub failures: std::collections::HashMap<String, Option<Vec<Action>>>,
}

impl Declares {
    /// Those a file declares, as it writes them.
    pub fn of(src: &str) -> Declares {
        let mut out = Declares::default();
        let toks = lex(src).unwrap_or_default();
        out.roles = roles_of(&toks);
        for w in toks.windows(3) {
            if let (Tok::Ident(k), Tok::Ident(n), Tok::Sym(s)) = (&w[0].tok, &w[1].tok, &w[2].tok) {
                let of = match (k.as_str(), *s) {
                    ("failures", "{") => {
                        out.failures.insert(n.clone(), None);
                        continue;
                    }
                    ("queue", ":") => &mut out.queues,
                    ("rule", "(") => &mut out.rules,
                    ("memory", ":") => &mut out.memories,
                    ("workflow", "(") => &mut out.workflows,
                    _ => continue,
                };
                of.insert(n.clone());
            }
        }
        out
    }

    /// And those of a file of `module`, by the names it gives them too.
    pub fn add(&mut self, more: Declares, module: &str) {
        self.roles.extend(more.roles);
        for n in more.failures.into_keys() {
            if !module.is_empty() {
                self.failures.insert(format!("{module}::{n}"), None);
            }
            self.failures.insert(n, None);
        }
        for (from, to) in [
            (more.queues, &mut self.queues),
            (more.rules, &mut self.rules),
            (more.memories, &mut self.memories),
            (more.workflows, &mut self.workflows),
        ] {
            for n in from {
                if !module.is_empty() {
                    to.insert(format!("{module}::{n}"));
                }
                to.insert(n);
            }
        }
    }
}

thread_local! {
    /// What the other files of the program declare: a step in one file may
    /// take from a queue declared in another (`for r in public_reviews.ready`).
    static ELSEWHERE: std::cell::RefCell<Declares> = std::cell::RefCell::new(Declares::default());
}

/// Says what the program declares in all its files, for the files read next;
/// cleared by giving nothing.
pub fn declared_elsewhere(all: Declares) {
    ELSEWHERE.with(|e| *e.borrow_mut() = all);
}

/// What the named policies of a file say, for the files read next.
pub fn failures_known(all: Vec<NamedFailures>) {
    ELSEWHERE.with(|e| {
        let mut e = e.borrow_mut();
        for n in all {
            e.failures.insert(n.name, Some(n.acts));
        }
    });
}

/// The roles these tokens declare: `use roles { owner, clerk }`.
fn roles_of(toks: &[Token]) -> std::collections::HashSet<String> {
    let word = |t: &Token, w: &str| matches!(&t.tok, Tok::Ident(k) if k == w);
    let mut out = std::collections::HashSet::new();
    for (i, w) in toks.windows(3).enumerate() {
        if word(&w[0], "use") && word(&w[1], "roles") && w[2].tok == Tok::Sym("{") {
            let all = toks[i + 3..].iter().take_while(|t| t.tok != Tok::Sym("}"));
            out.extend(all.filter_map(|t| match &t.tok {
                Tok::Ident(n) => Some(n.clone()),
                _ => None,
            }));
        }
    }
    out
}

/// The names that stand after `word` and before a `{`.
fn toks_named(toks: &[Token], word: &str) -> Vec<String> {
    let of = |w: &[Token]| match (&w[0].tok, &w[1].tok, &w[2].tok) {
        (Tok::Ident(k), Tok::Ident(n), Tok::Sym("{")) if k == word => Some(n.clone()),
        _ => None,
    };
    toks.windows(3).filter_map(of).collect()
}

/// What `declared_elsewhere` last said, taken: put back with it.
pub(crate) fn elsewhere_take() -> Declares {
    ELSEWHERE.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

pub fn parse_file(src: &str) -> PResult<File> {
    parse_file_at(src, 0)
}

/// `line_off` is added to every line number, so the files of one program can
/// be told apart in its errors.
pub fn parse_file_at(src: &str, line_off: usize) -> PResult<File> {
    parse_module(src, line_off, None)
}

/// A file read as part of a module (`workflows/email.leash` is
/// `workflows::email`): each name is given its full path by `resolve`, so
/// that the merged program has one name for each thing.
pub fn parse_module<'a>(
    src: &'a str,
    line_off: usize,
    resolve: Option<&'a Resolve<'a>>,
) -> PResult<File> {
    let (toks, str_locals) = named(
        lex(src).map_err(|e| shift(&e, line_off))?,
        resolve,
        &Default::default(),
    );
    let mut p = Parser::new(src, toks, line_off, resolve, str_locals);
    p.file()
}

/// What `huggingface::download` is a call of.
#[inline(never)]
fn hub_tool() -> Endpoint {
    Endpoint {
        name: "huggingface".into(),
        names: vec!["download".into()],
        hub: true,
        contracts: vec![ApiTool {
            name: "download".into(),
            describe: "Download a model file from the Hugging Face hub, once, and answer its path on this machine.".into(),
            inputs: vec![("repo".into(), Type::Text), ("file".into(), Type::Text)],
            has_input: true,
            output: Some(Type::Text),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// The file at the root of a workspace: `workspace shop { goal: "..."
/// members: ["employees/care"] outside: [payment_confirmed] }`.
pub fn parse_workspace(src: &str) -> PResult<WorkspaceDecl> {
    let (toks, str_locals) = named(lex(src)?, None, &Default::default());
    let mut p = Parser::new(src, toks, 0, None, str_locals);
    let mut w = WorkspaceDecl {
        line: p.line(),
        ..Default::default()
    };
    p.expect_kw("workspace")
        .or_else(|_| p.err("a workspace file begins with `workspace name { ... }`"))?;
    w.name = p.ident()?;
    p.expect_sym("{")?;
    while !p.is_sym("}") {
        let line = p.line();
        let key = p.ident()?;
        p.expect_sym(":")?;
        match key.as_str() {
            "goal" => w.goal = Some(p.string()?),
            "members" => {
                p.expect_sym("[")?;
                while !p.is_sym("]") {
                    let line = p.line();
                    w.members.push((p.string()?, line));
                    p.eat_sym(",");
                }
                p.expect_sym("]")?;
            }
            "outside" => {
                p.expect_sym("[")?;
                while !p.is_sym("]") {
                    let line = p.line();
                    w.outside.push((p.ident()?, line));
                    p.eat_sym(",");
                }
                p.expect_sym("]")?;
            }
            other => {
                return Err(format!(
                    "line {line}: a workspace says `goal`, `members` and `outside`, not `{other}`"
                ))
            }
        }
    }
    p.expect_sym("}")?;
    if !matches!(p.peek(), Tok::Eof) {
        return p.err("expected the end of the file after the workspace");
    }
    Ok(w)
}

fn shift(err: &str, off: usize) -> String {
    match err.strip_prefix("line ").and_then(|r| r.split_once(':')) {
        Some((n, rest)) => match n.parse::<usize>() {
            Ok(n) => format!("line {}:{rest}", n + off),
            Err(_) => err.to_string(),
        },
        None => err.to_string(),
    }
}

/// `"4.00"` -> 4_000_000: an amount in millionths, with no rounding on the way.
fn decimal_micros(text: &str) -> Option<i64> {
    let text = text.trim();
    // "4." is half an amount.
    if text.ends_with('.') {
        return None;
    }
    let (whole, frac) = text.split_once('.').unwrap_or((text, ""));
    if whole.is_empty()
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
        || frac.len() > 6
    {
        return None;
    }
    let frac = format!("{frac:0<6}");
    whole
        .parse::<i64>()
        .ok()?
        .checked_mul(1_000_000)?
        .checked_add(frac.parse().ok()?)
}

/// A name of the program for a tool its server names otherwise: `notion-fetch`
/// becomes `notion_fetch`.
fn leash_name(remote: &str) -> String {
    let mut n: String = remote
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if n.is_empty() || n.starts_with(|c: char| c.is_ascii_digit()) {
        n.insert(0, '_');
    }
    n
}

fn plain(s: &str) -> String {
    s.replace(OPEN, "{").replace(CLOSE, "}")
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Ident(s) => format!("`{s}`"),
        Tok::Int(n) => n.to_string(),
        Tok::Dec(s) => s.clone(),
        Tok::Dur(s) => s.clone(),
        Tok::Str(_) => "a string".into(),
        Tok::Sym(s) => format!("`{s}`"),
        Tok::Eof => "end of file".into(),
    }
}

impl Task {
    /// The waits it begins with have numbers of their own, after its own.
    fn number_needs(&mut self, n: &mut usize) {
        for s in &mut self.needs {
            if let Step::WaitHeld(w) = s {
                w.num = next_num(n);
            }
        }
    }
}

fn next_num(n: &mut usize) -> usize {
    *n += 1;
    *n
}

/// What only a route has, of the settings between its braces: how it replies,
/// the input its body is, those read from headers, and its page's scripts.
type RouteOwn = (Reply, Option<String>, Vec<(String, String)>, Vec<String>);

/// What a limit is counted over: its window, per run, its key and its agent;
/// and whether what goes over it waits.
type LimitScope = (
    Option<Window>,
    bool,
    Option<(String, Expr, String)>,
    Option<String>,
    bool,
);

/// The kinds a failure section is for, with its line, and its actions.
type FailSection = crate::failure::Written;

/// How deep a program may be written, in levels: a block in a block is
/// [`STEP`] of them, a value in a value [`VALUE`], one more `+` on a sum one.
/// The compiler and the engine go down a program by their own recursion, on
/// the stack of whoever calls them: this is half of what a server's thread
/// has room for, so that no program ends the process that reads it.
const DEEPEST: usize = 400;
const STEP: usize = 4;
const VALUE: usize = 2;

const STEP_TOO_DEEP: &str = "blocks go 100 deep inside one another, and no deeper: put what is inside in a workflow of its own, and `run` it";
const VALUE_TOO_DEEP: &str = "a value goes no deeper than this (200 brackets inside one another, 400 `+` in a row): give a part of it a name with `let`";
const TYPE_TOO_DEEP: &str = "a type goes no deeper than this: give a part of it a name with `type`";

/// What a rule made of a `require` or of a request takes: these fields.
/// `none` is the word there: a field of that name is `it."none"`.
fn params_of(fields: &[(String, Type)]) -> Vec<Param> {
    let named = fields.iter().filter(|(n, _)| n != "none");
    named
        .map(|(n, ty)| Param {
            name: n.clone(),
            ty: ty.clone(),
            default: None,
            untrusted: false,
            labels: Default::default(),
            doc: None,
        })
        .collect()
}

/// A header that the engine itself writes: neither a program nor a call says it.
pub(crate) fn a_header_of_ours(name: &str) -> bool {
    const OURS: [&str; 13] = [
        "authorization",
        "connection",
        "content-length",
        "content-type",
        "expect",
        "host",
        "idempotency-key",
        "mcp-method",
        "mcp-name",
        "mcp-protocol-version",
        "mcp-session-id",
        "payment-signature",
        "transfer-encoding",
    ];
    OURS.iter().any(|o| name.eq_ignore_ascii_case(o))
}

impl<'s> Parser<'s> {
    fn new(
        src: &'s str,
        toks: Vec<Token>,
        line_off: usize,
        resolve: Option<&'s Resolve<'s>>,
        str_locals: StrLocals,
    ) -> Parser<'s> {
        // A type of the program's own by one of these names is meant by it.
        let own = |name: &str| {
            resolve.is_some_and(|r| r(name, 0).is_some())
                || toks.windows(2).any(|w| {
                    matches!((&w[0].tok, &w[1].tok), (Tok::Ident(k), Tok::Ident(n))
                    if matches!(k.as_str(), "type" | "enum") && n == name)
                })
        };
        let (own_money, own_number, own_json) = (own("Money"), own("Number"), own("Json"));
        let own_duration = own("Duration");
        let own_secret = own("Secret");
        Parser {
            src,
            toks,
            pos: 0,
            line_off,
            aside: vec![],
            blocks: 0,
            noted: 0,
            explore: (None, None),
            explore_least: None,
            named: None,
            named_at: None,
            uses_hub: false,
            chained: None,
            racing: 0,
            heads: false,
            resolve,
            str_locals,
            last_str: None,
            type_params: vec![],
            self_ty: None,
            applied: Default::default(),
            own_money,
            own_duration,
            own_secret,
            own_json,
            own_number,
            own_work: Default::default(),
            own_received: Default::default(),
            persons: vec![],
            asked: Default::default(),
            used_failures: Default::default(),
            queued: vec![],
            out_types: vec![],
            inside: vec![],
            returned: 0,
            gone: HashSet::new(),
            value_end: 0,
            str_at: 0,
            in_text: false,
            deep: Default::default(),
            tall: Default::default(),
            in_blocks: Default::default(),
            nap_unit: None,
            arrow: None,
            whole: None,
        }
    }

    /// Reads what is `levels` further in, if there is room for it.
    fn inside<T>(
        &mut self,
        levels: usize,
        too_deep: &str,
        read: impl FnOnce(&mut Self) -> PResult<T>,
    ) -> PResult<T> {
        let (deep, tall) = (self.deep.get(), self.tall.replace(0));
        if deep + levels > DEEPEST {
            return self.too_deep(too_deep);
        }
        self.deep.set(deep + levels);
        let read = read(self);
        self.deep.set(deep);
        self.tall.set(tall.max(self.tall.get() + levels));
        read
    }

    /// What was read is now under one level more: `a + b + c` is as deep as
    /// it has `+`.
    fn under(&self) -> PResult<()> {
        self.tall.set(self.tall.get() + 1);
        if self.deep.get() + self.tall.get() > DEEPEST {
            return self.too_deep(VALUE_TOO_DEEP);
        }
        Ok(())
    }

    /// What is too deep is said of what takes the room: a short condition
    /// may be the last thing a hundred blocks have none for.
    fn too_deep<T>(&self, what: &str) -> PResult<T> {
        let blocks = self.in_blocks.get() * 2 > DEEPEST;
        self.stop(if blocks { STEP_TOO_DEEP } else { what })
    }

    /// The right side of an operator, whose left side and sign were read.
    fn right(&mut self, read: fn(&mut Self) -> PResult<Expr>) -> PResult<Box<Expr>> {
        let (left, sign) = (self.tall.replace(0), self.pos - 1);
        let right = read(self)?;
        self.tall.set(left.max(self.tall.get()));
        if self.deep.get() + self.tall.get() >= DEEPEST {
            self.pos = sign;
        }
        self.under()?;
        Ok(Box::new(right))
    }

    /// The tokens of the file, all of them.
    fn all_tokens(&self) -> &[Token] {
        self.whole.as_ref().map_or(&self.toks, |w| w)
    }
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn peek_n(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }
    fn line(&self) -> usize {
        self.toks[self.pos].line + self.line_off
    }
    fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].tok.clone();
        if matches!(t, Tok::Str(_)) {
            self.last_str = self.str_locals.get(&self.toks[self.pos].start).cloned();
            self.str_at = self.toks[self.pos].start;
        }
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn err<T>(&self, msg: &str) -> PResult<T> {
        self.expected(msg)
    }
    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Sym(x) if *x == s)
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        let hit = self.is_sym(s);
        if hit {
            self.bump();
        }
        hit
    }
    fn expect_sym(&mut self, s: &str) -> PResult<()> {
        if self.eat_sym(s) {
            Ok(())
        } else if let Some(meant) = self.after_value() {
            self.stop(meant)
        } else if matches!(s, ")" | "]" | "}") {
            self.expected_in(&format!("expected `{s}`"), true)
        } else {
            self.err(&format!("expected `{s}`"))
        }
    }
    fn is_kw(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == s)
    }
    fn is_kw_at(&self, n: usize, s: &str) -> bool {
        matches!(self.peek_n(n), Tok::Ident(x) if x == s)
    }
    fn eat_kw(&mut self, s: &str) -> bool {
        let hit = self.is_kw(s);
        if hit {
            self.bump();
        }
        hit
    }
    fn expect_kw(&mut self, s: &str) -> PResult<()> {
        if self.eat_kw(s) {
            Ok(())
        } else {
            self.err(&format!("expected `{s}`"))
        }
    }
    /// A field's name in a value written out: a name, or the same in
    /// quotes as JSON writes it (`{ "for": "applicants" }`), which is then
    /// followed by its value.
    fn field_name(&mut self) -> PResult<String> {
        match (self.peek(), self.peek_n(1)) {
            (Tok::Str(_), Tok::Sym(":")) => self.quoted_name(),
            _ => self.ident(),
        }
    }

    /// `"first-name"`: a field whose name is no name of the language's.
    fn quoted_name(&mut self) -> PResult<String> {
        let line = self.line();
        let name = self.label()?;
        if name.is_empty() {
            return Err(format!("line {line}: a field's name is not empty"));
        }
        if !crate::names::may_be_quoted(&name) {
            return Err(format!(
                "line {line}: `\"{name}\"`: a name that begins so is the engine's own. A `Json` holds a field of any name, `x.at(\"{name}\")`"
            ));
        }
        Ok(name)
    }

    /// A name a program gives to something of its own (a value, an input,
    /// a workflow, an agent, an `fn`): never a word of the language.
    fn binder(&mut self, what: &str) -> PResult<String> {
        let line = self.line();
        let name = self.ident()?;
        let declared = what == "a workflow" || what == "an agent";
        // `delegate(task: Text)`: a caller's own word for what it asks. No
        // value is read where a step called so begins, nor the reverse.
        let of_a_value = !declared && crate::names::A_VALUE_TOO.contains(&name.as_str());
        if crate::names::NOT_A_NAME.contains(&name.as_str())
            || (!declared && !of_a_value && crate::names::NOT_A_VALUE.contains(&name.as_str()))
        {
            return Err(format!(
                "line {line}: `{name}` is a reserved word of the language, and cannot name {what}: give it another name (`{name}_value`, `my_{name}`)"
            ));
        }
        Ok(name)
    }
    /// `key: ANTHROPIC_API_KEY`: the name of the variable that holds a key,
    /// written bare. A text there is most often the key itself.
    fn key_name(&mut self) -> PResult<String> {
        if let Tok::Str(s) = self.peek().clone() {
            // A variable's name is shown back; anything else may be a
            // secret, and is not.
            let named = !s.is_empty()
                && s.len() <= 64
                && s.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            // Which setting it is: the word before the `:`.
            let word = match self
                .pos
                .checked_sub(2)
                .map(|i| (&self.toks[i].tok, &self.toks[i + 1].tok))
            {
                Some((Tok::Ident(w), Tok::Sym(":"))) => w.clone(),
                _ => "key".to_string(),
            };
            let line = self.line();
            if ["client", "user", "audience", "scope"].contains(&word.as_str()) {
                let shown = if named {
                    s
                } else {
                    format!("MY_{}", word.to_ascii_uppercase())
                };
                return Err(format!(
                    "line {line}: `{word}:` names the environment variable that holds it, written without quotes (`{word}: {shown}`): it is another one wherever the program is installed, and is no part of it"
                ));
            }
            let shown = if named { s } else { "MY_API_KEY".to_string() };
            return Err(format!(
                "line {line}: `{word}:` names the environment variable that holds the key, written without quotes (`{word}: {shown}`); the key itself is never written in a program"
            ));
        }
        if self.is_kw("per") && self.is_kw_at(1, "run") {
            return self.stop("`per run` is for the key of an `api`, or of the `tools` of an MCP server or a remote agent, and for the sign-in of one: here the key is the program's own, the variable that holds it (`key: MY_API_KEY`)");
        }
        self.ident()
    }
    fn ident(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Ident(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err("expected a name"),
        }
    }
    /// A string as written, with `\{` still marked: for text that is
    /// interpolated next.
    fn raw_string(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Str(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err("expected a string"),
        }
    }
    /// A system prompt: written here, or the name of an imported text.
    fn system_text(&mut self, line: usize) -> PResult<Vec<Part>> {
        if matches!(self.peek(), Tok::Ident(_)) {
            // `system: voice(who)`: an imported text with inputs.
            if matches!(self.peek_n(1), Tok::Sym("(")) {
                return Ok(vec![Part::Expr(self.expr()?)]);
            }
            return Ok(vec![Part::Expr(Expr::Var(self.ident()?))]);
        }
        let s = self.raw_string()?;
        self.parts(&s, line)
    }

    /// A label is a name shown to people, the same on every run.
    fn label(&mut self) -> PResult<String> {
        let line = self.line();
        // `label: question`: a value where a text is wanted.
        if matches!(self.peek(), Tok::Ident(_)) {
            return self.stop("a label is plain text between quotes, the same in every run: what differs goes in `show:` (`ask owner -> ok: Bool { label: \"Do we go on?\"  show: question }`)");
        }
        let raw = self.raw_string()?;
        if raw.contains('{') {
            return Err(format!(
                "line {line}: a label is plain text, the same in every run: it cannot hold `{{...}}`. What differs goes in `show:` (or in the `goal` of a task)"
            ));
        }
        Ok(plain(&raw))
    }
    fn string(&mut self) -> PResult<String> {
        self.raw_string().map(|s| plain(&s))
    }
    /// A document of the program: its file, its address, or the NAME of a
    /// variable that holds the address (`"{NAME}"`).
    fn document(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Ident(v) if crate::ast::is_variable(&v) => {
                self.bump();
                Ok(format!("{{{v}}}"))
            }
            _ => self.string(),
        }
    }
    fn int(&mut self) -> PResult<i64> {
        match self.peek().clone() {
            Tok::Int(n) => {
                self.bump();
                Ok(n)
            }
            _ => self.err("expected a number"),
        }
    }
    /// `untrusted`, written after a type: the value is text someone outside
    /// the program wrote. A name that goes on with `:` is a field of that name.
    fn eat_untrusted(&mut self) -> bool {
        if self.is_kw("untrusted") && !matches!(self.peek_n(1), Tok::Sym(":")) {
            self.bump();
            return true;
        }
        false
    }

    /// What may follow a type, in any order: `untrusted`, `pii`,
    /// `pii(email, iban)`, `secret`, `spotlight datamark|delimit`. A name
    /// that goes on with `:` is a field of that name.
    fn eat_marks(&mut self) -> PResult<(bool, Labels)> {
        let (mut untrusted, mut labels) = (false, Labels::default());
        loop {
            if self.eat_untrusted() {
                untrusted = true;
            } else if !self.eat_label(&mut labels)? {
                break;
            }
        }
        if labels.spot.is_some() && !untrusted {
            return Err(format!(
                "line {}: `spotlight` marks untrusted text: write `untrusted spotlight {}`",
                self.line(),
                labels.spot.map(Spot::word).unwrap_or("datamark")
            ));
        }
        Ok((untrusted, labels))
    }

    /// One of `pii`, `pii(email, iban)`, `secret`, `spotlight datamark`.
    /// Whether one was there.
    fn eat_label(&mut self, labels: &mut Labels) -> PResult<bool> {
        let line = self.line();
        if self.is_kw("pii") && !matches!(self.peek_n(1), Tok::Sym(":")) {
            self.bump();
            let mut kinds = vec![];
            if self.eat_sym("(") {
                while !self.is_sym(")") {
                    let w = self.ident()?;
                    match crate::redact::Kind::named(&w) {
                        Some(k) => kinds.push(k.word().to_string()),
                        None => {
                            return Err(format!(
                                "line {line}: `{w}` is not a kind of personal data: `pii(email, phone, card, iban, ssn)`"
                            ))
                        }
                    }
                    self.eat_sym(",");
                }
                self.expect_sym(")")?;
                if kinds.is_empty() {
                    return Err(format!(
                        "line {line}: `pii()` names a kind: `pii(email)`, or `pii` for all"
                    ));
                }
            } else {
                kinds = crate::redact::KINDS
                    .iter()
                    .map(|k| k.word().to_string())
                    .collect();
            }
            for k in kinds {
                if !labels.pii.contains(&k) {
                    labels.pii.push(k);
                }
            }
            return Ok(true);
        }
        if self.is_kw("secret") && !matches!(self.peek_n(1), Tok::Sym(":")) {
            self.bump();
            labels.secret = true;
            return Ok(true);
        }
        if self.is_kw("spotlight")
            && matches!(self.peek_n(1), Tok::Ident(w) if Spot::of(w).is_some())
        {
            self.bump();
            let w = self.ident()?;
            labels.spot = Spot::of(&w);
            return Ok(true);
        }
        Ok(false)
    }

    /// `require cents <= 50000 else "a refund is at most 500.00"`, in a
    /// tool's contract.
    fn guard(&mut self, when: &str, such: &str) -> PResult<Guard> {
        let line = self.line();
        self.expect_kw("require")?;
        if self.is_kw("no") && matches!(self.peek_n(1), Tok::Ident(_)) {
            if !self.is_kw_at(1, "other")
                || !matches!(self.peek_n(2), Tok::Ident(w) if matches!(w.as_str(), "field" | "fields"))
            {
                return self.stop("`require no other field` says that a value has the fields of its type and none beside; anything else after `require` is a condition over the fields");
            }
            if when == "a call" {
                return self.stop("`require no other field` is said of a type: a call has the inputs its tool says, and is refused with any other");
            }
            for _ in 0..3 {
                self.bump();
            }
            let says = match self.is_kw("else") && matches!(self.peek_n(1), Tok::Str(_)) {
                true => {
                    self.bump();
                    plain(&self.raw_string()?)
                }
                false => "it has no field beside those of its type".to_string(),
            };
            return Ok(Guard {
                rule: String::new(),
                src: Guard::NO_OTHER.into(),
                says,
                expr: None,
                line,
            });
        }
        let (expr, src) = self.expr_src()?;
        if !(self.is_kw("else") && matches!(self.peek_n(1), Tok::Str(_))) {
            return Err(format!(
                "line {line}: a `require` says what it means when {when} does not meet it: `require {src} else \"{such}\"`"
            ));
        }
        self.bump();
        let raw = self.raw_string()?;
        Ok(Guard {
            rule: String::new(),
            src,
            says: plain(&raw),
            expr: Some(expr),
            line,
        })
    }

    /// `18.50 EUR`, `1500 JPY`: a number and the code of a currency on one
    /// line, that is not the head of an arm (`USD => 2  EUR => 3`).
    fn money_ahead(&self) -> bool {
        let (n, c) = (&self.toks[self.pos], self.toks.get(self.pos + 1));
        matches!(n.tok, Tok::Int(_) | Tok::Dec(_))
            && c.is_some_and(|c| {
                c.line == n.line
                    && matches!(&c.tok, Tok::Ident(w) if crate::money::decimals(w).is_some())
            })
            && (self.arrow == Some(self.pos + 2) || !arm_follows(&self.toks, self.pos + 2))
            && !matches!(self.peek_n(2), Tok::Sym("(" | "::" | ":"))
    }

    /// The amount `money_ahead` saw.
    fn money(&mut self) -> PResult<crate::money::Money> {
        let line = self.line();
        let n = match self.bump() {
            Tok::Dec(d) => d,
            Tok::Int(n) => n.to_string(),
            _ => String::new(),
        };
        let currency = self.ident()?;
        crate::money::Money::parse(&format!("{n} {currency}"))
            .map_err(|why| format!("line {line}: {why}"))
    }

    /// The most of a `limit total`: a whole number, or an amount of money,
    /// in the smallest unit of its currency.
    fn most(&mut self) -> PResult<(i64, Option<String>)> {
        if self.money_ahead() {
            let m = self.money()?;
            return Ok((m.minor, Some(m.currency)));
        }
        Ok((self.int()?, None))
    }

    /// `shop.refund.cents`: the tool and the input a total is kept of.
    fn total(path: &str, most: i64, money: Option<String>, line: usize) -> PResult<Policy> {
        match path.rsplit_once('.') {
            Some((tool, input)) if tool.contains('.') && !tool.ends_with('*') => {
                Ok(Policy::LimitTotal(
                    tool.into(),
                    input.into(),
                    most,
                    line,
                    money,
                ))
            }
            _ => Err(format!(
                "line {line}: a total is kept of one input of one tool: `limit total shop.refund.cents to 100000`"
            )),
        }
    }

    /// Each `require` of what has these fields, made a rule of the file.
    fn rules_of(
        own: &str,
        fields: &[(String, Type)],
        guards: &mut [Guard],
        rules: &mut Vec<RuleDecl>,
    ) {
        if guards.is_empty() {
            return;
        }
        let params = params_of(fields);
        for (i, g) in guards.iter_mut().enumerate() {
            let Some(body) = g.expr.take() else { continue };
            g.rule = format!("{own}_require_{}", i + 1);
            rules.push(RuleDecl {
                name: g.rule.clone(),
                params: params.clone(),
                body,
                src: g.src.clone(),
                line: g.line,
            });
        }
    }

    /// The `require`s of an endpoint's tools, each made the rule of the
    /// file that holds its condition over the tool's inputs.
    fn guard_rules(e: &mut Endpoint, rules: &mut Vec<RuleDecl>) {
        let set = e.name.clone();
        for t in e.apis.iter_mut().chain(e.contracts.iter_mut()) {
            let own = format!("{set}_{}", t.name);
            Self::rules_of(&own, &t.inputs, &mut t.guards, rules);
            let params = params_of(&t.inputs);
            for (i, m) in t.made.iter_mut().enumerate() {
                let Some(body) = m.expr.take() else { continue };
                m.rule = format!("{own}_sends_{}", i + 1);
                rules.push(RuleDecl {
                    name: m.rule.clone(),
                    params: params.clone(),
                    body,
                    src: m.src.clone(),
                    line: m.line,
                });
            }
        }
    }

    /// `auto`, `notify`, `ask owner`, `never`.
    fn level(&mut self) -> PResult<Level> {
        let line = self.line();
        match self.peek().clone() {
            Tok::Ident(w) if w == "auto" => {
                self.bump();
                Ok(Level::Auto)
            }
            Tok::Ident(w) if w == "notify" => {
                self.bump();
                Ok(Level::Notify)
            }
            Tok::Ident(w) if w == "never" => {
                self.bump();
                Ok(Level::Never)
            }
            Tok::Ident(w) if w == "ask" => {
                self.bump();
                match self.peek() {
                    Tok::Ident(r) if r != "when" && r != "otherwise" && r != "for" => {
                        Ok(Level::Ask(self.ident()?))
                    }
                    _ => Err(format!("line {line}: `ask` says whom: `ask owner`")),
                }
            }
            _ => Err(format!(
                "line {line}: a level is `auto`, `notify`, `ask <role>` or `never`"
            )),
        }
    }

    /// `even untrusted`, at the end of a line of a rule that lets calls go
    /// without a person.
    fn even_untrusted(&mut self, after: &str) -> PResult<bool> {
        let line = self.line();
        if !self.eat_kw("even") {
            return Ok(false);
        }
        if !self.eat_kw("untrusted") {
            return Err(format!(
                "line {line}: `even` is followed by `untrusted`: `{after} even untrusted`"
            ));
        }
        Ok(true)
    }

    /// The tools a rule or one of its lines speaks of: `shop.refund`,
    /// `mail.*`, or a list `[shop.refund, mail.*]`.
    fn tool_list(&mut self) -> PResult<Vec<String>> {
        if self.eat_sym("[") {
            let mut out = vec![];
            while !self.is_sym("]") {
                out.push(self.dotted()?);
                self.eat_sym(",");
            }
            self.expect_sym("]")?;
            if out.is_empty() {
                return Err(format!("line {}: `[]` names no tool", self.line()));
            }
            return Ok(out);
        }
        Ok(vec![self.dotted()?])
    }

    /// `rule refunds for shop.refund { auto when cents <= 2000 ... never
    /// otherwise  owner may change it up to auto when cents <= 10000 }`;
    /// `rule actions for every action [in nooticr, mail] { ... }`.
    fn autonomy_rule(&mut self) -> PResult<AutoRule> {
        let line = self.line();
        self.expect_kw("rule")?;
        let name = self.ident()?;
        self.expect_kw("for")?;
        let (target, tools, actions) = if self.is_kw("every")
            && matches!(self.peek_n(1), Tok::Ident(w) if w == "action" || w == "actions")
        {
            self.bump();
            self.bump();
            if self.eat_kw("in") {
                let sets = self.tool_list()?;
                let tools: Vec<String> = sets
                    .iter()
                    .map(|s| {
                        if s.contains('.') {
                            s.clone()
                        } else {
                            format!("{s}.*")
                        }
                    })
                    .collect();
                let said = if sets.len() == 1 {
                    sets[0].clone()
                } else {
                    format!("[{}]", sets.join(", "))
                };
                (format!("every action in {said}"), tools, true)
            } else {
                ("every action".to_string(), vec!["*".to_string()], true)
            }
        } else {
            let tools = self.tool_list()?;
            let said = if tools.len() == 1 {
                tools[0].clone()
            } else {
                format!("[{}]", tools.join(", "))
            };
            (said, tools, false)
        };
        self.expect_sym("{")?;
        let mut r = AutoRule {
            name,
            target,
            tools,
            actions,
            arms: vec![],
            bounds: vec![],
            line,
            agent: None,
        };
        while !self.is_sym("}") {
            let l = self.line();
            let bound = matches!(self.peek(), Tok::Ident(_))
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "may");
            if bound {
                // `owner may change it up to auto [in one run] [for ...] [when ...] [even untrusted]`
                let role = self.ident()?;
                self.expect_kw("may")?;
                self.expect_kw("change")?;
                self.expect_kw("it")?;
                self.expect_kw("up")?;
                self.expect_kw("to")?;
                let up_to = self.level()?;
                let one_run = self.eat_kw("in");
                if one_run && !(self.eat_kw("one") && self.eat_kw("run")) {
                    return Err(format!(
                        "line {l}: `in` is followed by `one run`: `{role} may change it up to {} in one run`",
                        up_to.word()
                    ));
                }
                let tools = if self.eat_kw("for") {
                    self.tool_list()?
                } else {
                    vec![]
                };
                let when = if self.eat_kw("when") {
                    Some(self.expr_src()?)
                } else {
                    None
                };
                let untrusted = self.even_untrusted("owner may change it up to auto")?;
                r.bounds.push(RuleBound {
                    role,
                    up_to,
                    when,
                    tools,
                    untrusted,
                    one_run,
                    line: l,
                });
            } else {
                let always = self.eat_kw("always");
                let level = self.level()?;
                let tools = if self.eat_kw("for") {
                    self.tool_list()?
                } else {
                    vec![]
                };
                let when = if self.eat_kw("when") {
                    Some(self.expr_src()?)
                } else if self.eat_kw("otherwise") || !tools.is_empty() {
                    None
                } else {
                    return Err(format!(
                        "line {l}: an arm of rule `{}` says when it holds: `{} when cents <= 2000`, `{} for shop.refund`, or `{} otherwise`",
                        r.name,
                        level.word(),
                        level.word(),
                        level.word()
                    ));
                };
                if !r.bounds.is_empty() {
                    return Err(format!(
                        "line {l}: rule `{}`: the arms come first, then who may change it",
                        r.name
                    ));
                }
                let mut arm = RuleArm {
                    level,
                    when,
                    tools,
                    always,
                    backup: None,
                    timeout: None,
                    skip: None,
                    refused: None,
                    queued: false,
                    as_asked: false,
                    untrusted: self.even_untrusted("auto otherwise")?,
                    line: l,
                };
                // `, else admin after 4h, timeout 20h skip "why"`: as on an
                // `approve` line, for the question an `ask` arm puts.
                loop {
                    let comma = self.eat_sym(",");
                    if self.is_kw("else") && arm.backup.is_none() {
                        self.bump();
                        let role = self.ident()?;
                        if !self.eat_kw("after") {
                            return Err(format!(
                                "line {l}: a backup says after how long it is asked: `else {role} after 4h`"
                            ));
                        }
                        let after = match self.bump() {
                            Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => d,
                            _ => {
                                return Err(format!(
                                    "line {l}: `after` takes a duration of a minute or more: 30m, 4h, 1d"
                                ))
                            }
                        };
                        arm.backup = Some((role, after));
                    } else if self.is_kw("timeout") && arm.timeout.is_none() {
                        self.bump();
                        arm.timeout = Some(match self.bump() {
                            Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => d,
                            _ => {
                                return Err(format!(
                                    "line {l}: `timeout` takes a duration of a minute or more: 30m, 24h, 2d"
                                ))
                            }
                        });
                        if self.eat_kw("skip") {
                            if !matches!(self.peek(), Tok::Str(_)) {
                                return Err(format!(
                                    "line {l}: a call skipped says why, for the agent and the record: `timeout 24h skip \"nobody was there to approve it\"`"
                                ));
                            }
                            arm.skip = Some(plain(&self.raw_string()?));
                        } else {
                            let _ = self.eat_kw("fail");
                        }
                    } else if self.is_kw("refused") && arm.refused.is_none() {
                        arm.refused = self.refused_skip(l)?;
                    } else if self.is_kw("queued") && !arm.queued {
                        // `queued`: the question is not awaited; a run of
                        // its own asks it and makes the call on a yes.
                        self.bump();
                        arm.queued = true;
                        arm.as_asked = self.as_asked(l)?;
                    } else {
                        let _ = comma;
                        break;
                    }
                }
                Self::queued_or_refused(l, arm.queued, &arm.refused)?;
                if (arm.backup.is_some()
                    || arm.timeout.is_some()
                    || arm.queued
                    || arm.refused.is_some())
                    && !matches!(arm.level, Level::Ask(_))
                {
                    return Err(format!(
                        "line {l}: rule `{}`: `else ... after`, `timeout`, `refused skip` and `queued` are for the question an `ask` arm puts, and this arm is `{}`",
                        r.name,
                        arm.level.word()
                    ));
                }
                if arm.always && arm.level == Level::Auto {
                    return Err(format!(
                        "line {l}: rule `{}`: `always auto` holds nothing: `always` keeps a level no setting may loosen, and `auto` is the loosest",
                        r.name
                    ));
                }
                r.arms.push(arm);
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(r)
    }

    /// Where each thing stands that the program only says of itself: its
    /// line, its first word, and how many times the line had that word before.
    /// (An offset would not do: what is read here is the file with what it
    /// takes from others written in.)
    fn places_aside(&self) -> Vec<(usize, String, usize)> {
        let mut out = vec![];
        for r in &self.aside {
            let first = &self.toks[r.start];
            let word = match &first.tok {
                Tok::Ident(word) => word.clone(),
                // The braces of a step that hold nothing else.
                Tok::Sym("{") => "{".to_string(),
                _ => continue,
            };
            let before = (self.toks[..r.start].iter().rev())
                .take_while(|t| t.line == first.line)
                .filter(|t| t.tok == first.tok)
                .count();
            out.push((first.line, word, before));
        }
        out
    }

    /// `version: "1.4.0"`, `tags: ["orders", "eu"]` or `metadata: { team:
    /// "payments", desk: 12 }`, where one of them stands here.
    fn marks(&mut self, m: &mut Marks) -> PResult<bool> {
        let at = self.pos;
        let read = self.mark(m)?;
        if read {
            self.aside.push(at..self.pos);
        }
        Ok(read)
    }

    fn mark(&mut self, m: &mut Marks) -> PResult<bool> {
        let line = self.line();
        let twice = |what: &str| Err(format!("line {line}: `{what}:` is said twice"));
        if self.is_kw("version") && matches!(self.peek_n(1), Tok::Sym(":")) {
            self.bump();
            self.bump();
            let v = self.label()?;
            if m.version.is_some() {
                return twice("version");
            }
            if !crate::marks::is_version(&v) {
                return Err(format!(
                    "line {line}: `version: \"{v}\"`: a version is three numbers, \"1.4.0\", and may go on after a `-`: \"2.0.0-beta.1\""
                ));
            }
            m.version = Some(v);
        } else if self.is_kw("tags")
            && matches!(self.peek_n(1), Tok::Sym(":"))
            && matches!(self.peek_n(2), Tok::Sym("{"))
        {
            self.bump();
            self.bump();
            if !m.tags.is_empty() {
                return twice("tags");
            }
            for (key, value) in self.facts("tags")? {
                let value = match value {
                    Value::String(s) => s,
                    v @ (Value::Bool(_) | Value::Number(_)) => v.to_string(),
                    _ => {
                        return Err(format!(
                            "line {line}: `tags: {{ {key}: ... }}`: what a run is found by is a word, a number, `true` or `false`; what holds more is `metadata`"
                        ))
                    }
                };
                if key.contains('=') || value.trim().is_empty() {
                    return Err(format!(
                        "line {line}: `tags: {{ {key}: ... }}`: a key without `=` in it, and a value: `tags: {{ region: \"eu\" }}`, found by `--tag region=eu`"
                    ));
                }
                m.tags.push(format!("{key}={value}"));
            }
        } else if self.is_kw("tags")
            && matches!(self.peek_n(1), Tok::Sym(":"))
            && matches!(self.peek_n(2), Tok::Sym("["))
        {
            self.bump();
            self.bump();
            self.bump();
            if !m.tags.is_empty() {
                return twice("tags");
            }
            while !self.eat_sym("]") {
                let t = self.label()?;
                if t.trim().is_empty() || m.tags.contains(&t) {
                    return Err(format!(
                        "line {line}: `tags`: each a word or a few, said once: `tags: [\"orders\", \"eu\"]`"
                    ));
                }
                m.tags.push(t);
                if !self.eat_sym(",") {
                    self.expect_sym("]")?;
                    break;
                }
            }
        } else if self.is_kw("metadata")
            && matches!(self.peek_n(1), Tok::Sym(":"))
            && matches!(self.peek_n(2), Tok::Sym("{"))
        {
            self.bump();
            self.bump();
            if !m.metadata.is_empty() {
                return twice("metadata");
            }
            m.metadata = self.facts("metadata")?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// `{ team: "payments", contacts: ["ana"], price: { eur: 1.5 } }`: what
    /// `what` keeps, written out whole.
    fn facts(&mut self, what: &str) -> PResult<Vec<(String, Value)>> {
        match self.fact(what, "", 0)? {
            Value::Object(all) => Ok(all.into_iter().collect()),
            _ => self.err(&format!("`{what}` is a map of names and values")),
        }
    }

    /// One value of them, at `at` (`price.eur`).
    fn fact(&mut self, what: &str, at: &str, deep: usize) -> PResult<Value> {
        let line = self.line();
        if deep > 16 {
            return Err(format!(
                "line {line}: `{what}` goes more than 16 levels deep"
            ));
        }
        if self.eat_sym("{") {
            let mut all = serde_json::Map::new();
            while !self.eat_sym("}") {
                let line = self.line();
                let key = match self.peek().clone() {
                    Tok::Str(_) => self.label()?,
                    _ => self.ident()?,
                };
                self.expect_sym(":")?;
                let at = match at.is_empty() {
                    true => key.clone(),
                    false => format!("{at}.{key}"),
                };
                let value = self.fact(what, &at, deep + 1)?;
                if all.insert(key, value).is_some() {
                    return Err(format!("line {line}: `{what}` says `{at}` twice"));
                }
                self.eat_sym(",");
            }
            return Ok(Value::Object(all));
        }
        if self.eat_sym("[") {
            let mut all = vec![];
            while !self.eat_sym("]") {
                all.push(self.fact(what, at, deep + 1)?);
                if !self.eat_sym(",") {
                    self.expect_sym("]")?;
                    break;
                }
            }
            return Ok(Value::Array(all));
        }
        let minus = self.eat_sym("-");
        let value = match self.peek().clone() {
            Tok::Str(_) if !minus => return Ok(Value::String(self.label()?)),
            Tok::Int(n) => Some(Value::from(if minus { -n } else { n })),
            Tok::Dec(n) => {
                let n = if minus { format!("-{n}") } else { n };
                serde_json::from_str(&n).ok()
            }
            Tok::Ident(w) if !minus => match w.as_str() {
                "true" | "false" => Some(Value::Bool(w == "true")),
                "none" => Some(Value::Null),
                _ => None,
            },
            _ => None,
        };
        let Some(value) = value else {
            return Err(format!(
                "line {line}: `{what}: {{ {at}: ... }}`: a text, a number, `true`, `false`, `none`, or a list (`[...]`) or a map (`{{ ... }}`) of them, written out: it is said of the program and not worked out in a run"
            ));
        };
        self.bump();
        Ok(value)
    }

    /// `metadata: { desk: "refunds" }` of a step, where it stands here: no
    /// part of what the step does, nor of the plan.
    fn step_facts(&mut self, into: &mut crate::ast::Facts, what: &str) -> PResult<bool> {
        if !self.is_kw("metadata") {
            return Ok(false);
        }
        let (line, mut m) = (self.line(), Marks::default());
        if !self.marks(&mut m)? {
            return Err(format!(
                "line {line}: `metadata` of `{what}` is a map: `metadata: {{ desk: \"refunds\" }}`"
            ));
        }
        if into.is_some() {
            return Err(format!("line {line}: `{what}` says `metadata:` once"));
        }
        *into = Some(Box::new(m.facts()));
        self.eat_sym(",");
        Ok(true)
    }

    /// `program shop.orders { version: "1.4.0"  title: "Orders"  summary:
    /// "..."  tags: [...]  metadata: { ... } }`
    fn program_decl(&mut self) -> PResult<ProgramDecl> {
        let line = self.line();
        self.bump();
        const NAMED: &str = "a program says its name, and between braces what it is: `program shop.late-orders { version: \"1.2\" }`. The name is words with `.` between them, without quotes, each of letters, digits, `_` and `-`";
        let mut name = String::new();
        loop {
            match self.peek().clone() {
                Tok::Ident(w) => name += &w,
                Tok::Int(n) if name.ends_with('-') => name += &n.to_string(),
                _ => return self.stop(NAMED),
            }
            self.bump();
            match self.peek() {
                Tok::Sym(".") => name.push('.'),
                Tok::Sym("-") => name.push('-'),
                Tok::Sym("{") => break,
                _ => return self.stop(NAMED),
            }
            self.bump();
        }
        let mut p = ProgramDecl {
            name,
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.eat_sym("}") {
            if self.setting("title")? {
                p.title = Some(self.label()?);
            } else if self.setting("summary")? {
                p.summary = Some(self.string()?.trim().to_string());
            } else if self.is_kw("leash") && matches!(self.peek_n(1), Tok::Sym(":")) {
                let (at, line) = (self.pos, self.line());
                self.bump();
                self.bump();
                let v = self.label()?;
                if p.leash.is_some() {
                    return Err(format!("line {line}: `leash:` is said twice"));
                }
                if let Some(why) = crate::marks::unplayed(&v) {
                    return Err(format!("line {line}: {why}"));
                }
                p.leash = Some(v);
                self.aside.push(at..self.pos);
            } else if !self.marks(&mut p.marks)? {
                return self.err(
                    "a `program` says `version:`, `title:`, `summary:`, `tags:`, `metadata:` and `leash:`, the version of Leash it is written for",
                );
            }
            self.eat_sym(",");
        }
        Ok(p)
    }

    fn setting(&mut self, key: &str) -> PResult<bool> {
        if self.is_kw(key) && matches!(self.peek_n(1), Tok::Sym(":")) {
            self.bump();
            self.bump();
            return Ok(true);
        }
        Ok(false)
    }

    /// A setting written with no `:` after it, where these are taken.
    fn no_colon(&self, takes: &[&str]) -> Option<String> {
        let w = takes.iter().find(|w| self.is_kw(w))?;
        (!matches!(self.peek_n(1), Tok::Sym(":")))
            .then(|| format!("`{w}` is followed by `:`: `{w}: ...`"))
    }

    // ---- file level ----

    fn file(&mut self) -> PResult<File> {
        let mut f = File::default();
        // A `public` just read, and the names there were before it: what the
        // next declaration adds is public.
        // The mark is looked at once the declaration after it has been read:
        // on the second turn of the loop after `public`.
        let mut mark: Option<(bool, std::collections::HashSet<String>, bool)> = None;
        loop {
            match mark.take() {
                Some((public, before, false)) => mark = Some((public, before, true)),
                Some((public, before, true)) if public => {
                    let mut new: Vec<String> = declared_names(&f)
                        .into_iter()
                        .filter(|n| !before.contains(n))
                        .collect();
                    new.sort();
                    f.public.extend(new);
                }
                _ => {}
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            if self.eat_kw("use") {
                self.file_use(&mut f)?;
            } else if self.eat_kw("import") {
                let line = self.line();
                let path = self.string()?;
                let alias = if self.eat_kw("as") {
                    Some(self.ident()?)
                } else {
                    None
                };
                // `as brief(ticket: Text)`: read before this, as the `fn` it
                // stands for (`with_texts`), but where the file has a fault
                // that keeps it from being read. The fault is not here.
                if alias.is_some() && self.is_sym("(") {
                    let mut depth = 0;
                    loop {
                        match self.bump() {
                            Tok::Sym("(") => depth += 1,
                            Tok::Sym(")") => depth -= 1,
                            Tok::Eof => break,
                            _ => {}
                        }
                        if depth == 0 {
                            break;
                        }
                    }
                }
                // `as staff: List<Staff>`: a value, and not its words.
                let ty = match alias.is_some() && self.eat_sym(":") {
                    true => Some(self.ty()?),
                    false => None,
                };
                f.imports.push(Import {
                    path,
                    alias,
                    ty,
                    line,
                });
            } else if self.is_kw("skill")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "from")
            {
                // `skill refunds from "skills/refunds"`: a folder with a
                // SKILL.md, read with the program.
                let line = self.line();
                self.bump();
                let name = self.ident()?;
                self.bump();
                let dir = self.string()?;
                f.skills.push(Skill {
                    name,
                    dir,
                    line,
                    ..Default::default()
                });
            } else if self.is_kw("package")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "from")
            {
                self.file_package(&mut f)?;
            } else if self.is_kw("rules")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                f.rule_sets.push(self.rule_set()?);
            } else if self.is_kw("rubric")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                f.rubrics.push(self.rubric()?);
            } else if self.is_kw("failures")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                f.failures.push(self.failures()?);
            } else if self.arounds(0) {
                f.arounds.push(self.around()?);
            } else if ["oauth", "basic", "digest", "aws", "oci"]
                .iter()
                .any(|w| self.is_kw(w))
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                f.sign_ins.push(self.sign_in()?);
            } else if self.is_kw("tls")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                f.tls.push(self.tls()?);
            } else if (self.is_kw("moderation")
                || self.is_kw("injection_scan")
                || self.is_kw("web_search"))
                && matches!(self.peek_n(1), Tok::Sym("{"))
            {
                f.screens.push(self.screen()?);
            } else if self.is_kw("type") {
                let mut t = self.type_decl()?;
                let own = t.name.clone();
                match &t.held.is {
                    Some(is) => {
                        let it = [(Held::IT.to_string(), is.clone())];
                        Self::rules_of(&own, &it, &mut t.guards, &mut f.rules)
                    }
                    None => {
                        let mut fields = t.fields.clone();
                        // `it`, the whole of the value: `it."first-name"`.
                        let reads = |g: &Guard| {
                            let mut read = vec![];
                            if let Some(e) = &g.expr {
                                crate::expr::reads(e, &mut vec![], &mut read);
                            }
                            read.iter().any(|n| n == Held::IT)
                        };
                        if t.guards.iter().any(reads) && !fields.iter().any(|(n, _)| n == Held::IT)
                        {
                            fields.push((Held::IT.into(), Type::Named(own.clone())));
                        }
                        Self::rules_of(&own, &fields, &mut t.guards, &mut f.rules)
                    }
                }
                f.types.push(t);
            } else if self.is_kw("enum") && matches!(self.peek_n(1), Tok::Ident(_)) {
                f.types.push(self.enum_decl()?);
            } else if self.is_kw("fn") && matches!(self.peek_n(1), Tok::Ident(_)) {
                f.fns.push(self.fn_decl()?);
            } else if self.is_kw("trait") && matches!(self.peek_n(1), Tok::Ident(_)) {
                f.traits.push(self.trait_decl()?);
            } else if self.is_kw("impl")
                && matches!(
                    self.peek_n(1),
                    Tok::Ident(_) | Tok::Sym("<") | Tok::Sym("(")
                )
            {
                let (decl, methods) = self.impl_decl()?;
                f.impls.push(decl);
                f.fns.extend(methods);
            } else if self.at_kept_decl() {
                // `memory`, `knowledge`, `session`
                self.kept_decl(&mut f)?;
            } else if self.at_sandbox() {
                // `sandbox { root: "work"  timeout: 60s }`
                self.sandbox_decl(&mut f)?;
            } else if self.is_kw("events")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                // `events shop { url: EVENTS_URL  send order_placed }`
                let (d, hears) = self.events_out()?;
                f.events.push(d);
                f.webhooks.extend(hears);
            } else if self.is_kw("webhook") && matches!(self.peek_n(1), Tok::Str(_)) {
                // `webhook "/github" from github key GITHUB_SECRET as robot`
                let h = self.webhook()?;
                f.webhooks.push(h);
            } else if self.is_kw("people") && matches!(self.peek_n(1), Tok::Sym(":")) {
                // `people: staff`, `people: staff()`
                let line = self.line();
                self.bump();
                self.bump();
                if f.people.is_some() {
                    return Err(format!(
                        "line {line}: a program says once who its people are (`people: ...`)"
                    ));
                }
                let from = self.ident()?;
                let call = self.eat_sym("(");
                if call {
                    self.expect_sym(")")?;
                }
                f.people = Some(People {
                    from,
                    call,
                    all: vec![],
                    under: vec![],
                    line,
                });
            } else if self.is_kw("program") {
                let at = self.pos;
                let p = self.program_decl()?;
                self.aside.push(at..self.pos);
                if f.program.is_some() {
                    return Err(format!("line {}: a program says once what it is", p.line));
                }
                f.program = Some(p);
            } else if self.is_kw("zone") && matches!(self.peek_n(1), Tok::Str(_)) {
                // `zone "Europe/Paris"`: the time zone of the run's day.
                let line = self.line();
                self.bump();
                let z = self.string()?;
                if let Some((first, _)) = &f.zone {
                    return Err(format!(
                        "line {line}: a program has one `zone`, and it already says `{first}`"
                    ));
                }
                f.zone = Some((z, line));
            } else if self.is_kw("shift")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(k) if k == "cron" || k == "every")
            {
                // `shift pricing cron "30 7 * * *"`: hours a tenant may set.
                let s = self.shift_decl()?;
                f.shifts.push(s);
            } else if (self.is_kw("tenant")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{")))
                || (self.is_kw("quota") && matches!(self.peek_n(1), Tok::Sym("{")))
            {
                // `tenant Shop { ... }`, `quota { ... }`
                self.tenant_decl(&mut f)?;
            } else if self.is_kw("queue")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym(":"))
            {
                self.file_queue(&mut f)?;
            } else if self.is_kw("lock") && matches!(self.peek_n(1), Tok::Ident(_)) {
                // `lock account(id: Text)`, `lock deploy`, `lock gpu at most 2`
                self.lock_decl(&mut f)?;
            } else if self.is_kw("notes")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && (matches!(self.peek_n(2), Tok::Sym("{"))
                    || matches!(self.peek_n(2), Tok::Ident(w) if w == "per"))
            {
                // `notes care { last_run: Text = "" }`: notes every workflow
                // may read and write, under a name.
                let line = self.line();
                self.bump();
                let name = self.ident()?;
                // `notes claim per run { … }`: each run has its own.
                let per_run = self.eat_kw("per");
                if per_run && !self.eat_kw("run") {
                    let of = match self.peek() {
                        Tok::Ident(w) => w.clone(),
                        _ => "customer".into(),
                    };
                    return self.stop(&format!("notes are one set for the whole program (`notes {name} {{ … }}`) or one for each run (`notes {name} per run {{ … }}`). What the program keeps of each {of}, whichever run it is, is a memory: `memory {name}: <a type> by {of}`"));
                }
                let notes = self.note_fields()?;
                f.shared_notes.push(SharedNotes {
                    name,
                    notes,
                    per_run,
                    line,
                });
            } else if self.is_kw("signal") && matches!(self.peek_n(1), Tok::Ident(_)) {
                self.file_signal(&mut f)?;
            } else if self.is_kw("team") && matches!(self.peek_n(1), Tok::Sym("{")) {
                self.file_team(&mut f)?;
            } else if self.is_kw("policy") && matches!(self.peek_n(1), Tok::Ident(w) if w == "for")
            {
                self.agent_policy(&mut f)?;
            } else if self.is_kw("policy") && matches!(self.peek_n(1), Tok::Sym("{")) {
                self.file_policy(&mut f)?;
            } else if self.is_kw("rule") && matches!(self.peek_n(1), Tok::Ident(_)) {
                if self.is_kw_at(2, "for") {
                    return self.stop("a `rule ... for` a tool says what an agent may do by itself, and stands in the policy: `policy { rule refunds for desk.refund { ask owner when amount > 100.00  auto otherwise } }`. A `rule` at the top of a file is a condition with a name: `rule small(amount: Money) = amount <= 100.00`");
                }
                self.file_rule(&mut f)?;
            } else if self.is_kw("public") || self.is_kw("private") {
                // `public workflow send(...)`: what comes next may be reached
                // from outside its module. `private` says the default aloud.
                let public = self.is_kw("public");
                let line = self.line();
                self.bump();
                // A lock is no name of a module, which `public` opens: it
                // says of itself that the other members may hold it.
                if self.is_kw("lock") && matches!(self.peek_n(1), Tok::Ident(_)) {
                    self.lock_decl(&mut f)?;
                    if let Some(l) = f.locks.last_mut() {
                        l.public = public;
                    }
                    continue;
                }
                let declares = matches!(self.peek(), Tok::Ident(k) if matches!(k.as_str(),
                    "workflow" | "task" | "agent" | "type" | "enum" | "rule" | "rubric" | "failures" | "oauth" | "basic" | "digest" | "aws" | "oci" | "fn" | "trait" | "tools" | "api" | "db" | "let" | "signal" | "handlers" | "main")
                    || k.ends_with("::main"));
                if self.is_kw("impl") {
                    return Err(format!(
                        "line {line}: an `impl` is neither public nor private: its methods go wherever their type goes"
                    ));
                }
                if !declares {
                    return Err(format!(
                        "line {line}: `{}` goes before a declaration: `workflow`, `task`, `agent`, `type`, `enum`, `rule`, `rubric`, `fn`, `trait`, `tools`, `api`, `signal`, `lock` or a model's `let`. (`notes`, a `queue` and a `memory` are the whole program's, and need none)",
                        if public { "public" } else { "private" }
                    ));
                }
                mark = Some((public, declared_names(&f), false));
                continue;
            } else if self.is_kw("workflow") {
                f.workflows.push(self.workflow(true)?);
            } else if matches!(self.peek(), Tok::Ident(m) if m == "main" || m.ends_with("::main"))
                && matches!(
                    self.peek_n(1),
                    Tok::Sym("{") | Tok::Sym("(") | Tok::Sym("->")
                )
            {
                f.workflows.push(self.main_block()?);
            } else if self.is_kw("watch")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym(":"))
            {
                let w = self.watch(&f)?;
                f.workflows.push(w);
            } else if self.is_kw("task") {
                f.workflows.push(self.task_of_its_own()?);
            } else if self.is_kw("let") {
                f.models.push(self.model_decl()?);
            } else if self.is_kw("agent") {
                f.agents.push(self.agent()?);
            } else if self.at_tools() {
                self.file_tools(&mut f)?;
            } else if self.is_kw("test") {
                f.tests.push(self.test()?);
            } else if self.is_kw("eval")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "live")
                && matches!(self.peek_n(2), Tok::Str(_))
            {
                f.live_evals.push(self.live_eval()?);
            } else if self.is_kw("trial")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{"))
            {
                f.trials.push(self.trial_decl()?);
            } else if self.is_kw("eval") && matches!(self.peek_n(1), Tok::Str(_)) {
                f.evals.push(self.eval_decl()?);
            } else if self.is_kw("eval") && matches!(self.peek_n(1), Tok::Ident(_)) {
                f.eval_templates.push(self.eval_template()?);
            } else {
                return self.no_item();
            }
        }
        if self.uses_hub && !f.tools.iter().any(|e| e.hub) {
            f.tools.push(hub_tool());
        }
        f.applied = std::mem::take(&mut self.applied);
        f.asked = self.asked.take();
        f.used_failures = std::mem::take(&mut self.used_failures);
        f.aside = self.places_aside();
        Ok(f)
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_queue(&mut self, f: &mut File) -> PResult<()> {
        // `queue fixes: Fix by store`
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        self.expect_sym(":")?;
        let ty = self.ty()?;
        if !self.eat_kw("by") {
            return Err(format!(
                "line {line}: a queue says which field names an item: `queue {name}: Item by id`"
            ));
        }
        let by = self.ident()?;
        // `owned by reviews`: the agent whose workflows take its
        // items; `helped by care, social`: agents that may add to
        // them; `at most 3 taken`; `evidence Receipt`. In any order.
        let (mut owner, mut helpers, mut wip, mut evidence) = (None, vec![], None, None);
        let (mut tries, mut people, mut seen) = (None, vec![], vec![]);
        let (mut at_once, mut release, mut expires) = (false, None, None);
        loop {
            if self.is_kw("owned") && owner.is_none() {
                self.bump();
                if !self.eat_kw("by") {
                    return Err(format!(
                        "line {line}: a queue names the agent that owns it: `queue {name}: Item by id owned by reviews`"
                    ));
                }
                owner = Some(self.ident()?);
            } else if self.is_kw("helped") && helpers.is_empty() {
                self.bump();
                if !self.eat_kw("by") {
                    return Err(format!(
                        "line {line}: a queue names the agents that help with it: `queue {name}: Item by id owned by reviews helped by care, social`"
                    ));
                }
                helpers.push(self.ident()?);
                while self.eat_sym(",") {
                    helpers.push(self.ident()?);
                }
            } else if self.is_kw("at")
                && (wip.is_none() || tries.is_none())
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "most")
            {
                self.bump();
                self.bump();
                let n = self.int()?;
                if n >= 1 && wip.is_none() && self.eat_kw("taken") {
                    wip = Some(n);
                } else if n >= 1 && tries.is_none() && self.eat_kw("attempts") {
                    tries = Some(n);
                } else {
                    return Err(format!(
                        "line {line}: a queue limits the work in progress and how often a run may fail on an item, each once: `queue {name}: Item by id at most 3 taken at most 5 attempts`"
                    ));
                }
            } else if self.is_kw("evidence") && evidence.is_none() {
                self.bump();
                evidence = Some(self.ty()?);
            } else if people.is_empty() && self.eat_kw("for") {
                people.push(self.ident()?);
                while self.eat_sym(",") {
                    people.push(self.ident()?);
                }
            } else if seen.is_empty() && self.eat_kw("seen") {
                self.expect_kw("by")?;
                seen.push(self.ident()?);
                while self.eat_sym(",") {
                    seen.push(self.ident()?);
                }
            } else if !at_once && self.is_kw("begin") {
                self.begin_at_once()?;
                at_once = true;
            } else if release.is_none() && self.is_kw("release") {
                release = Some(self.lapse()?);
            } else if expires.is_none() && self.eat_kw("expires") {
                let long = match (self.eat_kw("in"), self.peek().clone()) {
                    (true, Tok::Dur(d)) if crate::expr::duration_ms(&d).is_some_and(|ms| ms > 0) => d,
                    _ => {
                        return self.stop(&format!(
                            "how long an item is for anybody, from when it is carried: `queue {name}: Item by id expires in 30m`"
                        ))
                    }
                };
                self.bump();
                let to = match self.eat_kw("to") {
                    true => Some(self.ident()?),
                    false => None,
                };
                expires = Some((long, to));
            } else {
                break;
            }
        }
        if at_once && people.is_empty() {
            return Err(format!(
                "line {line}: `begin at once` is said of work that people take: `queue {name}: ... for clerk begin at once`; what a run takes it is at already"
            ));
        }
        if release.is_some() && people.is_empty() {
            return Err(format!(
                "line {line}: `release after` is said of work that people take: `queue {name}: ... for clerk release after 2h`; what a run takes it lets go of when it ends"
            ));
        }
        f.queues.push(QueueDecl {
            name,
            ty,
            by,
            owner,
            helpers,
            wip,
            tries,
            evidence,
            people,
            seen,
            at_once,
            release,
            expires,
            line,
        });
        Ok(())
    }

    /// Whether `tools`, `api`, `db` or `handlers` begins here.
    fn at_tools(&self) -> bool {
        self.is_kw("tools")
            || self.is_kw("handlers")
            || (self.is_kw("api") && matches!(self.peek_n(1), Tok::Ident(_)))
            || (self.is_kw("db")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("{")))
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_tools(&mut self, f: &mut File) -> PResult<()> {
        if self.eat_kw("handlers") {
            let e = self.endpoint(true)?;
            f.handlers.extend(e.names.iter().cloned());
            f.handler_sets.push(e);
            return Ok(());
        }
        let mut e = if self.eat_kw("tools") {
            self.endpoint(false)?
        } else if self.eat_kw("api") {
            self.api()?
        } else {
            self.bump();
            self.db()?
        };
        Self::guard_rules(&mut e, &mut f.rules);
        f.tools.push(e);
        Ok(())
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_use(&mut self, f: &mut File) -> PResult<()> {
        let what = self.ident()?;
        match what.as_str() {
            "roles" => f.roles.extend(self.ident_block()?),
            "context" => self.context_block(f)?,
            // The engine's own tools. Asked for in several places,
            // they are one set.
            "tools" => {
                let line = self.line();
                let mut asked: Vec<String> = f
                    .tools
                    .iter()
                    .filter(|e| e.builtin)
                    .flat_map(|e| e.names.clone())
                    .collect();
                asked.extend(self.ident_block()?);
                f.tools.retain(|e| !e.builtin);
                f.tools.push(crate::builtin::endpoint(&asked, line)?);
            }
            // `use finance { invoice_paid }`: what another member of
            // the workspace makes public.
            member if matches!(self.peek(), Tok::Sym("{")) => {
                let line = self.line();
                let names = self.ident_block()?;
                f.uses.push(UseMember {
                    member: member.to_string(),
                    names,
                    line,
                });
            }
            _ => {
                return self.err(
                    "expected `roles`, `context`, `tools` or the name of a member of the workspace after `use`",
                )
            }
        }
        Ok(())
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_package(&mut self, f: &mut File) -> PResult<()> {
        // `package support from "https://..." at "v1.2.0"`, or
        // `package lib from "../shared/lib"`: another program's
        // folder, reached by its name.
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        if name.contains("::")
            || !name
                .chars()
                .next()
                .is_some_and(|c| c.is_lowercase() || c == '_')
        {
            return Err(format!(
                "line {line}: `package {name}`: a package is named by one plain word in small letters (`package support from ...`)"
            ));
        }
        self.bump();
        let source = plain(&self.raw_string()?);
        let at = if self.eat_kw("at") {
            Some(plain(&self.raw_string()?))
        } else {
            None
        };
        let brings = match self.eat_sym("{") {
            true => Some(self.package_brings(&name)?),
            false => None,
        };
        f.packages.push(PackageDecl {
            name,
            source,
            at,
            brings,
            line,
        });
        Ok(())
    }

    /// `{ tools: [store, crm(search as crm_search)]  agents: [care]  hosts:
    /// ["petstore.example"]  env: [STORE_KEY]  programs: ["npx"] }`.
    fn package_brings(&mut self, name: &str) -> PResult<Brings> {
        let mut b = Brings::default();
        let mut said: Vec<String> = vec![];
        while !self.is_sym("}") {
            let line = self.line();
            let key = self.ident()?;
            if said.contains(&key) {
                return Err(format!(
                    "line {line}: `package {name}` says `{key}` twice: write them in one list"
                ));
            }
            const SAYS: [&str; 6] = ["tools", "agents", "hosts", "env", "programs", "folders"];
            if !SAYS.contains(&key.as_str()) {
                return Err(format!(
                    "line {line}: between its braces a package has `tools` and `agents`, those of its own that it brings, and `hosts`, `env`, `programs` and `folders`, what they may reach; not `{key}`{}",
                    crate::check::near(&key, SAYS.into_iter())
                ));
            }
            self.expect_sym(":")?;
            self.expect_sym("[")?;
            while !self.is_sym("]") {
                let line = self.line();
                match key.as_str() {
                    "tools" => {
                        let set = self.ident()?;
                        let mut other = vec![];
                        if self.eat_sym("(") {
                            while !self.is_sym(")") {
                                let its = self.ident()?;
                                self.expect_kw("as")?;
                                other.push((its, self.ident()?));
                                self.eat_sym(",");
                            }
                            self.expect_sym(")")?;
                        }
                        b.tools.push((set, other, line));
                    }
                    "agents" => b.agents.push((self.ident()?, line)),
                    "env" => {
                        let var = self.ident()?;
                        b.env.push(var);
                    }
                    _ => {
                        let one = match self.peek() {
                            Tok::Ident(_) if key == "programs" => self.ident()?,
                            _ => plain(&self.raw_string()?),
                        };
                        if key == "hosts" {
                            if let Some(why) = crate::egress::pattern_problem(&one) {
                                return Err(format!("line {line}: `hosts`: {why}"));
                            }
                            b.hosts.push(one);
                        } else if key == "folders" {
                            b.folders.push(one);
                        } else {
                            b.programs.push(one);
                        }
                    }
                }
                self.eat_sym(",");
            }
            self.expect_sym("]")?;
            self.eat_sym(",");
            said.push(key);
        }
        self.expect_sym("}")?;
        Ok(b)
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_signal(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        self.expect_sym(":")?;
        let ty = self.ty()?;
        // `priority high`: what a run reads of each signal of this
        // name as `received.priority`.
        let priority = if self.is_kw("priority")
            && matches!(self.peek_n(1), Tok::Ident(w) if crate::ast::PRIORITIES.contains(&w.as_str()))
        {
            self.bump();
            Some(self.ident()?)
        } else {
            None
        };
        let kept = match self.is_kw("kept") && matches!(self.peek_n(1), Tok::Dur(_)) {
            true => {
                self.bump();
                let kept = self.duration("how long a signal is `kept`")?;
                let ms = crate::expr::duration_ms(&kept).unwrap_or(0);
                if !(1_000..=crate::ast::PARKED_MS).contains(&ms) {
                    return Err(format!(
                        "line {line}: `signal {name}` is `kept {kept}`: for a second at least, and ten years (`3650d`) at most"
                    ));
                }
                Some(kept)
            }
            false => None,
        };
        f.signals.push(SignalDecl {
            name,
            ty,
            priority,
            kept,
            line,
        });
        Ok(())
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_team(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        if f.team.is_some() {
            return Err(format!("line {line}: a program has one `team`"));
        }
        self.bump();
        self.bump();
        let mut team = Team {
            line,
            ..Default::default()
        };
        while !self.is_sym("}") {
            let l = self.line();
            if self.setting("goal")? {
                team.goal = Some(self.label()?);
            } else if self.eat_kw("metric") {
                let name = self.ident()?;
                self.expect_sym(":")?;
                let ty = self.ty()?;
                self.expect_sym("=")?;
                let start = match self.expr()? {
                    Expr::Lit(v) => v,
                    Expr::Neg(x) => match *x {
                        Expr::Lit(Value::Number(n)) => Value::from(-n.as_i64().unwrap_or(0)),
                        _ => {
                            return Err(format!(
                                "line {l}: a metric starts from a plain value: 0, \"\", false"
                            ))
                        }
                    },
                    Expr::Str(parts) if parts.iter().all(|p| matches!(p, Part::Lit(_))) => {
                        Value::String(
                            parts
                                .iter()
                                .map(|p| match p {
                                    Part::Lit(t) => t.as_str(),
                                    _ => "",
                                })
                                .collect(),
                        )
                    }
                    _ => {
                        return Err(format!(
                            "line {l}: a metric starts from a plain value: 0, \"\", false"
                        ))
                    }
                };
                team.metrics.push(Metric {
                    name,
                    ty,
                    start,
                    line: l,
                });
            } else if self.eat_kw("target") {
                let (e, src) = self.expr_src()?;
                team.targets.push((e, src, l));
            } else {
                return Err(format!(
                    "line {l}: a team holds `goal: \"...\"`, `metric name: Type = start` and `target condition`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        f.team = Some(team);
        Ok(())
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_policy(&mut self, f: &mut File) -> PResult<()> {
        self.bump();
        self.bump();
        while !self.is_sym("}") {
            let line = self.line();
            if self.is_kw("rule")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "for")
            {
                let r = self.autonomy_rule()?;
                f.autonomy_rules.push(r);
            } else if self.eat_kw("approve") {
                f.policy.extend(self.approve_line(line)?);
            } else if self.eat_kw("gate") {
                self.expect_kw("tool_call")?;
                let pattern = self.dotted()?;
                self.expect_sym("{")?;
                self.expect_kw("require")?;
                let (e, src) = self.expr_src()?;
                self.expect_sym("}")?;
                f.policy_gates.push(Hook::Gate(pattern, e, src));
                f.policy_gate_lines.push(line);
            } else if self.is_kw("tools")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "verified")
            {
                self.bump();
                self.bump();
                self.expect_kw("only")?;
                f.policy.push(Policy::VerifiedOnly(line));
            } else if self.is_kw("retries")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "idempotent")
            {
                // `retries idempotent only`
                self.bump();
                self.bump();
                self.expect_kw("only")?;
                f.policy.push(Policy::IdempotentRetries(line));
            } else if self.is_kw("only")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "verified")
            {
                // `only verified tools`
                self.bump();
                self.bump();
                self.expect_kw("tools")?;
                f.policy.push(Policy::VerifiedOnly(line));
            } else if matches!(self.peek(), Tok::Ident(_))
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "approves")
            {
                // `owner approves mail.* within 24h`
                let role = self.ident()?;
                self.bump();
                let pattern = self.dotted()?;
                let limit = if self.eat_kw("within") {
                    match self.bump() {
                        Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => Some(d),
                        _ => {
                            return Err(format!(
                                "line {line}: `within` takes a duration of a minute or more: 30m, 24h, 2d"
                            ))
                        }
                    }
                } else {
                    None
                };
                f.policy.push(Policy::Approve(pattern, role, limit, line));
            } else if self.is_kw("at") && matches!(self.peek_n(1), Tok::Ident(w) if w == "most") {
                // `at most 20 calls to mail.*`, `at most 300 turns`,
                // `at most 2.00 USD per day`
                self.bump();
                self.bump();
                let amount = match self.bump() {
                    Tok::Int(n) => n.to_string(),
                    Tok::Dec(d) => d,
                    Tok::Str(s) => plain(&s),
                    _ => {
                        return Err(format!(
                            "line {line}: `at most` takes a number: `at most 20 calls to set.tool`, `at most 300 turns`, `at most 2.00 USD`"
                        ))
                    }
                };
                let whole = amount.parse::<i64>().ok();
                // `at most 2000.00 EUR in total for bank.pay.amount`: beside
                // `at most 2.00 USD`, which is what the models may cost.
                if matches!(self.peek(), Tok::Ident(w) if crate::money::decimals(w).is_some())
                    && matches!(self.peek_n(1), Tok::Ident(w) if w == "in")
                {
                    let currency = self.ident()?;
                    let most = crate::money::Money::parse(&format!("{amount} {currency}"))
                        .map_err(|why| format!("line {line}: {why}"))?;
                    self.bump();
                    self.expect_kw("total")?;
                    self.expect_kw("for")?;
                    let path = self.dotted()?;
                    f.policy
                        .push(Self::total(&path, most.minor, Some(currency), line)?);
                } else if self.eat_kw("in") {
                    // `at most 100000 in total for shop.refund.cents`
                    self.expect_kw("total")?;
                    self.expect_kw("for")?;
                    let path = self.dotted()?;
                    let n =
                        whole.ok_or(format!("line {line}: a total of calls is a whole number"))?;
                    f.policy.push(Self::total(&path, n, None, line)?);
                } else if self.eat_kw("calls") {
                    self.expect_kw("to")?;
                    let pattern = self.dotted()?;
                    let n =
                        whole.ok_or(format!("line {line}: a number of calls is a whole number"))?;
                    f.policy.push(Policy::LimitCalls(pattern, n, line));
                } else if self.eat_kw("turns") {
                    let n =
                        whole.ok_or(format!("line {line}: a number of turns is a whole number"))?;
                    f.policy.push(Policy::LimitTurns(n, line));
                } else if matches!(self.peek(), Tok::Ident(w) if matches!(w.as_str(), "input" | "output"))
                    && matches!(self.peek_n(1), Tok::Ident(w) if w == "tokens")
                {
                    // `at most 200000 input tokens`
                    let side = if self.is_kw("input") {
                        TokenSide::Input
                    } else {
                        TokenSide::Output
                    };
                    self.bump();
                    self.bump();
                    let n = whole
                        .ok_or(format!("line {line}: a number of tokens is a whole number"))?;
                    f.policy.push(Policy::LimitTokens(side, n, line));
                } else if self.eat_kw("tokens") {
                    let n = whole
                        .ok_or(format!("line {line}: a number of tokens is a whole number"))?;
                    f.policy.push(Policy::LimitTokens(TokenSide::Both, n, line));
                } else if let Some(which) = self.run_limit_word() {
                    let n = whole.ok_or(format!(
                        "line {line}: a number of {} is a whole number",
                        which.word()
                    ))?;
                    f.policy.push(Policy::LimitRun(which, Some(n), line));
                } else {
                    let micros = decimal_micros(&amount).ok_or(format!(
                        "line {line}: `{amount}` is not an amount: write 2.00"
                    ))?;
                    // What follows the number says what it counts.
                    let named = matches!(self.peek(), Tok::Ident(c) if c.len() == 3 && c.chars().all(|x| x.is_ascii_uppercase()));
                    if !named {
                        return Err(format!(
                            "line {line}: `at most {amount}` of what? `calls to set.tool`, `turns`, or a currency: `at most {amount} USD`"
                        ));
                    }
                    let currency = self.ident()?;
                    let mut daily = false;
                    if self.eat_kw("per") {
                        match self.ident()?.as_str() {
                            "day" => daily = true,
                            "run" => {}
                            _ => {
                                return Err(format!(
                                    "line {line}: a money limit is `per run` or `per day`"
                                ))
                            }
                        }
                    }
                    f.policy
                        .push(Policy::LimitMoney(micros, currency, amount, daily, line));
                }
            } else if self.is_kw("keep")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "journals")
            {
                // `keep journals 90d`, `keep journals for 90d`, `keep
                // journals last 100`
                self.bump();
                self.bump();
                let last = self.eat_kw("last");
                if !last {
                    self.eat_kw("for");
                }
                match self.bump() {
                    Tok::Int(n) if last && n >= 1 => {
                        f.policy.push(Policy::KeepLast(n as usize, line));
                    }
                    _ if last => {
                        return Err(format!(
                            "line {line}: `keep journals last` takes how many finished runs of each workflow are kept: `keep journals last 100`"
                        ))
                    }
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 3_600_000) => {
                        f.policy.push(Policy::KeepJournals(d, line));
                    }
                    _ => {
                        return Err(format!(
                            "line {line}: `keep journals` takes a duration of an hour or more, `keep journals 90d`, or how many finished runs of each workflow, `keep journals last 100`"
                        ))
                    }
                }
            } else if self.is_kw("migrate")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "waiting")
            {
                // `migrate waiting runs auto`, `... ask for refund, intake`
                self.bump();
                self.bump();
                let usage = format!(
                    "line {line}: `migrate waiting runs auto`, `migrate waiting runs ask` or `migrate waiting runs never`, and `for refund, intake` to name workflows"
                );
                if !self.eat_kw("runs") {
                    return Err(usage);
                }
                let mode = self.ident()?;
                if !matches!(mode.as_str(), "auto" | "ask" | "never") {
                    return Err(usage);
                }
                let mut only = vec![];
                if self.eat_kw("for") {
                    only.push(self.ident()?);
                    while self.eat_sym(",") {
                        only.push(self.ident()?);
                    }
                }
                f.policy.push(Policy::Migrate(mode, only, line));
            } else if self.is_kw("keep")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "notes" || w == "carried")
            {
                // `keep notes 180d`, `keep carried 30d`
                self.bump();
                let what = self.ident()?;
                self.eat_kw("for");
                match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 3_600_000) => {
                        f.policy.push(Policy::KeepState(what, d, line));
                    }
                    _ => {
                        return Err(format!(
                            "line {line}: `keep {what}` takes a duration of an hour or more: `keep {what} 90d`"
                        ))
                    }
                }
            } else if self.is_kw("sign")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "journals")
            {
                // `sign journals with JOURNAL_KEY`
                self.bump();
                self.bump();
                if !self.eat_kw("with") {
                    return Err(format!(
                        "line {line}: `sign journals` says the variable that holds the key: `sign journals with JOURNAL_KEY`"
                    ));
                }
                let var = self.ident()?;
                if f.policy
                    .iter()
                    .any(|p| matches!(p, Policy::SignJournals(..)))
                {
                    return Err(format!("line {line}: a policy signs journals with one key"));
                }
                f.policy.push(Policy::SignJournals(var, line));
            } else if self.is_kw("redact") {
                // `redact emails, cards after 7d`
                self.bump();
                let mut kinds = vec![self.ident()?];
                while self.eat_sym(",") {
                    kinds.push(self.ident()?);
                }
                if !self.eat_kw("after") {
                    return Err(format!(
                        "line {line}: `redact` says after how long: `redact emails, cards after 7d` (a run's result is read from its journal; the caller needs time to read it)"
                    ));
                }
                match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => {
                        f.policy.push(Policy::Redact(kinds, d, line));
                    }
                    _ => {
                        return Err(format!(
                            "line {line}: `after` takes a duration of a minute or more: `redact emails after 7d`"
                        ))
                    }
                }
            } else if self.eat_kw("limit") {
                let l = self.limit_line(line, None)?;
                f.policy.push(l);
            } else if self.is_kw("mask")
                || self.is_kw("egress")
                || ((self.is_kw("deny") || self.is_kw("allow"))
                    && !matches!(self.peek_n(1), Tok::Ident(w) if w == "tools"))
            {
                self.data_or_egress(f, None)?;
            } else if (self.is_kw("deny") || self.is_kw("allow")) && self.is_kw_at(1, "tools") {
                let w = self.written();
                return self.stop(&format!(
                    "`{w} tools` is said of an agent: `policy for writer {{ {w} tools {} }}`",
                    if w == "deny" {
                        "mail.send"
                    } else {
                        "[crm.find]"
                    }
                ));
            } else if self.is_kw("suspend") || self.is_kw("pass") || self.is_kw("release") {
                let w = self.written();
                return self.stop(&format!(
                    "`{w}` is a setting of a question (`ask clerk -> paid: Approval {{ timeout 1d then abort  suspend up to 5d }}`): what a line `approve tool_call` says of time is `timeout 1d`, and no answer by then is a no"
                ));
            } else {
                return Err(format!(
                    "line {line}: a policy holds `role approves set.tool`, `at most N calls to set.tool`, `at most N turns`, `at most 2.00 USD`, `limit tokens 250000`, `gate tool_call ... {{ require ... }}`, `only verified tools`, `keep journals 90d`, `migrate waiting runs auto`, `sign journals with KEY`, `redact emails, cards after 7d`, `mask emails before model`, `deny cards to model *`, `allow ibans to tool bank.*` and `egress allow [host]` / `egress deny private`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(())
    }

    /// A branch of `file`, out of line: inlined, every branch shared one
    /// frame, large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn file_rule(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        self.expect_sym("(")?;
        let mut params = vec![];
        while !self.is_sym(")") {
            let pname = self.ident()?;
            self.expect_sym(":")?;
            params.push(Param {
                name: pname,
                ty: self.ty()?,
                default: None,
                untrusted: false,
                labels: Default::default(),
                doc: None,
            });
            self.eat_sym(",");
        }
        self.expect_sym(")")?;
        self.expect_sym("=")?;
        let (body, src) = self.expr_src()?;
        f.rules.push(RuleDecl {
            name,
            params,
            body,
            src,
            line,
        });
        Ok(())
    }

    /// `(name: Type, other: Type = value)`: the inputs of a workflow, a task
    /// of its own or an agent, the opening bracket already read.
    fn params(&mut self) -> PResult<Vec<Param>> {
        let mut params = vec![];
        while !self.is_sym(")") {
            params.push(self.input()?);
        }
        self.expect_sym(")")?;
        Ok(params)
    }

    /// `max_results: Int = 5`, with its comma: an input of a tool, what it
    /// is where a call leaves it out, and what `///` says of it.
    fn tool_input(&mut self, t: &mut ApiTool, api: bool) -> PResult<()> {
        let mut said = self.docs_before();
        let name = self.ident()?;
        self.expect_sym(":")?;
        t.inputs.push((name.clone(), self.ty()?));
        if self.is_kw("as") {
            t.sent_as.push(self.sent_as(&name, &t.name, api)?);
        }
        if self.eat_sym("=") {
            t.optional.push(name.clone());
            t.defaults.push((name.clone(), self.expr()?));
        }
        if self.is_kw("as") && matches!(self.peek_n(1), Tok::Str(_) | Tok::Ident(_)) {
            return self.stop(&format!(
                "where `{name}` goes is said before what it is when nothing is given: `{name}: Text as header \"X-Lang\" = \"en\"`"
            ));
        }
        self.eat_sym(",");
        said.extend(self.doc_after());
        if !said.is_empty() {
            t.about.push((name, said.join(" ")));
        }
        Ok(())
    }

    /// `as "page[size]"`, `as query "dry_run"`, `as header "If-Match"`, `as cookie "session"`,
    /// after the type of an input: what the service calls it, and where it
    /// reads it.
    fn sent_as(&mut self, input: &str, tool: &str, api: bool) -> PResult<(String, Place, String)> {
        let line = self.line();
        self.bump();
        let place = match self.peek() {
            Tok::Str(_) => Place::Own,
            Tok::Ident(w) if w == "query" && matches!(self.peek_n(1), Tok::Str(_)) => Place::Query,
            Tok::Ident(w) if w == "query" => Place::Queries,
            Tok::Ident(w) if w == "header" => Place::Header,
            Tok::Ident(w) if w == "cookie" => Place::Cookie,
            Tok::Ident(w) if w == "headers" => Place::Headers,
            _ => {
                return Err(format!(
                    "line {line}: tool `{tool}`: after `as` comes what the service calls `{input}`, in quotes: `as \"page[size]\"`, or `as query \"dry_run\"`, `as header \"If-Match\"`, `as cookie \"session\"`; of a map, `as query` or `as headers`"
                ))
            }
        };
        if place != Place::Own {
            self.bump();
        }
        let name = match place {
            Place::Queries | Place::Headers => String::new(),
            _ => self.raw_string()?.replace(OPEN, "{").replace(CLOSE, "}"),
        };
        // Of an MCP server a header of its request, and of a prompt a name,
        // which is said after its inputs: see `endpoint`.
        if !api && !matches!(place, Place::Own | Place::Header | Place::Headers) {
            return Err(Self::under_its_own(line, tool, input));
        }
        Ok((input.to_string(), place, name))
    }

    fn under_its_own(line: usize, tool: &str, input: &str) -> String {
        format!(
            "line {line}: tool `{tool}`: `{input}` is sent to its server under its own name, among what the tool takes: `as \"name\"`, `as query` and `as cookie` are for a tool of an `api`, whose request the program writes. A header of the call is `{input}: Text as header \"X-Name\"`"
        )
    }

    /// `depth: Int = 1`, with its comma, and what `///` says of it: before
    /// it, or after it on its line.
    fn input(&mut self) -> PResult<Param> {
        let mut said = self.docs_before();
        let name = self.binder("an input")?;
        self.expect_sym(":")?;
        let ty = self.ty()?;
        let (untrusted, labels) = self.eat_marks()?;
        let default = if self.eat_sym("=") {
            Some(self.expr()?)
        } else {
            None
        };
        self.eat_sym(",");
        said.extend(self.doc_after());
        Ok(Param {
            name,
            ty,
            default,
            untrusted,
            labels,
            doc: (!said.is_empty()).then(|| said.join(" ")),
        })
    }

    /// `writer`, `writer(company, "warm")` or `writer(company, tone: "warm")`:
    /// an agent and what it is given, in order or by name.
    fn agent_ref(&mut self) -> PResult<AgentRef> {
        let line = self.line();
        if matches!(self.peek(), Tok::Ident(k) if matches!(k.as_str(), "match" | "if"))
            && !matches!(self.peek_n(1), Tok::Sym("(" | "."))
        {
            return self.stop(habits::AN_AGENT_CHOSEN);
        }
        let name = self.ident()?;
        let (mut args, mut names, mut path) = (vec![], vec![], vec![]);
        if self.is_sym("(") {
            (args, names) = self.given(&name)?;
        } else {
            // `desk.worker`: the agent a value holds.
            while self.eat_sym(".") {
                path.push(self.ident()?);
            }
        }
        Ok(AgentRef {
            name,
            args,
            names,
            handed: false,
            path,
            line,
        })
    }

    /// `(a, b)`, `(name: a, other: b)`, or first the one then the other:
    /// what a workflow or an agent is given, in order or by name. Which
    /// name goes where is settled once the whole program is read.
    fn given(&mut self, what: &str) -> PResult<(Vec<Expr>, Vec<Option<String>>)> {
        let line = self.line();
        self.expect_sym("(")?;
        let mut args = vec![];
        let mut names: Vec<Option<String>> = vec![];
        while !self.is_sym(")") {
            let by_name =
                matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_n(1), Tok::Sym(":"));
            if by_name {
                let n = self.ident()?;
                self.bump();
                if names.iter().any(|x| x.as_deref() == Some(n.as_str())) {
                    return Err(format!("line {line}: `{what}(...)` gives `{n}` twice"));
                }
                names.push(Some(n));
            } else if names.iter().any(|n| n.is_some()) {
                return Err(format!(
                    "line {line}: `{what}(...)`: once a value is given by name, those after it are too"
                ));
            } else {
                names.push(None);
            }
            args.push(self.expr()?);
            self.eat_sym(",");
        }
        self.expect_sym(")")?;
        if names.iter().all(|n| n.is_none()) {
            names.clear();
        }
        Ok((args, names))
    }

    /// The address of a service, which is held to being one: the words of a
    /// string stand as they are written here, and a name in braces would be sent
    /// to as such. (A database's says its kind, and `db.rs` reads it.)
    fn address(&mut self, what: &str) -> PResult<(Option<String>, Option<String>)> {
        self.address_of(what, false, false)
    }

    /// `parts`: whether a call may fill in some of it; `a_server`: it is that of
    /// an MCP server, whose tools have no path.
    fn address_of(
        &mut self,
        what: &str,
        parts: bool,
        a_server: bool,
    ) -> PResult<(Option<String>, Option<String>)> {
        let line = self.line();
        let at = self.place(what)?;
        if let Some(said) = &at.0 {
            let whole = parts && crate::hosts::whole(said).is_some();
            let is_one = said.contains("://") || said.is_empty() || whole;
            if said.contains('{') && !parts || !is_one {
                return Err(format!(
                    "line {line}: {what}: `url` is an address (\"https://...\"), or the NAME of a variable that holds one: \"{said}\" is neither. {}",
                    match (a_server, parts) {
                        (true, true) => "What differs from one call to the next is an input of its tools, which the server asks for, or a part of the address (`\"https://{shop}.example.com/mcp\"`)",
                        (true, false) => "It is the same for every call",
                        _ => "It is the same for every call; what differs from one to the next stands in the path of a tool (`post \"/orders/{id}\"`)",
                    }
                ));
            }
            let scheme = said.split_once("://").map_or("", |(s, _)| s);
            let scheme = scheme.to_ascii_lowercase();
            if matches!(scheme.as_str(), "ws" | "wss") {
                return Err(format!(
                    "line {line}: {what}: \"{said}\" is a web socket, which stays open and speaks both ways: a service is asked, and answers, over https (`url: \"https://...\"`). What speaks on a socket of its own is put behind a small server, or gives its news as signals"
                ));
            }
            if !matches!(scheme.as_str(), "" | "http" | "https") {
                return Err(format!(
                    "line {line}: {what}: \"{said}\": a service is asked over https (`url: \"https://...\"`), not `{scheme}`{}",
                    match scheme.starts_with("grpc") {
                        true => ". One that speaks gRPC is too: its `proto: \"orders.proto\"` says that it does",
                        false => "",
                    }
                ));
            }
        }
        Ok(at)
    }

    /// `hosts: ["*.partner.example"]`: where the addresses may be that come
    /// with a call.
    fn hosts(&mut self, what: &str, line: usize, into: &mut Vec<String>) -> PResult<()> {
        if !into.is_empty() {
            return Err(format!("line {line}: {what} has two `hosts`"));
        }
        self.expect_sym("[")?;
        while !self.is_sym("]") {
            into.push(self.string()?);
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        match into.is_empty() {
            true => Err(format!("line {line}: {what}: `hosts` names the hosts its addresses may be at: `hosts: [\"*.partner.example\"]`")),
            false => Ok(()),
        }
    }

    /// An address: written out, or the NAME of a variable that holds it.
    fn place(&mut self, what: &str) -> PResult<(Option<String>, Option<String>)> {
        let line = self.line();
        match self.peek().clone() {
            Tok::Str(_) => {
                let said = self.string()?;
                if let Some(what) = crate::net::key_in(&said) {
                    return Err(format!(
                        "line {line}: {what}, and a key is never written in a program: the whole address can be the value of a variable (`SERVICE_URL`), or the key goes beside it, by the name of the variable that holds it (`key: SERVICE_KEY`, `basic {{ user: SERVICE_USER  password: SERVICE_PASSWORD }}`)"
                    ));
                }
                Ok((Some(said), None))
            }
            Tok::Ident(var)
                if var.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                    && var.chars().next().is_some_and(|c| c.is_ascii_uppercase()) =>
            {
                self.bump();
                Ok((None, Some(var)))
            }
            _ => Err(format!(
                "line {line}: {what}: `url` is an address (\"https://...\"), or the NAME of a variable that holds one, in capitals (`url: SERVICE_URL`)"
            )),
        }
    }

    fn agent(&mut self) -> PResult<AgentDecl> {
        let mut a = AgentDecl {
            line: self.line(),
            ..Default::default()
        };
        // What the model's place in the catalogue says it does, and what
        // `does:` says: one of them, or both the same.
        let mut from_hub: Option<crate::catalogue::Kind> = None;
        let mut said_does: Option<crate::catalogue::Kind> = None;
        self.bump();
        a.name = self.binder("an agent")?;
        // `agent writer(company: Text, tone: Text = "warm")`: what it is given.
        if self.eat_sym("(") {
            a.params = self.params()?;
        }
        // `agent qwen35 from small { model: ... }`: what `small` says, but
        // for what this one writes.
        if self.is_kw("from") {
            self.bump();
            let line = self.line();
            a.base = Some((self.ident()?, line));
        }
        self.expect_sym("{")?;
        let origin = format!("agent {}", a.name);
        while !self.is_sym("}") {
            // House rules: `persona { }`, `ensure`, `forbid`, `fix:`,
            // `disclose:`, and the sets attached with `rules: [a, b]`.
            if self.house_line(&origin, &mut a.own_house)? {
                self.eat_sym(",");
                continue;
            }
            // Those of the agent it starts from are said too, but for one it
            // writes itself.
            if self.is_kw("headers") && matches!(self.peek_n(1), Tok::Sym("{" | ":")) {
                let line = self.line();
                self.headers(&mut a.headers)?;
                let ours = ["a2a-version", "anthropic-version", "x-api-key"];
                let said = |h: &&Header| ours.contains(&h.name.to_ascii_lowercase().as_str());
                if let Some(h) = a.headers.iter().find(said) {
                    return Err(format!(
                        "line {line}: agent `{}`: the engine writes the header \"{}\" itself{}",
                        a.name,
                        h.name,
                        match h.name.eq_ignore_ascii_case("x-api-key") {
                            true => " (the agent's key is `key: NAME_OF_A_VARIABLE`)",
                            false => "",
                        }
                    ));
                }
                self.eat_sym(",");
                continue;
            }
            if self.setting("rules")? {
                let line = self.line();
                for name in self.ident_list()? {
                    if a.rule_sets.iter().any(|(n, _)| n == &name) {
                        return Err(format!(
                            "line {line}: agent `{}` attaches the rules `{name}` twice",
                            a.name
                        ));
                    }
                    a.rule_sets.push((name, line));
                }
                self.eat_sym(",");
                continue;
            }
            // `oauth: vertex`, `aws { ... }`: signed in to, in place of a key.
            let word = match self.peek() {
                Tok::Ident(w) => w.clone(),
                _ => String::new(),
            };
            let mut door = a.door.take().unwrap_or_else(|| {
                Box::new(Endpoint {
                    name: format!("agent {}", a.name),
                    line: a.line,
                    ..Default::default()
                })
            });
            if self.signs_in(&mut door)? {
                a.door = Some(door);
                a.set.push(word);
                self.eat_sym(",");
                continue;
            }
            if door.way_in().is_some() || door.signed_by.is_some() {
                a.door = Some(door);
            }
            let line = self.line();
            let key = self.ident()?;
            a.set.push(key.clone());
            // `quarantined`: a flag, with no value.
            if key == "quarantined" && !self.is_sym(":") {
                a.quarantined = true;
                self.eat_sym(",");
                continue;
            }
            if key == "price" && self.is_sym("{") {
                if a.price.is_some() {
                    return Err(format!(
                        "line {}: agent `{}` has two prices",
                        self.line(),
                        a.name
                    ));
                }
                let (i, o, currency, [cached, searches]) = self.price()?;
                a.price = Some((i, o, currency));
                a.cached_price = cached;
                a.search_price = searches;
                continue;
            }
            if key == "choices" && self.is_sym("{") {
                if a.choices.is_some() {
                    return Err(format!("line {line}: agent `{}` has two `choices`", a.name));
                }
                a.choices = Some((self.agent_choices()?, line));
                self.eat_sym(",");
                continue;
            }
            // `on fail { retry 2  notify owner "..."  abort }`: what happens
            // when a task this agent performs is out of attempts.
            if key == "on" && self.is_kw("fail") {
                self.bump();
                let said = self.fail_block()?;
                let (mut list, at) = a.on_fail.take().unwrap_or((vec![], line));
                crate::failure::join(&mut list, said)
                    .map_err(|m| format!("line {line}: agent `{}` has {m}", a.name))?;
                a.on_fail = Some((list, at));
                continue;
            }
            // `tools += [solver]`: beside those of the agent it starts from.
            if self.is_sym("+=") {
                if !matches!(key.as_str(), "system" | "tools" | "knows" | "can") {
                    return self.stop(&format!(
                        "`+=` adds to what the agent it starts from says, for `system`, `tools`, `knows` and `can` (`skills`, `headers`, `parameters`, `metadata` and house rules add up by themselves): `{key}: ...` takes the place of the other's"
                    ));
                }
                if a.base.is_none() {
                    return self.stop(&format!(
                        "`{key} += ...` adds to what the agent it starts from says, and `{0}` starts from none: `agent {0} from other {{ ... }}`, or `{key}: ...`",
                        a.name
                    ));
                }
                self.bump();
                a.adds.push(key.clone());
            } else {
                self.expect_sym(":")?;
            }
            // `thinking: none`: the agent leaves it unsaid, whatever the
            // agent it starts from says of it.
            if matches!(self.peek(), Tok::Ident(n) if n == "none")
                && matches!(
                    key.as_str(),
                    "thinking"
                        | "tool_calls"
                        | "interface"
                        | "max_tokens"
                        | "max_turns"
                        | "key"
                        | "system"
                        | "price"
                        | "timeout"
                        | "rest"
                        | "voice"
                        | "size"
                        | "language"
                        | "takes"
                        | "hears"
                        | "max_file"
                        | "max_turn_files"
                        | "long_messages"
                        | "long_answers"
                        | "long_conversation"
                        | "serve"
                        | "temperature"
                        | "top_p"
                        | "seed"
                        | "stop"
                )
            {
                self.bump();
                match key.as_str() {
                    "takes" => a.takes = None,
                    "hears" => a.hears = None,
                    "max_file" => a.max_file = None,
                    "max_turn_files" => a.max_turn_files = None,
                    "long_messages" => a.long_messages = None,
                    "long_answers" => a.long_answers = None,
                    "long_conversation" => a.long_conversation = None,
                    "temperature" => a.temperature = None,
                    "top_p" => a.top_p = None,
                    "seed" => a.seed = None,
                    "stop" => a.stop.clear(),
                    _ => {}
                }
                self.eat_sym(",");
                continue;
            }
            // A setting written as the name of one of the agent's inputs is
            // given by whoever names the agent.
            let input = match self.peek() {
                Tok::Ident(n) if a.params.iter().any(|p| &p.name == n) => Some(n.clone()),
                _ => None,
            };
            if let Some(input) = input {
                match key.as_str() {
                    "system" => {
                        self.bump();
                        a.system_parts = Some(vec![Part::Expr(Expr::Var(input))]);
                    }
                    "model" | "url" | "thinking" | "max_tokens" | "max_turns" => {
                        self.bump();
                        a.given.retain(|(k, _)| k != &key);
                        a.given.push((key, input));
                    }
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `{key}` is written out: an input can give `system`, `model`, `url`, `thinking`, `max_tokens` and `max_turns`",
                            a.name
                        ))
                    }
                }
                self.eat_sym(",");
                continue;
            }
            match key.as_str() {
                "provider" => a.provider = self.ident()?,
                // `hub::text::qwen_0_5b`, `hub::text("owner/name", "q4_k_m")`:
                // fetched once.
                "model" if self.at_hub() => {
                    let m = self.hub_model()?;
                    a.model = m.file.clone();
                    a.source = Some((m.repo, m.file));
                    a.with = m.with;
                    a.served = m.serve;
                    from_hub = Some(m.kind);
                }
                // `does: speech_to_text`: what a model that is not of the
                // hub does.
                "does" => {
                    if let Tok::Str(_) = self.peek() {
                        return self.stop(&format!(
                            "`does` is the kind of model, a word without quotes ({}): what the agent is for is said in its `system: \"...\"`",
                            crate::catalogue::KINDS
                                .iter()
                                .map(|k| format!("`{}`", k.word()))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    let word = self.ident()?;
                    let Some(kind) = crate::catalogue::Kind::of(&word) else {
                        return Err(format!(
                            "line {}: agent `{}`: `does` is {}, not `{word}`",
                            a.line,
                            a.name,
                            crate::catalogue::KINDS
                                .iter()
                                .map(|k| format!("`{}`", k.word()))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    };
                    said_does = Some(kind);
                }
                "model" if matches!(self.peek(), Tok::Ident(_)) => {
                    a.model_ref = Some(self.ident()?)
                }
                "model" => a.model = self.string()?,
                "serve" => a.serve = Some(self.string()?),
                "voice" => a.voice = Some(self.string()?),
                "size" => a.size = Some(self.string()?),
                "language" => a.language = Some(self.string()?),
                // What the model is sent as the file itself, and who
                // writes down what it cannot hear.
                "takes" => {
                    let said = self.ident_list()?;
                    for w in &said {
                        if !crate::seen::TAKES.contains(&w.as_str()) {
                            return Err(format!(
                                "line {line}: agent `{}`: `takes` lists what its model is sent as the file itself: {}, not `{w}`",
                                a.name,
                                crate::seen::TAKES.map(|t| format!("`{t}`")).join(", ")
                            ));
                        }
                    }
                    a.takes = Some(said);
                }
                "hears" => a.hears = Some(self.ident()?),
                "long_messages" => a.long_messages = Some(self.condensed(&key, &a.name)?),
                "long_answers" => a.long_answers = Some(self.condensed(&key, &a.name)?),
                "long_conversation" => {
                    a.long_conversation = Some(self.condensed(&key, &a.name)?)
                }
                "max_file" | "max_turn_files" => {
                    let said = self.string()?;
                    let Some(n) = crate::seen::bytes_said(&said) else {
                        return Err(format!(
                            "line {line}: agent `{}`: `{key}` is a size: `{key}: \"20 MB\"` (B, KB, MB or GB)",
                            a.name
                        ));
                    };
                    if key == "max_file" {
                        a.max_file = Some(n);
                    } else {
                        a.max_turn_files = Some(n);
                    }
                }
                "url" => {
                    let what = format!("agent `{}`", a.name);
                    (a.url, a.url_var) = self.address(&what)?;
                }
                "key" => a.key = Some(self.key_name()?),
                // The text itself, or the name of an imported file.
                "system"
                    if matches!(self.peek(), Tok::Ident(_))
                        && matches!(self.peek_n(1), Tok::Sym("(")) =>
                {
                    a.system_parts = Some(vec![Part::Expr(self.expr()?)]);
                    a.system = None;
                }
                "system" if matches!(self.peek(), Tok::Ident(_)) => a.system_ref = Some(self.ident()?),
                // Values are written into it as into any text: the agent's
                // inputs and the imported texts. With none, it is the text.
                "system" => {
                    let raw = self.raw_string()?;
                    let parts = self.parts(&raw, line)?;
                    if parts.iter().any(|p| matches!(p, Part::Expr(_))) {
                        a.system_parts = Some(parts);
                        a.system = None;
                    } else {
                        a.system_parts = None;
                        a.system = Some(plain(&raw));
                    }
                }
                "thinking" => a.thinking = Some(self.ident()?),
                "quarantined" => match self.ident()?.as_str() {
                    "true" | "yes" => a.quarantined = true,
                    "false" | "no" => a.quarantined = false,
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: write `quarantined` alone",
                            a.name
                        ))
                    }
                },
                "record" => match self.ident()?.as_str() {
                    "result" => a.unrecorded = true,
                    "all" => a.unrecorded = false,
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `record` is `all`, what every agent has, or `result`: what it was asked, what it said and what its tools answered are then not written in the run's journal",
                            a.name
                        ))
                    }
                },
                "spotlight" => {
                    let w = self.ident()?;
                    match Spot::of(&w) {
                        Some(sp) => a.spotlight = Some(sp),
                        None => {
                            return Err(format!(
                                "line {line}: agent `{}`: `spotlight` is `datamark` or `delimit`, not `{w}`",
                                a.name
                            ))
                        }
                    }
                }
                // `skills: [refunds, shipping]`, or `skills: none`.
                "skills" if matches!(self.peek(), Tok::Ident(n) if n == "none") => {
                    self.bump();
                    a.skills.clear();
                    a.skills_none = true;
                }
                "skills" if self.is_sym("[") => {
                    a.skills = self.ident_list()?;
                    a.skills_none = false;
                }
                "skills" => {
                    return Err(format!(
                        "line {line}: agent `{}`: `skills` is a list of the skills the program declares: `skills: [refunds, shipping]`, or `skills: none`",
                        a.name
                    ))
                }
                // What a provider is sent besides the words.
                "parameters" => a.parameters = self.facts("parameters")?,
                "metadata" => a.metadata = self.facts("metadata")?,
                "temperature" => a.temperature = Some(self.thousandths(&a.name, "temperature", 2000)?),
                "top_p" => a.top_p = Some(self.thousandths(&a.name, "top_p", 1000)?),
                "seed" => match self.bump() {
                    Tok::Int(n) => a.seed = Some(n),
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `seed` is a whole number: `seed: 7`",
                            a.name
                        ))
                    }
                },
                "stop" => {
                    a.stop.clear();
                    self.expect_sym("[")?;
                    while !self.is_sym("]") {
                        a.stop.push(self.string()?);
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                    if a.stop.is_empty() || a.stop.iter().any(|w| w.is_empty()) {
                        return Err(format!(
                            "line {line}: agent `{}`: `stop` is a list of words that end the reply, none of them empty: `stop: [\"END\"]`",
                            a.name
                        ));
                    }
                }
                "tool_calls" => a.tool_calls = Some(self.ident()?),
                "interface" => a.interface = Some(self.ident()?),
                "max_tokens" => a.max_tokens = Some(self.int()?),
                "max_turns" => a.max_turns = Some(self.int()?),
                "tries" => match self.bump() {
                    Tok::Int(n @ 1..=20) => a.tries = Some(n as u64),
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `tries` is how many times one request is sent at most while the provider is busy or briefly down: from 1 (sent once, and its failure is the program's) to 20",
                            a.name
                        ))
                    }
                },
                // What it is good for: `can: ["French", "contracts"]`.
                "can" => {
                    a.can.clear();
                    let says = format!(
                        "line {line}: agent `{}`: `can` is a list of the things it is good for, each in a few words between quotes: `can: [\"French\", \"contracts\"]`",
                        a.name
                    );
                    if !self.eat_sym("[") {
                        return Err(says);
                    }
                    while !self.is_sym("]") {
                        let Tok::Str(one) = self.bump() else {
                            return Err(says);
                        };
                        if one.trim().is_empty() || one.contains(['{', '\n']) || a.can.contains(&one)
                        {
                            return Err(says);
                        }
                        a.can.push(one);
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                }
                // What the model can hold, and what it cannot do: said once
                // so that the engine can check before it asks.
                "port" => match self.bump() {
                    Tok::Int(n) if (1..=65535).contains(&n) => a.port = Some(n as u16),
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `port` is where its local model is served, a whole number from 1 to 65535: `port: 8091`",
                            a.name
                        ))
                    }
                },
                "context" => match self.bump() {
                    Tok::Int(n) if (1..=100_000_000).contains(&n) => a.context = Some(n),
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `context` is the tokens the model holds, a whole number: `context: 8192`",
                            a.name
                        ))
                    }
                },
                "tools" if self.is_sym("[") => {
                    let (tools, fixed, sometimes) = self.offered_list()?;
                    if let Some(n) = (fixed.first().map(|x| &x.tool))
                        .or(sometimes.first().map(|x| &x.name))
                    {
                        return Err(format!(
                            "line {line}: agent `{}`: the tools an agent brings are named alone, `tools: [{n}]`: an input the program gives, or a condition, is said by the task (`tools: [{n}(customer: order.customer)]`, `tools: [{n} when verified]`)",
                            a.name
                        ));
                    }
                    a.tools = tools;
                }
                "tools" => match self.ident()?.as_str() {
                    "none" => a.no_tools = true,
                    other => {
                        return Err(format!(
                            "line {line}: agent `{}`: `tools` is the list of those it brings to every task it does, `tools: [{other}]`, or `none`, for a model that cannot call any",
                            a.name
                        ))
                    }
                },
                "knows" => {
                    a.knows = self.knows_list()?;
                    if let Some(k) = a.knows.iter().find(|k| k.about.is_some()) {
                        return Err(format!(
                            "line {line}: agent `{}`: what it knows is looked up by the goal of the task it does, `knows: [{}]`: `about` is said by a task",
                            a.name, k.source
                        ));
                    }
                }
                "timeout" => a.timeout = Some(self.set_time("`timeout` is a duration: `timeout: 10m`", 0)?),
                "quiet" => a.quiet = Some(self.silence()?),
                "poll" => a.poll = Some(self.between_looks()?),
                "poll_interval" | "polling_interval" | "poll_every" => {
                    return self.stop(&format!(
                        "how long an agent of another program is left alone between two looks at its task is `poll: 10s`, not `{key}`"
                    ))
                }
                "concurrent" => match self.bump() {
                    Tok::Int(n) if (1..=10_000).contains(&n) => a.concurrent = Some(n as u64),
                    _ => {
                        return Err(format!(
                            "line {line}: agent `{}`: `concurrent` is how many requests to its model may be under way at once, a whole number, 1 or more: `concurrent: 4`",
                            a.name
                        ))
                    }
                },
                "concurrency" | "max_concurrency" | "max_concurrent" | "max_parallel"
                | "parallel" | "at_once" => {
                    return self.stop(&format!(
                        "how many requests to an agent's model may be under way at once is `concurrent: 4`, not `{key}`"
                    ))
                }
                "rest" => a.rest = Some(self.rest_after()?),
                "handoffs" | "handoff" | "speakers" | "agents" | "subagents" | "sub_agents"
                | "transfer_to" => {
                    return self.stop(&format!(
                        "whom an agent may give its work to is said in the task, not in the agent: `handoffs: [billing, tech] up to 4` beside its `by: {}` (each goes on in the same conversation), or `speakers: [...]`, where `{}` leads and the others say their words",
                        a.name, a.name
                    ))
                }
                // As other tools call it.
                "trip" | "breaker" | "circuit_breaker" | "cooldown" | "cool_down" => {
                    return self.stop(&format!(
                        "an agent has no `{key}`: `rest: 10m after 5 failures` leaves it alone for ten minutes once its service failed five times in a row, over all the runs"
                    ))
                }
                _ => {
                    return Err(format!(
                        "line {}: an agent takes `provider`, `model`, `does`, `serve`, `url`, `key` (or a sign-in: `oauth`, `basic`, `digest`, `aws`, `oci`), `headers`, `system`, `thinking`, `tool_calls`, `interface`, `tools`, `knows`, `skills`, `context`, `long_messages`, `long_answers`, `long_conversation`, `max_tokens`, `max_turns`, `tries`, `can`, `temperature`, `top_p`, `stop`, `seed`, `parameters`, `metadata`, `timeout`, `quiet`, `poll`, `concurrent`, `rest`, `price`, `choices`, `voice`, `size`, `language`, `takes`, `hears`, `max_file`, `max_turn_files`, `rules`, `quarantined`, `spotlight`, `record`, `on fail`, and house rules (`persona`, `ensure`, `forbid`, `fix`, `disclose`), not `{key}`{}",
                        self.line(),
                        crate::check::near(
                            &key,
                            [
                                "provider", "model", "does", "serve", "url", "key", "oauth", "basic", "digest", "aws", "oci", "headers", "system",
                                "thinking", "tool_calls", "interface", "tools", "knows", "skills", "context", "long_messages", "long_answers", "long_conversation", "max_tokens", "max_turns", "timeout", "quiet", "poll", "concurrent", "rest", "tries", "can",
                                "price", "choices", "voice", "size", "language", "takes", "hears", "max_file", "max_turn_files", "temperature", "top_p", "stop", "seed", "parameters", "metadata", "rules", "quarantined", "spotlight", "record"
                            ]
                            .into_iter()
                        )
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if let (Some(hub), Some(said)) = (from_hub, said_does) {
            if hub != said {
                return Err(format!(
                    "line {}: agent `{}`: its model is one that {} (`hub::{}`), and `does` says `{}`",
                    a.line,
                    a.name,
                    hub.says(),
                    hub.word(),
                    said.word()
                ));
            }
        }
        // A model that calls no tools is asked for its result directly, as
        // a model behind `tool_calls: json` is.
        if a.no_tools && a.provider == "openai" && a.tool_calls.is_none() {
            a.tool_calls = Some("json".into());
        }
        // An agent that answers in words is what it always was.
        a.does = said_does
            .or(from_hub)
            .filter(|k| *k != crate::catalogue::Kind::Text);
        Ok(a)
    }

    /// `0.2`, `1`, `0.95`: a number of at most three decimals, in
    /// thousandths, no more than `most` of them.
    fn thousandths(&mut self, agent: &str, key: &str, most: i64) -> PResult<i64> {
        let line = self.line();
        let text = match self.bump() {
            Tok::Int(n) => n.to_string(),
            Tok::Dec(d) => d,
            _ => String::new(),
        };
        let milli = decimal_micros(&text)
            .filter(|m| m % 1000 == 0)
            .map(|m| m / 1000)
            .filter(|m| (0..=most).contains(m));
        milli.ok_or_else(|| {
            format!(
                "line {line}: agent `{agent}`: `{key}` is a number from 0 to {}, of at most three decimals: `{key}: {}`",
                most / 1000,
                if most > 1000 { "0.2" } else { "0.9" }
            )
        })
    }

    /// One line of house rules, in an agent or in a `rules` set: `persona
    /// { role: "…" voice: "…" language: de }`, `ensure …`, `forbid … else
    /// "…"`, `fix: …`, `disclose: "…"`. Whether one was there.
    fn house_line(&mut self, origin: &str, h: &mut crate::house::HouseRules) -> PResult<bool> {
        use crate::house::*;
        let line = self.line();
        if self.is_kw("persona") && matches!(self.peek_n(1), Tok::Sym("{")) {
            self.bump();
            self.bump();
            while !self.is_sym("}") {
                let l = self.line();
                let field = self.ident()?;
                self.expect_sym(":")?;
                let (parts, src) = match (field.as_str(), self.peek().clone()) {
                    ("language", Tok::Ident(code)) => {
                        self.bump();
                        (vec![Part::Lit(code.clone())], code)
                    }
                    ("role" | "voice" | "language", Tok::Str(_)) => {
                        let raw = self.raw_string()?;
                        (self.parts(&raw, l)?, plain(&raw))
                    }
                    ("role" | "voice" | "language", _) => {
                        return Err(format!(
                            "line {l}: persona `{field}` is a text: `{field}: \"…\"`"
                        ))
                    }
                    _ => {
                        return Err(format!(
                        "line {l}: a persona holds `role`, `voice` and `language`, not `{field}`"
                    ))
                    }
                };
                h.persona.push(PersonaItem {
                    field,
                    parts,
                    src,
                    origin: origin.to_string(),
                    line: l,
                });
                self.eat_sym(",");
            }
            self.expect_sym("}")?;
            return Ok(true);
        }
        if self.is_kw("ensure") {
            let mut en = self.ensure()?;
            if matches!(&en, Ensure::Judge(_, _, Some(by), _) if !by.agents.is_empty()) {
                return self
                    .err("a house rule is judged by the agent it is written for: leave out `by`");
            }
            match &mut en {
                Ensure::Expr(_, src, _) | Ensure::Should(_, src, _) => {
                    *src = format!("{origin}: {src}")
                }
                Ensure::Judge(_, text, ..) => *text = format!("{origin}: {text}"),
            }
            h.checks.push(HouseCheck {
                ensure: en,
                origin: origin.to_string(),
                line,
            });
            return Ok(true);
        }
        if self.is_kw("forbid") && !matches!(self.peek_n(1), Tok::Sym(":")) {
            self.bump();
            let (e, src) = self.expr_src()?;
            let says = if self.is_kw("else") && matches!(self.peek_n(1), Tok::Str(_)) {
                self.bump();
                let raw = self.raw_string()?;
                Some(self.parts(&raw, line)?)
            } else {
                None
            };
            let en = Ensure::Expr(
                Expr::Not(Box::new(e)),
                format!("{origin}: forbid {src}"),
                says,
            );
            h.checks.push(HouseCheck {
                ensure: en,
                origin: origin.to_string(),
                line,
            });
            return Ok(true);
        }
        if self.setting("fix")? {
            let (expr, src) = self.expr_src()?;
            h.fixes.push(HouseFix {
                expr,
                src,
                origin: origin.to_string(),
                line,
            });
            return Ok(true);
        }
        if self.setting("disclose")? {
            let text = self.string()?;
            if text.trim().is_empty() {
                return Err(format!("line {line}: `disclose` is the words to be present: `disclose: \"I am an AI assistant.\"`"));
            }
            h.disclose.push(Disclosure {
                text,
                origin: origin.to_string(),
                line,
            });
            return Ok(true);
        }
        Ok(false)
    }

    /// `rules maison { persona { … } ensure … forbid … fix: … disclose: "…" }`.
    /// `rubric brand_voice { "speaks as 'we'"  should "one emoji at most" }`
    fn rubric(&mut self) -> PResult<RubricDecl> {
        let line = self.line();
        self.expect_kw("rubric")?;
        let name = self.ident()?;
        self.expect_sym("{")?;
        let mut criteria: Vec<Criterion> = vec![];
        while !self.is_sym("}") {
            let l = self.line();
            let must = if self.eat_kw("must") {
                true
            } else {
                !self.eat_kw("should")
            };
            if !matches!(self.peek(), Tok::Str(_)) {
                return Err(format!(
                    "line {l}: a rubric holds criteria, each a text in quotes, with `must` (the default) or `should` before it: `should \"one emoji at most\"`"
                ));
            }
            let text = self.string()?;
            if text.trim().is_empty() {
                return Err(format!("line {l}: a criterion of rubric `{name}` is empty"));
            }
            if criteria.iter().any(|c| c.text == text) {
                return Err(format!(
                    "line {l}: rubric `{name}` has this criterion twice: \"{text}\""
                ));
            }
            criteria.push(Criterion { text, must });
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if criteria.is_empty() {
            return Err(format!("line {line}: rubric `{name}` has no criterion"));
        }
        if !criteria.iter().any(|c| c.must) {
            return Err(format!(
                "line {line}: rubric `{name}` has only `should` criteria: a rubric holds at least one `must`, or it could not refuse anything"
            ));
        }
        Ok(RubricDecl {
            name,
            criteria,
            line,
        })
    }

    fn rule_set(&mut self) -> PResult<crate::house::RuleSet> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        self.expect_sym("{")?;
        let origin = format!("rules {name}");
        let mut set = crate::house::RuleSet {
            name,
            line,
            ..Default::default()
        };
        while !self.is_sym("}") {
            if !self.house_line(&origin, &mut set.rules)? {
                return Err(format!(
                    "line {}: a `rules` block holds `persona {{ }}`, `ensure`, `forbid`, `fix:` and `disclose:`",
                    self.line()
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(set)
    }

    /// `long_messages` and `long_answers: digest over 8000 characters`, and
    /// `long_conversation: digest over 60000 characters keep 3 turns` (or
    /// `over 20 turns`): the workflow that sums up, and from when; and the
    /// words its summary is read in, `as "In short: {summary}"`.
    fn condensed(&mut self, key: &str, agent: &str) -> PResult<crate::condense::Condense> {
        let line = self.line();
        let talk = key == "long_conversation";
        let takes = match key {
            "long_messages" => "a workflow, and how long a text may be before it is summed up: `long_messages: digest over 8000 characters`",
            "long_answers" => "a workflow, and how long an answer may be before it is summed up: `long_answers: digest over 8000 characters`",
            _ => "a workflow, and how much is said before what is old is summed up: `long_conversation: digest over 60000 characters keep 3 turns`, or `over 20 turns`",
        };
        let wrong = |why: &str| format!("line {line}: agent `{agent}`: `{key}` takes {takes}{why}");
        let by = match self.bump() {
            Tok::Ident(n) => n,
            _ => return Err(wrong("")),
        };
        if !self.eat_kw("over") {
            return Err(wrong(""));
        }
        let Tok::Int(over) = self.bump() else {
            return Err(wrong(""));
        };
        let turns = talk && self.eat_kw("turns");
        if !turns && !self.eat_kw("characters") {
            return Err(wrong(""));
        }
        let least = match (talk, turns) {
            (false, _) => crate::condense::LEAST.0,
            (_, false) => crate::condense::LEAST.1,
            _ => 1,
        };
        let over = usize::try_from(over).unwrap_or(0);
        if over < least {
            return Err(wrong(&format!(" ({least} is the least)")));
        }
        let mut keep = crate::condense::KEEP;
        if talk && self.eat_kw("keep") {
            keep = match self.bump() {
                Tok::Int(n) if (1..=1000).contains(&n) => n as usize,
                _ => {
                    return Err(wrong(
                        " (`keep` is how many of the last turns stay as they are, at least 1)",
                    ))
                }
            };
            if !self.eat_kw("turns") {
                self.eat_kw("turn");
            }
        }
        let read_as = match self.eat_kw("as") {
            true => Some(self.read_as(agent, key)?),
            false => None,
        };
        Ok(crate::condense::Condense {
            by,
            over,
            turns,
            keep,
            read_as,
            line,
        })
    }

    /// `as "In short: {summary}"`: what stands before a summary, and after.
    fn read_as(&mut self, agent: &str, key: &str) -> PResult<(String, String)> {
        let line = self.line();
        let wrong = || {
            format!("line {line}: agent `{agent}`: `{key}: ... as` takes the words a summary is read in, with `{{summary}}` once, where it goes, and no other value: `as \"In short: {{summary}}\"`")
        };
        let Tok::Str(raw) = self.bump() else {
            return Err(wrong());
        };
        let sides: Vec<&str> = raw.split("{summary}").collect();
        let [before, after] = sides[..] else {
            return Err(wrong());
        };
        let words = |s: &str| match self.parts(s, line).as_deref() {
            Ok([]) => Ok(String::new()),
            Ok([Part::Lit(l)]) => Ok(l.clone()),
            _ => Err(wrong()),
        };
        Ok((words(before)?, words(after)?))
    }

    /// `quiet: 20s`: how long an answer may say nothing.
    fn silence(&mut self) -> PResult<String> {
        self.set_time("`quiet` is how long nothing at all may come before the wait is given up, from 1s to 24h: `quiet: 30s`", 1_000)
    }

    /// The time a setting takes: written out, `30s`, or that of a `fn` that
    /// is one, `patience()`, which is put in its place once every file is
    /// read (`span::settle`).
    fn set_time(&mut self, takes: &str, least: i64) -> PResult<String> {
        let line = self.line();
        match self.bump() {
            Tok::Dur(d) if crate::span::own(&d).is_some_and(|ms| ms >= least) => {
                let most = if least == 1_000 { 86_400_000 } else { i64::MAX };
                match crate::span::own(&d) {
                    Some(ms) if ms > most => Err(format!("line {line}: {takes}")),
                    _ => Ok(d),
                }
            }
            Tok::Ident(mut name) => {
                while self.eat_sym("::") {
                    name = format!("{name}::{}", self.ident()?);
                }
                if !self.eat_sym("(") || !self.eat_sym(")") {
                    return Err(format!(
                        "line {line}: {takes}, or that of a `fn`: `{name}()`"
                    ));
                }
                Ok(format!("{name}()"))
            }
            _ => Err(format!("line {line}: {takes}")),
        }
    }

    /// `poll: 10s`, of an agent of another program.
    fn between_looks(&mut self) -> PResult<String> {
        self.set_time(
            "`poll` is how long the other agent is left alone between two looks at its task, from 100ms to 1h: `poll: 10s`",
            100,
        )
    }

    /// `rest: 10m after 5 failures`, of an agent.
    fn rest_after(&mut self) -> PResult<crate::rest::Rest> {
        let how = "`rest` says how long it is left alone, from 1s to 24h, and after how many failures of its service in a row, from 1 to 100: `rest: 10m after 5 failures`";
        let line = self.line();
        let wrong = || Err(format!("line {line}: {how}"));
        let long = self.set_time(how, 1_000)?;
        if !self.eat_kw("after") {
            return wrong();
        }
        let after = match self.bump() {
            Tok::Int(n @ 1..=100) => n as u32,
            _ => return wrong(),
        };
        if !self.eat_kw("failures") && !self.eat_kw("failure") {
            return wrong();
        }
        Ok(crate::rest::Rest { long, after })
    }

    /// `tls bank { hosts: ["api.bank.example"]  cert: BANK_CERT  key: BANK_KEY }`.
    fn tls(&mut self) -> PResult<crate::tls::TlsDecl> {
        let line = self.line();
        self.bump();
        let mut d = crate::tls::TlsDecl {
            name: self.binder("a `tls` block")?,
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        let mut said: Vec<&str> = vec![];
        while !self.is_sym("}") {
            let line = self.line();
            let word = ["hosts", "cert", "key", "ca"]
                .into_iter()
                .find(|w| self.is_kw(w) && matches!(self.peek_n(1), Tok::Sym(":")));
            let Some(word) = word else {
                return self
                    .err("`hosts`, `cert`, `key` or `ca`: a `tls` block holds nothing else");
            };
            self.bump();
            self.bump();
            if said.contains(&word) {
                return Err(format!("line {line}: tls `{}` has two `{word}`", d.name));
            }
            said.push(word);
            match word {
                "hosts" => d.hosts = self.texts()?,
                "cert" => d.cert = Some(self.certificate(&d.name, word)?),
                "ca" => d.ca = Some(self.certificate(&d.name, word)?),
                _ => {
                    if matches!(self.peek(), Tok::Str(_)) {
                        return Err(format!(
                            "line {line}: tls `{}`: a private key is no part of a program, nor is where it is kept: `key: BANK_KEY` names the variable that holds it, or the path of its file",
                            d.name
                        ));
                    }
                    d.key = Some(self.key_name()?);
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(d)
    }

    /// `"certs/bank.pem"`, or the variable that holds it.
    fn certificate(&mut self, name: &str, word: &str) -> PResult<crate::tls::Kept> {
        use crate::tls::Kept;
        let line = self.line();
        let Tok::Str(p) = self.peek().clone() else {
            return Ok(Kept::Var(self.key_name()?));
        };
        self.bump();
        let out = p.starts_with(['/', '~']) || p.split(['/', '\\']).any(|p| p == "..");
        if out || p.trim().is_empty() || p.contains("-----BEGIN") {
            return Err(format!(
                "line {line}: tls `{name}`: `{word}` is a file of the program's folder (`\"certs/bank.pem\"`, without `..`), or the NAME of a variable, in capitals, that holds the certificate or the path of its file (`{word}: BANK_{}`)",
                word.to_uppercase()
            ));
        }
        Ok(Kept::File(p))
    }

    /// `moderation { url: … key: … protocol: openai }`, `injection_scan { tool: guard.scan }`.
    fn screen(&mut self) -> PResult<crate::house::Screen> {
        let line = self.line();
        let which = self.ident()?;
        let mut s = crate::house::Screen {
            which: which.clone(),
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            if self.setting("url")? {
                (s.url, s.url_var) = self.address(&format!("`{which}`"))?;
            } else if self.setting("key")? {
                s.key = Some(self.key_name()?);
            } else if self.setting("protocol")? {
                s.protocol = Some(self.ident()?);
            } else if self.setting("model")? {
                s.model = Some(self.string()?);
            } else if self.setting("tool")? {
                s.tool = Some(self.dotted()?);
            } else if which == "web_search" && self.setting("allow")? {
                s.allow = self.texts()?;
            } else if which == "web_search" && self.setting("deny")? {
                s.deny = self.texts()?;
            } else if which == "web_search" && self.setting("most")? {
                let line = self.line();
                match self.int()? {
                    n if n >= 1 => s.most = Some(n),
                    n => {
                        return Err(format!(
                        "line {line}: `most: {n}`: how many searches a turn may make, one or more"
                    ))
                    }
                }
            } else if self.setting("timeout")? {
                s.timeout =
                    Some(self.set_time("`timeout` takes a duration of 10ms or more: 30s, 2m", 10)?)
            } else {
                return Err(format!(
                    "line {}: `{which}` holds {}",
                    self.line(),
                    match which.as_str() {
                        "web_search" => "`url`, `key`, `protocol`, `tool`, `allow`, `deny`, `most` and `timeout`",
                        _ => "`url`, `key`, `protocol`, `model`, `tool` and `timeout`",
                    }
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(s)
    }

    /// `page: chat { hello: "…"  try: ["…", "…"]  placeholder: "…" }`.
    fn opens(&mut self, chat: bool) -> PResult<Opens> {
        let mut o = Opens::default();
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let l = self.line();
            let k = self.ident()?;
            self.expect_sym(":")?;
            // How the place where people sign in knows the page.
            let signs = match k.as_str() {
                "client" => {
                    o.client = Some(match self.peek() {
                        Tok::Str(_) => Told::Text(self.string()?),
                        _ => Told::Var(self.key_name()?),
                    });
                    true
                }
                "secret" if matches!(self.peek(), Tok::Str(_)) => return Err(format!(
                    "line {l}: `secret` is the NAME of the variable that holds it, without quotes (`secret: PAGE_SECRET`): the secret itself is never written in a program"
                )),
                "secret" => {
                    o.secret = Some(self.key_name()?);
                    true
                }
                "scopes" => {
                    o.scopes = self.texts()?;
                    true
                }
                "lasts" => match self.bump() {
                    Tok::Dur(d) => {
                        o.lasts = Some(d);
                        true
                    }
                    _ => return Err(format!("line {l}: `lasts` is how long people stay signed in on the page: `lasts: 8h`")),
                },
                _ => false,
            };
            if signs {
                self.eat_sym(",");
                continue;
            }
            let all = match k.as_str() {
                "try" | "hello" | "placeholder" if !chat => return Err(format!("line {l}: `{k}` is of a chat page: `page: chat {{ ... }}`")),
                "try" => self.texts()?,
                "hello" | "placeholder" => vec![self.string()?],
                _ if chat => return Err(format!("line {l}: a chat page takes `hello` (what it says first), `try` (messages to begin with) and `placeholder` (in the empty box), and, where people sign in to it, `client`, `secret`, `scopes` and `lasts`, not `{k}`. Its title is the workflow's `label`")),
                _ => return Err(format!("line {l}: a page takes `client`, `secret`, `scopes` and `lasts`, of how people sign in to it, not `{k}`. Its title is the workflow's `label`")),
            };
            if all.is_empty() || all.iter().any(|t| t.trim().is_empty()) {
                return Err(format!("line {l}: `{k}` is empty"));
            }
            if all.len() > 6 {
                return Err(format!("line {l}: `try` holds six messages at most"));
            }
            match k.as_str() {
                "try" => o.ideas = all,
                "hello" => o.hello = all.into_iter().next(),
                _ => o.placeholder = all.into_iter().next(),
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(o)
    }

    /// `["a.example", "b.example"]`.
    fn texts(&mut self) -> PResult<Vec<String>> {
        let mut all = vec![];
        self.expect_sym("[")?;
        while !self.is_sym("]") {
            all.push(self.string()?);
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        Ok(all)
    }

    /// `{ model: ["claude-a", "claude-b"]  thinking: [low, high] }`: what a
    /// tenant may choose for an agent.
    fn agent_choices(&mut self) -> PResult<crate::choice::Offered> {
        let line = self.line();
        self.expect_sym("{")?;
        let mut o = crate::choice::Offered::default();
        while !self.is_sym("}") {
            let key = self.ident()?;
            self.expect_sym(":")?;
            match key.as_str() {
                "model" => {
                    self.expect_sym("[")?;
                    while !self.is_sym("]") {
                        o.models.push(self.string()?);
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                }
                "thinking" => o.thinking = self.ident_list()?,
                _ => {
                    return Err(format!(
                        "line {line}: `choices` takes `model` and `thinking`, not `{key}`"
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(o)
    }

    /// `price { input: "4.00" output: "20.00" currency: USD }`, per million
    /// tokens; `cached: "0.40"` for an input token read back from the
    /// provider's cache; `searches: "10.00"`, per thousand searches it makes.
    fn price(&mut self) -> PResult<(i64, i64, String, [Option<i64>; 2])> {
        let line = self.line();
        self.expect_sym("{")?;
        let (mut input, mut output, mut cached, mut searches) = (None, None, None, None);
        let mut currency = "USD".to_string();
        while !self.is_sym("}") {
            let key = self.ident()?;
            self.expect_sym(":")?;
            match key.as_str() {
                "currency" => currency = self.ident()?,
                "input" | "output" | "cached" | "searches" => {
                    let text = self.string()?;
                    let micros = decimal_micros(&text).ok_or_else(|| {
                        format!("line {line}: `{text}` is not an amount: write it like \"4.00\"")
                    })?;
                    let slot = match key.as_str() {
                        "input" => &mut input,
                        "output" => &mut output,
                        "searches" => &mut searches,
                        _ => &mut cached,
                    };
                    if slot.replace(micros).is_some() {
                        return Err(format!("line {line}: this price gives `{key}` twice"));
                    }
                }
                _ => {
                    return Err(format!(
                        "line {line}: a price takes `input`, `output`, `cached`, `searches` and `currency`, not `{key}`"
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        match (input, output) {
            (Some(i), Some(o)) => Ok((i, o, currency, [cached, searches])),
            _ => Err(format!(
                "line {line}: a price needs both `input` and `output`"
            )),
        }
    }

    /// `tools web { url: "..." key: WEB_TOKEN use: [fetch_page] }`
    /// `api name { url: "…" key: VAR  tool x { get "/path/{id}" input { id: Text } } }`:
    /// tools that are plain HTTP requests, for a service with no MCP server.
    fn api(&mut self) -> PResult<Endpoint> {
        let mut e = Endpoint {
            line: self.line(),
            ..Default::default()
        };
        e.name = self.ident()?;
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let line = self.line();
            if self.setting("url")? {
                let what = format!("api `{}`", e.name);
                (e.url, e.url_var) = self.address_of(&what, true, false)?;
            } else if self.setting("hosts")? {
                self.hosts(&format!("api `{}`", e.name), line, &mut e.hosts)?;
            } else if self.setting("key")? {
                e.key = Some(self.key_or_the_runs()?);
                e.key_per_tenant = self.per_tenant();
            } else if self.setting("header")? {
                let name = self.string()?;
                if let Tok::Str(_) = self.peek() {
                    return Err(format!(
                        "line {line}: `header` names the header the key goes in; one that is the same in every request is written `headers {{ \"{name}\": \"...\" }}`"
                    ));
                }
                e.header = Some(name);
            } else if self.setting("query")? {
                e.query = Some(self.string()?);
            } else if self.setting("cookie")? {
                e.cookie = Some(self.string()?);
            } else if self.setting("proto")? {
                if e.proto.is_some() {
                    return Err(format!("line {line}: api `{}` has two `proto`", e.name));
                }
                e.proto = Some(Proto {
                    path: self.document()?,
                    line,
                    ..Default::default()
                });
            } else if self.setting("a2a")? {
                if e.a2a.as_ref().is_some_and(|a| a.said) {
                    return Err(format!("line {line}: api `{}` has two `a2a`", e.name));
                }
                self.speaks_a2a(&mut e, line)?;
            } else if self.setting("call_back")? {
                let its = e.a2a.get_or_insert_with(Default::default);
                if its.call_back.is_some() {
                    return Err(format!("line {line}: api `{}` has two `call_back`", e.name));
                }
                its.call_back = Some(self.string()?);
                its.line = line;
            } else if self.setting("openapi")? {
                if e.document.is_some() {
                    return Err(format!("line {line}: api `{}` has two `openapi`", e.name));
                }
                e.document = Some(Document {
                    path: self.document()?,
                    line,
                    ..Default::default()
                });
            } else if self.is_kw("headers") && matches!(self.peek_n(1), Tok::Sym("{" | ":")) {
                self.headers(&mut e.headers)?;
            } else if self.signs_in(&mut e)? {
            } else if self.is_kw("x402") && matches!(self.peek_n(1), Tok::Sym("{")) {
                self.x402(&mut e)?;
            } else if self.setting("timeout")? {
                e.timeout =
                    Some(self.set_time("`timeout` takes a duration of 10ms or more: 30s, 2m", 10)?);
            } else if self.setting("quiet")? {
                e.quiet = Some(self.silence()?);
            } else if self.setting("poll")? {
                if e.poll.is_some() {
                    return Err(format!("line {line}: api `{}` has two `poll`", e.name));
                }
                e.poll = Some(self.between_looks()?);
            } else if self.setting("rest")? {
                e.rest = Some(self.rest_after()?);
            } else if self.setting("tries")? {
                e.tries = Some(self.tries_of_a_call(line)?);
            } else if self.is_kw("metadata") && matches!(self.peek_n(1), Tok::Sym(":")) {
                self.bump();
                self.bump();
                e.metadata = self.facts("metadata")?;
            } else if self.eat_kw("tool") {
                let t = self.tool_contract(line, true)?;
                e.names.push(t.name.clone());
                e.apis.push(t);
            } else {
                // Written under its tool, and not within its braces.
                let word = match self.peek() {
                    Tok::Ident(w) => w.as_str(),
                    _ => "",
                };
                let of_tool = match word {
                    "fails" => "what `fails` says of an answer goes in the braces of its tool, where it has any (`tool find { get \"/find\"  describe: \"...\"  fails 409 as ok }`), and right after one that is written on a line: ",
                    "grpc" if matches!(self.peek_n(1), Tok::Str(_)) => habits::RPC,
                    "agent" | "card" | "agent_card" => "an api that is an agent of another kind says `a2a: yes`, and its card is found from its `url`: ",
                    "callback" | "webhook" | "push" | "notify" => "what is told how a task there goes on is a `webhook` of this program, and the api names its path: `call_back: \"/told\"`: ",
                    "poll_interval" | "polling_interval" | "poll_every" => "how long a tool that waits for a task leaves the agent alone between two looks is `poll: 10s`: ",
                    "document" | "swagger" | "spec" | "schema" => "the document that describes a service is its `openapi: \"service.yaml\"`, a file beside the program: ",
                    "grpc" | "protobuf" | "protos" => "the file that says which calls a gRPC service has is its `proto: \"orders.proto\"`: ",
                    _ => "",
                };
                return self.stop(&format!(
                    "{of_tool}an api holds `url`, `hosts` (where the addresses may be that come with its calls), `openapi` (the document its tools name an `operation` of), `proto` (for a service that speaks gRPC), `a2a`, `call_back` and `poll` (for an agent), `key` or `oauth {{ ... }}`, `x402 {{ ... }}`, `header`, `headers {{ ... }}`, `timeout`, `quiet`, `tries`, `rest` and its `tool`s"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if e.a2a.is_some() {
            for t in &mut e.apis {
                let reads = crate::a2a::calls::Does::named(&t.path).is_some_and(|d| d.reads());
                t.reads |= reads && t.method == "rpc" && !t.acts && !t.once;
            }
        }
        Ok(e)
    }

    /// `a2a: yes`, `a2a: "0.3"`: the api is an agent, and each of its tools a
    /// call of Agent2Agent.
    fn speaks_a2a(&mut self, e: &mut Endpoint, line: usize) -> PResult<()> {
        use crate::a2a::Version;
        let what = "`a2a` is `yes` (the agent's card, found from its `url`, says how it speaks), or the version it speaks where it has no card, `\"1.0\"` or `\"0.3\"`";
        let version = match self.peek().clone() {
            Tok::Ident(w) if w == "yes" => None,
            Tok::Str(_) => {
                let said = self.string()?;
                let known = Version::of(&said);
                Some(known.ok_or_else(|| {
                    format!("line {line}: api `{}`: {what}, not \"{said}\"", e.name)
                })?)
            }
            _ => return Err(format!("line {line}: api `{}`: {what}", e.name)),
        };
        if version.is_none() {
            self.bump();
        }
        let its = e.a2a.get_or_insert_with(Default::default);
        (its.version, its.said, its.line) = (version, true, line);
        Ok(())
    }

    /// `per tenant`, after the name of a key: each tenant has its own.
    fn per_tenant(&mut self) -> bool {
        let its = self.is_kw("per") && self.is_kw_at(1, "tenant");
        if its {
            self.bump();
            self.bump();
        }
        its
    }

    /// `headers { "Notion-Version": "2022-06-28"  "X-Org": ORG_ID }`: said in
    /// every request to the service.
    fn headers(&mut self, all: &mut Vec<Header>) -> PResult<()> {
        self.bump();
        self.eat_sym(":");
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let line = self.line();
            let name = self.string()?;
            let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
            if name.is_empty() || !name.chars().all(plain) {
                return Err(format!(
                    "line {line}: \"{name}\" is no name of a header: letters, digits and `-` (\"Notion-Version\")"
                ));
            }
            let low = name.to_ascii_lowercase();
            if all.iter().any(|h| h.name.to_ascii_lowercase() == low) {
                return Err(format!(
                    "line {line}: the header \"{name}\" is written twice"
                ));
            }
            if a_header_of_ours(&low) {
                return Err(match low.as_str() {
                    "authorization" => format!(
                        "line {line}: the key of a service goes in `key: SERVICE_KEY` (sent as `Authorization: Bearer`, or in the header that `header:` names), or it is signed in to with `oauth {{ ... }}`. For a service that wants another word before it (`Authorization: Key ...`): `key: SERVICE_KEY  header: \"Authorization\"`, and the variable holds the word too, `Key ...`"
                    ),
                    "mcp-protocol-version" | "mcp-session-id" => format!(
                        "line {line}: the header \"{name}\" is of a tool server that speaks MCP, and the engine writes it to those: such a server is a `tools name {{ url: ... }}`, whose tools are listed by it, and no `api`"
                    ),
                    _ => format!("line {line}: the engine writes the header \"{name}\" itself"),
                });
            }
            self.expect_sym(":")?;
            let line = self.line();
            let mut h = Header {
                name,
                ..Default::default()
            };
            match self.peek().clone() {
                Tok::Str(_) => {
                    let text = self.string()?;
                    if crate::net::carries_a_key(&[(&h.name, String::new())]) {
                        return Err(format!(
                            "line {line}: \"{}\" carries a key, and a key is never written in a program: name the variable that holds it, in capitals",
                            h.name
                        ));
                    }
                    if text.contains('{') || !text.chars().all(|c| (' '..='~').contains(&c)) {
                        return Err(format!(
                            "line {line}: the header \"{}\" is the same in every request: a plain text of one line, or the NAME of a variable that holds it",
                            h.name
                        ));
                    }
                    h.text = Some(text);
                }
                _ => h.var = Some(self.key_name()?),
            }
            all.push(h);
            self.eat_sym(",");
        }
        self.expect_sym("}")
    }

    /// `env: { PLACE: "attic", TOKEN: SHOP_TOKEN, HOME_PAGE }`: what a program
    /// started on this machine finds in its environment.
    fn env_set(&mut self, all: &mut Vec<Header>) -> PResult<()> {
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let line = self.line();
            let name = match self.peek() {
                Tok::Str(_) => self.string()?,
                _ => self.ident()?,
            };
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
            if !name.chars().all(plain)
                || !name.starts_with(|c: char| c == '_' || c.is_alphabetic())
            {
                return Err(format!("line {line}: \"{name}\" is no name of a variable"));
            }
            if all.iter().any(|h| h.name == name) {
                return Err(format!("line {line}: `env` says `{name}` twice"));
            }
            let mut h = Header {
                name,
                ..Default::default()
            };
            if !self.eat_sym(":") {
                h.var = Some(h.name.clone());
            } else if let Tok::Str(_) = self.peek() {
                let text = self.raw_string()?;
                if crate::net::names_a_secret(&h.name) && !text.is_empty() {
                    return Err(format!(
                        "line {line}: `{0}` holds a secret, and a secret is never written in a program: name the variable of the machine that holds it, without quotes (`{0}: MY_{1}`)",
                        h.name,
                        h.name.to_ascii_uppercase().trim_start_matches("MY_")
                    ));
                }
                if text.contains(['{', '\0']) {
                    return Err(format!(
                        "line {line}: `{}` is the same for every call of the run: a plain text, or the NAME of a variable of the machine",
                        h.name
                    ));
                }
                h.text = Some(text.replace(OPEN, "{").replace(CLOSE, "}"));
            } else {
                h.var = Some(self.key_name()?);
            }
            all.push(h);
            self.eat_sym(",");
        }
        self.expect_sym("}")
    }

    /// The name of a variable, or `per run`: the key comes with the run.
    fn key_or_the_runs(&mut self) -> PResult<String> {
        if self.is_kw("per") && self.is_kw_at(1, "run") {
            self.bump();
            self.bump();
            if self.is_kw("per") {
                return self.stop("a key that comes with the run is that run's alone, whichever tenant it is of: `per run`, and nothing after it");
            }
            return Ok(PER_RUN.into());
        }
        self.key_name()
    }

    /// The same, of a set's sign-in.
    fn key_var_or_the_runs(&mut self) -> PResult<KeyVar> {
        Ok(KeyVar {
            var: self.key_or_the_runs()?,
            per_tenant: self.per_tenant(),
        })
    }

    /// `SHOP_KEY` or `SHOP_KEY per tenant`.
    fn key_var(&mut self) -> PResult<KeyVar> {
        Ok(KeyVar {
            var: self.key_name()?,
            per_tenant: self.per_tenant(),
        })
    }

    /// `mandate { key: MANDATE_KEY  kid: "buyer-1"  shop: "https://…"  payee: "…" }`,
    /// from its first word.
    fn mandate(&mut self, e: &mut Endpoint) -> PResult<()> {
        let line = self.line();
        self.bump();
        if e.mandate.is_some() {
            return Err(format!("line {line}: `{}` has two `mandate`", e.name));
        }
        let mut m = Mandate {
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.line();
            if self.setting("key")? {
                m.key = self.key_var()?;
            } else if self.setting("kid")? {
                m.kid = self.string()?;
            } else if self.setting("shop")? {
                m.shop = self.string()?;
                if !(m.shop.starts_with("https://")
                    || m.shop.starts_with("http://") && crate::net::is_local(&m.shop))
                {
                    return Err(format!(
                        "line {at}: `shop` is the address of the shop's profile, on https:// (\"https://shop.example/.well-known/ucp\"): the keys it signs with are read there"
                    ));
                }
            } else if self.setting("payee")? {
                m.payee = self.string()?;
            } else {
                return Err(format!(
                    "line {at}: `mandate` holds `key` (the variable of the key that signs), `kid` (its name in the buyer's profile), `shop` (the address of the shop's profile) and `payee` (the shop's name)"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        for (what, missing) in [
            ("key: MY_MANDATE_KEY", m.key.var.is_empty()),
            ("kid: \"buyer-1\"", m.kid.trim().is_empty()),
            (
                "shop: \"https://shop.example/.well-known/ucp\"",
                m.shop.is_empty(),
            ),
            ("payee: \"Shop Ltd\"", m.payee.trim().is_empty()),
        ] {
            if missing {
                return Err(format!(
                    "line {line}: `mandate` of `{}` has no `{what}`",
                    e.name
                ));
            }
        }
        e.mandate = Some(m);
        Ok(())
    }

    /// `x402 { wallet: WALLET_KEY  network: "eip155:8453"  asset: "0x…"
    ///   decimals: 6  currency: USD }`: what the set is paid with by the call.
    fn x402(&mut self, e: &mut Endpoint) -> PResult<()> {
        let line = self.line();
        self.bump();
        if e.x402.is_some() {
            return Err(format!("line {line}: `{}` has two `x402`", e.name));
        }
        let mut x = X402 {
            decimals: 6,
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.line();
            if self.setting("wallet")? {
                x.wallet = self.key_var()?;
            } else if self.setting("network")? {
                x.network = self.string()?;
                let chain = x.network.strip_prefix("eip155:").unwrap_or("");
                if chain.parse::<u64>().is_err() || !chain.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(format!(
                        "line {at}: `network` is an EVM network by its number, as in \"eip155:8453\" (Base) or \"eip155:84532\" (its test network)"
                    ));
                }
            } else if self.setting("asset")? {
                x.asset = self.string()?;
                if crate::x402::address(&x.asset).is_none() {
                    return Err(format!(
                        "line {at}: `asset` is the address of the token's contract: `0x` and 40 hexadecimal digits"
                    ));
                }
            } else if self.setting("decimals")? {
                x.decimals = match self.bump() {
                    Tok::Int(n) if (0..=36).contains(&n) => n as u32,
                    _ => {
                        return Err(format!(
                            "line {at}: `decimals` is how many the token has, 0 to 36 (6 for USDC)"
                        ))
                    }
                };
            } else if self.setting("currency")? {
                x.currency = self.ident()?;
            } else {
                return Err(format!(
                    "line {at}: `x402` holds `wallet` (the variable of its key), `network`, `asset`, `currency` (what one of the token is counted as) and may hold `decimals`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        for (what, missing) in [
            ("wallet: MY_WALLET_KEY", x.wallet.var.is_empty()),
            ("network: \"eip155:8453\"", x.network.is_empty()),
            ("asset: \"0x...\"", x.asset.is_empty()),
            ("currency: USD", x.currency.is_empty()),
        ] {
            if missing {
                return Err(format!(
                    "line {line}: `x402` of `{}` has no `{what}`",
                    e.name
                ));
            }
        }
        match crate::money::decimals(&x.currency) {
            None => {
                return Err(format!(
                    "line {line}: {}",
                    crate::money::unknown(&x.currency)
                ))
            }
            Some(d) if d > x.decimals => {
                return Err(format!(
                    "line {line}: a token of {} decimals cannot count {}, which has {d}",
                    x.decimals, x.currency
                ))
            }
            _ => {}
        }
        e.x402 = Some(x);
        Ok(())
    }

    /// `basic { user: SHOP_USER  password: SHOP_PASSWORD }`, or `digest`.
    /// `documents`: where those hosts go, of a sign-in that has a name.
    fn login(
        &mut self,
        digest: bool,
        who: &str,
        line: usize,
        mut documents: Option<&mut Vec<String>>,
    ) -> PResult<Login> {
        let how = if digest { "digest" } else { "basic" };
        let mut l = Login {
            digest,
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.line();
            if self.setting("user")? {
                match self.peek() {
                    Tok::Str(_) => l.name = Some(self.string()?),
                    _ => l.user = self.key_var_or_the_runs()?,
                }
            } else if self.setting("password")? {
                if let Tok::Str(_) = self.peek() {
                    return Err(format!(
                        "line {at}: `password` names the variable of the machine that holds it (`password: SHOP_PASSWORD`): a password is not written in a program"
                    ));
                }
                l.password = self.key_var_or_the_runs()?;
            } else if self.setting("documents")? {
                self.document_hosts(who, at, documents.as_deref_mut())?;
            } else {
                return Err(format!(
                    "line {at}: `{how}` holds `user` (a name, or the variable that holds it) and `password` (a variable)"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if l.password.var.is_empty() || l.name.is_none() && l.user.var.is_empty() {
            return Err(format!(
                "line {line}: {who} holds a `user` and a `password`: `{how} {{ user: SHOP_USER  password: SHOP_PASSWORD }}`"
            ));
        }
        // Both come as one, `name:password`, as they are sent.
        if l.user.var == PER_RUN && l.password.var != PER_RUN {
            return Err(format!(
                "line {line}: {who}: `user: per run` with the password of the machine: the secret that the run is given is then both, `name:password`: `{how} {{ user: per run  password: per run }}`"
            ));
        }
        Ok(l)
    }

    /// `aws { id: AWS_ACCESS_KEY_ID  secret: AWS_SECRET_ACCESS_KEY }`, `oci {
    /// ... }`, from its `{`.
    fn signed(
        &mut self,
        word: &'static str,
        who: &str,
        line: usize,
        mut documents: Option<&mut Vec<String>>,
    ) -> PResult<Signed> {
        let all = crate::clouds::holds(word);
        let mut s = Signed {
            word,
            says: vec![],
            line,
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.line();
            if self.setting("documents")? {
                self.document_hosts(who, at, documents.as_deref_mut())?;
                self.eat_sym(",");
                continue;
            }
            let its = match (self.peek(), self.peek_n(1)) {
                (Tok::Ident(w), Tok::Sym(":")) => all.iter().find(|x| x.name == w),
                _ => None,
            };
            let Some(its) = its else {
                return Err(format!(
                    "line {at}: `{word}` holds {}: `{word} {{ {} }}`",
                    crate::clouds::named(word),
                    crate::clouds::form(word)
                ));
            };
            if s.says.iter().any(|(k, _)| *k == its.name) {
                return Err(format!("line {at}: {who} says its `{}` twice", its.name));
            }
            self.bump();
            self.bump();
            let said = match self.peek() {
                Tok::Ident(w) if its.name == "identity" && w == "machine" => {
                    self.bump();
                    Written::Text("machine".into())
                }
                _ if its.name == "identity" => {
                    return Err(format!(
                        "line {at}: `identity: machine` signs as the machine this runs on, which its cloud knows. Keys that you were given are {}",
                        crate::clouds::form(word)
                    ));
                }
                Tok::Str(_) if its.written => {
                    let text = self.string()?;
                    let odd = |c: char| c.is_whitespace() || c.is_control() || "/\"{}".contains(c);
                    if text.is_empty() || text.contains(odd) {
                        return Err(format!(
                            "line {at}: `{}: \"{text}\"`: it is one word, as the service writes it",
                            its.name
                        ));
                    }
                    Written::Text(text)
                }
                Tok::Ident(w) if w == "per" && self.is_kw_at(1, "run") => {
                    return Err(format!(
                        "line {at}: {who}: what a request is signed with is the program's own, or each tenant's (`{}: {} per tenant`), and does not come with a run",
                        its.name,
                        its.like.trim_matches('"')
                    ));
                }
                _ => Written::Var(self.key_var()?),
            };
            s.says.push((its.name, said));
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        let there = |x: &str| s.says.iter().any(|(k, _)| *k == x);
        if let Some(why) = crate::clouds::who(word, &there) {
            return Err(format!(
                "line {line}: {who} {why}: `{word} {{ {} }}`, or `{word} {{ identity: machine }}`",
                crate::clouds::form(word)
            ));
        }
        Ok(s)
    }

    /// `oauth erp { ... }`, `basic legacy { ... }`, `digest old { ... }`, `aws
    /// cloud { ... }`.
    #[inline(never)]
    fn sign_in(&mut self) -> PResult<SignIn> {
        let line = self.line();
        let word = self.ident()?;
        let name = self.ident()?;
        let who = format!("`{word} {name}`");
        let mut documents = vec![];
        let all = Some(&mut documents);
        let how = match word.as_str() {
            "oauth" => How::OAuth(self.oauth(&who, line, all)?.into()),
            "aws" => How::Signed(self.signed("aws", &who, line, all)?),
            "oci" => How::Signed(self.signed("oci", &who, line, all)?),
            _ => How::Login(self.login(word == "digest", &who, line, all)?),
        };
        let s = SignIn {
            name,
            how,
            documents,
            line,
        };
        if !s.documents.is_empty() {
            let door = s.door();
            let whose = match () {
                _ if door.per_run() => "per run",
                _ if door.oauth.as_ref().is_some_and(|o| o.each) => "account: per person",
                _ if door.signs_in_with().any(|k| k.per_tenant) => "per tenant",
                _ if (door.oauth.as_ref()).is_some_and(|o| matches!(o.at(), Told::Own(_))) => {
                    "per tenant"
                }
                _ => return Ok(s),
            };
            return Err(format!(
                "line {line}: {who} has `documents` and `{whose}`: documents are read by `leash fetch`, before there is a run, in the program's own name. Say a sign-in for them alone"
            ));
        }
        Ok(s)
    }

    /// `documents: ["schemas.example.com"]`, in a sign-in with a name.
    fn document_hosts(
        &mut self,
        who: &str,
        at: usize,
        into: Option<&mut Vec<String>>,
    ) -> PResult<()> {
        const FORM: &str = "`documents: [\"schemas.example.com\", \"texts.example.com:8443\"]`";
        let Some(into) = into else {
            return Err(format!(
                "line {at}: {who}: `documents` stands in a sign-in with a name, at the top of a file: `oauth erp {{ ... documents: [\"schemas.example.com\"] }}`. `leash fetch` reads the documents of those hosts signed in that way"
            ));
        };
        self.expect_sym("[")?;
        while !self.is_sym("]") {
            let host = self.string()?.to_ascii_lowercase();
            let (name, port) = match host.rsplit_once(':') {
                Some((name, port)) => (name, Some(port)),
                None => (host.as_str(), None),
            };
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
            if name.is_empty()
                || !name.chars().all(plain)
                || port.is_some_and(|p| p.parse::<u16>().is_err())
            {
                return Err(format!(
                    "line {at}: {who}: `documents` names hosts, each as it stands in an address between `https://` and the next `/`: {FORM}, not \"{host}\""
                ));
            }
            into.push(host);
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        match into.is_empty() {
            true => Err(format!(
                "line {at}: {who}: `documents` names no host: {FORM}"
            )),
            false => Ok(()),
        }
    }

    /// How a set is signed in to: `oauth { ... }`, `basic { ... }`, `digest {
    /// ... }`, `aws { ... }` or `oci { ... }`, or one that has a name (`oauth:
    /// erp`). Whether one stood here.
    #[inline(never)]
    fn signs_in(&mut self, e: &mut Endpoint) -> PResult<bool> {
        let word = match self.peek() {
            Tok::Ident(w) if matches!(w.as_str(), "oauth" | "basic" | "digest" | "aws" | "oci") => {
                w.clone()
            }
            _ => return Ok(false),
        };
        let named = match self.peek_n(1) {
            Tok::Sym(":") => true,
            Tok::Sym("{") => false,
            _ => return Ok(false),
        };
        let line = self.line();
        fn kind(w: &str) -> u8 {
            match w {
                "oauth" => 0,
                "aws" | "oci" => 1,
                _ => 2,
            }
        }
        let its = |e: &SignedBy| kind(&e.word) == kind(&word);
        let two = e.signed_by.as_ref().is_some_and(its);
        if word == "oauth" && (e.oauth.is_some() || two) {
            return Err(format!("line {line}: `{}` has two `oauth`", e.name));
        }
        if kind(&word) == 1 && (e.signed.is_some() || two) {
            return Err(format!(
                "line {line}: `{}` says twice how its requests are signed",
                e.name
            ));
        }
        if kind(&word) == 2 && (e.login.is_some() || two) {
            return Err(format!(
                "line {line}: `{}` has a name and a password twice",
                e.name
            ));
        }
        self.bump();
        if named {
            self.bump();
            if !matches!(self.peek(), Tok::Ident(_)) {
                return self.err(&format!(
                    "`{word}: ` takes the name of a sign-in declared at the top of a file (`{word} erp {{ ... }}`, then `{word}: erp`), and `{word} {{ ... }}` says it here"
                ));
            }
            if e.signed_by.is_some() {
                return self.err(&format!(
                    "`{}` signs in with two that have a name: a service is signed in to in one way",
                    e.name
                ));
            }
            let name = self.ident()?;
            e.signed_by = Some(SignedBy { word, name, line });
            return Ok(true);
        }
        let who = format!("`{word}` of `{}`", e.name);
        match word.as_str() {
            "oauth" => e.oauth = Some(self.oauth(&who, line, None)?),
            "aws" => e.signed = Some(self.signed("aws", &who, line, None)?),
            "oci" => e.signed = Some(self.signed("oci", &who, line, None)?),
            _ => e.login = Some(self.login(word == "digest", &who, line, None)?),
        }
        Ok(true)
    }

    /// What is wrong with an `oauth` that has `credentials` or an `identity`.
    fn of_a_cloud(&self, o: &OAuth) -> Option<String> {
        let azure = o.identity == Some("azure");
        let word = match o.identity {
            Some(_) if o.file.is_some() => {
                return Some("has both `credentials` and an `identity`: the account is that of a file, or that of the machine".into())
            }
            Some(cloud) => format!("`identity: {cloud}`"),
            None => "`credentials`".into(),
        };
        let more = [
            (o.token != Told::default(), "token"),
            (o.issuer.is_some() || o.discovers, "issuer"),
            (!azure && !o.client.var.is_empty() || o.registers, "client"),
            (o.secret.is_some(), "secret"),
            (o.secret_in != SecretIn::Any, "secret_in"),
            (o.signs.is_some(), "signs"),
            (o.kid.is_some(), "kid"),
            (o.refresh.is_some(), "refresh"),
            (o.user.is_some() && o.identity.is_some(), "user"),
            (o.password.is_some(), "password"),
            (o.subject.is_some(), "subject"),
            (o.actor.is_some(), "actor"),
            (o.assertion, "grant"),
            (!o.audience.is_empty(), "audience"),
            (o.resource.is_some() && !azure, "resource"),
            (o.each, "account"),
            (o.authorize.is_some(), "authorize"),
            (o.revoke.is_some(), "revoke"),
            (o.register.is_some(), "register"),
            (o.renew.is_some(), "renew"),
            (o.redirect.is_some(), "redirect"),
            (o.given.is_some(), "assertion"),
            (o.json, "body"),
            (!o.issued_by.is_empty(), "issued_by"),
            (o.pkce, "pkce"),
        ];
        if let Some((_, w)) = more.iter().find(|(there, _)| *there) {
            return Some(format!(
                "has {word} and a `{w}`: the one says who asks and where, and leaves nothing of that to say"
            ));
        }
        match azure {
            true => match (&o.resource, o.scopes.as_slice()) {
                (Some(_), []) | (None, [_]) => None,
                _ => Some("has an `identity: azure`, which is given a token for one service: `resource: \"https://cognitiveservices.azure.com\"`, or `scopes: [\"api://orders/.default\"]`".into()),
            },
            false => o.scopes.is_empty().then(|| {
                format!("has {word} and does not say what for: `scopes: [\"https://www.googleapis.com/auth/cloud-platform\"]`, or a narrower one")
            }),
        }
    }

    /// `oauth { token: "https://auth.example.com/token"  client: SHOP_CLIENT_ID
    ///   secret: SHOP_CLIENT_SECRET  refresh: SHOP_REFRESH per tenant
    ///   scopes: ["orders:write"] }`: how the engine signs in to the set.
    fn oauth(
        &mut self,
        who: &str,
        line: usize,
        mut documents: Option<&mut Vec<String>>,
    ) -> PResult<OAuth> {
        let mut held = None;
        let mut o = OAuth {
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.line();
            let key = match self.peek() {
                Tok::Ident(k) if matches!(self.peek_n(1), Tok::Sym(":")) => k.clone(),
                _ => String::new(),
            };
            let address = |p: &mut Self| -> PResult<String> {
                let u = p.string()?;
                // `https://{shop}.example/token`: filled in by each call.
                if u.contains(['{', '}']) {
                    if let Some(why) = crate::hosts::wrong(&u) {
                        return Err(format!("line {at}: `{key}: \"{u}\"`: {why}"));
                    }
                }
                if u.starts_with("https://") || u.starts_with("http://") && crate::net::is_local(&u)
                {
                    return Ok(u);
                }
                Err(format!(
                    "line {at}: `{key}` is an address on `https://`: a secret goes there"
                ))
            };
            // Written here, or in a variable that says where it is.
            let place = |p: &mut Self| -> PResult<Told> {
                let Tok::Ident(v) = p.peek().clone() else {
                    return address(p).map(Told::Text);
                };
                if key == "token" && crate::net::names_a_secret(&v) {
                    return p.stop(&format!("`token` is the address of the sign-in service: `token: \"https://auth.example.com/oauth/token\"`, or a variable that holds that address (`token: SIGN_IN_URL`). `{v}` has the name of a secret, by its end: if it holds the address, name it otherwise. A token you already hold is a key: `key: {v}`, and no `oauth`"));
                }
                let var = p.key_name()?;
                Ok(match p.per_tenant() {
                    true => Told::Own(var),
                    false => Told::Var(var),
                })
            };
            let texts = |p: &mut Self| -> PResult<Vec<String>> {
                let mut all = vec![];
                p.expect_sym("[")?;
                while !p.is_sym("]") {
                    all.push(p.string()?);
                    p.eat_sym(",");
                }
                p.expect_sym("]")?;
                Ok(all)
            };
            if !crate::oauth::HOLDS.contains(&key.as_str()) {
                return Err(format!(
                    "line {at}: `oauth` holds `token` (the sign-in address) or `issuer` (the place that says where it is; `discover`: the MCP server says who that is), `client` and `secret` (the variables that hold them), and may hold `refresh` (a variable), `user` and `password`, `subject` and `actor`, `signs` and `kid`, or an `assertion` (a variable), `secret_in`, `grant`, `body: json`, `scopes: [\"...\"]`, `audience`, `resource` and `issued_by`; `credentials: GOOGLE_CREDENTIALS` is the file Google gives with an account, and `identity: google` or `azure` the account of the machine, in place of all these; `account: per person` has each person sign in on their own, at the `authorize` address where no `issuer` says it, `pkce: required` where that must say it proves who asks, `register` and `renew` addresses where those are of their own, and `redirect: \"/oauth/callback\"` where the service sends people back to another path than `/connected`"
                ));
            }
            self.bump();
            self.bump();
            match key.as_str() {
                "token" => {
                    held = Some(self.pos);
                    o.token = place(self)?;
                }
                "issuer" if self.is_kw("discover") => {
                    self.bump();
                    o.discovers = true;
                }
                "issuer" => o.issuer = Some(place(self)?),
                "documents" => self.document_hosts(who, at, documents.as_deref_mut())?,
                "resource" => o.resource = Some(address(self)?),
                "authorize" => o.authorize = Some(place(self)?),
                "revoke" => o.revoke = Some(place(self)?),
                "register" => o.register = Some(place(self)?),
                "renew" => o.renew = Some(place(self)?),
                "redirect" => {
                    if !matches!(self.peek(), Tok::Str(_)) {
                        return self.stop("`redirect` is the path at the server that people come back to, written in the program: `redirect: \"/oauth/callback\"`");
                    }
                    let path = self.string()?;
                    crate::endpoint::back_ok(&path)
                        .map_err(|m| format!("line {at}: `redirect: \"{path}\"`: {m}"))?;
                    o.redirect = Some(path);
                }
                "issued_by" => {
                    o.issued_by = match self.peek() {
                        Tok::Str(_) => vec![self.string()?],
                        _ => texts(self)?,
                    };
                    if o.issued_by.iter().any(|i| i.trim().is_empty()) || o.issued_by.is_empty() {
                        return Err(format!(
                            "line {at}: `issued_by` says whose tokens are taken, as their `iss` has it: `issued_by: [\"https://auth.example.com\"]`"
                        ));
                    }
                }
                "body" => {
                    o.json = match self.ident()?.as_str() {
                        "json" => true,
                        "form" => false,
                        w => {
                            return Err(format!(
                                "line {at}: `body: {w}`: what is asked goes as a `form`, as every sign-in must take it, or as `json`"
                            ))
                        }
                    }
                }
                "account" => {
                    let said = (self.ident()?, self.ident()?);
                    if (said.0.as_str(), said.1.as_str()) != ("per", "person") {
                        return Err(format!(
                            "line {at}: `account: {} {}`: the calls act on one account, the program's own, or on that of the person they are made for: `account: per person`",
                            said.0, said.1
                        ));
                    }
                    o.each = true;
                }
                "pkce" => match self.ident()?.as_str() {
                    "required" => o.pkce = true,
                    w => {
                        return Err(format!(
                            "line {at}: `pkce: {w}`: a person's sign-in always carries the proof (PKCE, `S256`), and `pkce: required` refuses one whose `issuer` does not say it checks it"
                        ))
                    }
                },
                "client" if self.is_kw("register") => {
                    self.bump();
                    o.registers = true;
                }
                "audience" => {
                    o.audience = match self.peek() {
                        Tok::Str(_) => vec![self.string()?],
                        _ => texts(self)?,
                    }
                }
                "kid" => o.kid = Some(self.string()?),
                "secret_in" => {
                    o.secret_in = match self.ident()?.as_str() {
                        "header" => SecretIn::Header,
                        "form" => SecretIn::Form,
                        "signature" => SecretIn::Signature,
                        w => {
                            return Err(format!(
                                "line {at}: `secret_in: {w}`: the secret goes in a `header` or in the `form`, or a statement is signed with it (`signature`)"
                            ))
                        }
                    }
                }
                "grant" => match self.ident()?.as_str() {
                    "assertion" => o.assertion = true,
                    w => {
                        return Err(format!(
                            "line {at}: `grant: {w}`: how it asks is known by what it holds (`refresh`; `user` and `password`; `subject`; none of these, in the program's own name), and `grant: assertion` says that the statement it `signs` is what it asks with"
                        ))
                    }
                },
                "scopes" => o.scopes = texts(self)?,
                "identity" => {
                    o.identity = match self.peek() {
                        Tok::Ident(w) if w == "google" => Some("google"),
                        Tok::Ident(w) if w == "azure" => Some("azure"),
                        _ => {
                            return Err(format!(
                                "line {at}: `identity` says which cloud gives this machine its account: `identity: google` or `identity: azure`. (Amazon and Oracle have requests signed: `aws {{ identity: machine }}`, `oci {{ identity: machine }}`.)"
                            ))
                        }
                    };
                    self.bump();
                }
                "subject" | "actor" => {
                    let k = self.key_var_or_the_runs()?;
                    let kind = match self.eat_kw("as") {
                        true => self.ident()?,
                        false => "access_token".into(),
                    };
                    let kinds = [
                        "access_token",
                        "refresh_token",
                        "id_token",
                        "jwt",
                        "saml1",
                        "saml2",
                    ];
                    if !kinds.contains(&kind.as_str()) {
                        return Err(format!(
                            "line {at}: `{key}: {} as {kind}`: a token is one of {}",
                            k.var,
                            kinds.join(", ")
                        ));
                    }
                    let given = Some((k, format!("urn:ietf:params:oauth:token-type:{kind}")));
                    match key.as_str() {
                        "subject" => o.subject = given,
                        _ => o.actor = given,
                    }
                }
                _ => {
                    // What says who somebody is may come with the run; who
                    // the program is, and a token that is given anew at each
                    // use, are the machine's.
                    let k = match key.as_str() {
                        "password" | "assertion" => self.key_var_or_the_runs()?,
                        _ if self.is_kw("per") => {
                            return Err(format!(
                                "line {at}: `{key}: per run`: what may come with the run is the `subject`, the `actor`, the `password` or the `assertion`; `{key}` is a variable of the machine"
                            ))
                        }
                        _ => self.key_var()?,
                    };
                    match key.as_str() {
                        "client" => o.client = k,
                        "secret" => o.secret = Some(k),
                        "signs" => o.signs = Some(k),
                        "credentials" => o.file = Some(k),
                        "assertion" => o.given = Some(k),
                        "user" => o.user = Some(k),
                        "password" => o.password = Some(k),
                        _ => o.refresh = Some(k),
                    }
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        let said = |m: String| Err(format!("line {line}: {who} {m}"));
        if o.of_a_cloud() {
            return match self.of_a_cloud(&o) {
                Some(why) => said(why),
                None => Ok(o),
            };
        }
        let no_token = o.token == Told::default();
        let nameless = o.client.var.is_empty() && !o.registers && o.token.var().is_some();
        if let (true, Some(at)) = (nameless, held) {
            self.pos = at;
            return self.stop("`token` is the address where the program signs in, by a name of its own (`client: MY_CLIENT_ID`). A token you already hold is a key: `key: THE_VARIABLE`, and no `oauth`");
        }
        let on_behalf: Vec<&str> = [
            (o.refresh.is_some(), "refresh"),
            (o.password.is_some(), "password"),
            (o.subject.is_some(), "subject"),
            (o.assertion, "grant: assertion"),
        ]
        .into_iter()
        .filter_map(|(there, w)| there.then_some(w))
        .collect();
        if let [a, b, ..] = on_behalf.as_slice() {
            return said(format!(
                "has both `{a}` and `{b}`: each is a way of asking, and it asks in one"
            ));
        }
        let named = o.issuer.is_some() || o.discovers;
        let all = [
            Some(&o.token),
            o.issuer.as_ref(),
            o.authorize.as_ref(),
            o.revoke.as_ref(),
            o.register.as_ref(),
            o.renew.as_ref(),
        ];
        let all = || all.into_iter().flatten();
        let filled = o.written().any(|u| u.contains('{'))
            || all().any(|t| matches!(t, Told::Text(u) if u.contains('{')));
        for (wrong, what) in [
            (
                o.each && filled,
                "has an `account: per person` and an address with a part that a call fills in: a person signs in once, before there is a call, at one place",
            ),
            (
                o.each && all().any(|t| matches!(t, Told::Own(_))),
                "has an `account: per person` and an address `per tenant`: people sign in at one place, the same for every tenant",
            ),
            (
                filled && documents.as_deref().is_some_and(|d| !d.is_empty()),
                "has `documents` and an address with a part that a call fills in: `leash fetch` reads them before there is a call. Say a sign-in for them alone",
            ),
            (
                o.discovers && !o.each,
                "has an `issuer: discover` and no `account: per person`: who signs people in is what a server says of itself; where the program signs in by itself is the program's to say (`issuer: \"https://...\"`)",
            ),
            (
                o.discovers && (o.secret.is_some() || o.signs.is_some() || o.given.is_some()),
                "has an `issuer: discover` and a `secret`, `signs` or an `assertion`: that goes to a place the program names, and never to one a server says: write `issuer: \"https://...\"`",
            ),
            (
                o.discovers && (!no_token || all().count() > 1),
                "has an `issuer: discover` and an address of its own (`issuer`, `token`, `authorize`, `revoke`, `register`, `renew`): the server says them all, or the program does",
            ),
            (
                o.discovers && o.resource.is_some(),
                "has an `issuer: discover` and a `resource`: the server says what its tokens are good for",
            ),
            (
                no_token && !named && o.each && o.authorize.is_none(),
                "does not say where people sign in: `issuer: \"https://...\"` (`issuer: discover` for a server that says who it is), or `authorize: \"https://...\"` and `token: \"https://...\"`",
            ),
            (
                no_token && !named,
                "has no `token: \"https://...\"`",
            ),
            (
                !no_token && o.issuer.is_some(),
                "has both `token` and `issuer`: the one is where it signs in, the other says where that is",
            ),
            (
                o.client.var.is_empty() && !o.registers,
                "has no `client: MY_CLIENT_ID`",
            ),
            (
                !o.client.var.is_empty() && o.registers,
                "has two `client`: a name it was given, or `register` to ask for one",
            ),
            (
                o.registers && !o.each,
                "has a `client: register` and no `account: per person`: a sign-in that gives a name to whoever asks gives nothing to a program alone",
            ),
            (
                o.registers && !named && o.register.is_none(),
                "has a `client: register` and does not say where a name is asked for: an `issuer` says it, or `register: \"https://...\"`",
            ),
            (
                o.register.is_some() && !o.registers,
                "has a `register` address and no `client: register`: a name is asked for there, and it has one",
            ),
            (
                o.renew.is_some() && !o.each && o.refresh.is_none(),
                "has a `renew` address and nothing to renew with: a `refresh` token (`refresh: MY_REFRESH_TOKEN`), or `account: per person`",
            ),
            (
                o.registers && (o.secret.is_some() || o.signs.is_some() || o.given.is_some()),
                "has a `client: register` and a `secret`, `signs` or an `assertion`: the sign-in says who the program is, with the name it gives",
            ),
            (
                o.authorize.is_some() && !o.each,
                "has an `authorize` address and no `account: per person`: only people sign in there",
            ),
            (
                o.revoke.is_some() && !o.each,
                "has a `revoke` address and no `account: per person`: what is taken back there is what a person's sign-in gave",
            ),
            (
                o.redirect.is_some() && !o.each,
                "has a `redirect` and no `account: per person`: only a person comes back from a sign-in",
            ),
            (
                o.pkce && !o.each,
                "has a `pkce: required` and no `account: per person`: the proof goes with a person's sign-in",
            ),
            (
                o.pkce && !named,
                "has a `pkce: required` and no `issuer`: that is what says whether the proof is checked",
            ),
            (
                o.each && !named && o.authorize.is_none(),
                "has an `account: per person` and does not say where people sign in: `authorize: \"https://...\"` beside `token`, or an `issuer` that says both (`issuer: discover` for an MCP server that says who it is)",
            ),
            (
                o.each && (!on_behalf.is_empty() || o.user.is_some() || o.actor.is_some()),
                "has an `account: per person` and an account of its own (`refresh`, `password`, `subject`, `grant`): it acts for each person, or in one name",
            ),
            // A client that keeps no secret may hold a token it was given;
            // one that asks in its own name is known by its secret.
            (
                o.secret.is_none() && o.signs.is_none() && o.given.is_none() && !o.each && matches!(on_behalf.as_slice(), [] | ["grant: assertion"]),
                "has no `secret: MY_CLIENT_SECRET` (or `signs: MY_PRIVATE_KEY`, for a service that knows it by its key; or `assertion: MY_STATEMENT`, where somebody else signs who it is)",
            ),
            (
                o.given.is_some() && o.signs.is_some(),
                "has both `signs` and an `assertion`: the statement is one it signs, or one it was given",
            ),
            (
                o.given.iter().any(|k| k.var == PER_RUN) && !o.assertion,
                "has an `assertion: per run` and no `grant: assertion`: a token that comes with the run says for whom it asks, not who the program is",
            ),
            (
                o.given.is_some() && o.secret.is_some() && !o.assertion,
                "has both a `secret` and an `assertion`: a client is known by the one or the other",
            ),
            (
                o.given.is_some() && o.assertion && o.user.is_some(),
                "has a `user` and an `assertion`, which says itself whom it is for",
            ),
            (
                o.secret.is_some() && o.signs.is_some(),
                "has both `secret` and `signs`: a client is known by its secret, or by what it signs",
            ),
            (
                o.assertion && o.signs.is_none() && o.given.is_none(),
                "has a `grant: assertion` and no `signs: MY_PRIVATE_KEY`: the statement it asks with is signed (or was given: `assertion: MY_STATEMENT`)",
            ),
            (
                o.kid.is_some() && o.signs.is_none(),
                "has a `kid`, the name of the key it `signs` with, and no `signs`",
            ),
            (
                o.secret_in != SecretIn::Any && o.secret.is_none(),
                "has a `secret_in` and no `secret`",
            ),
            (
                o.password.is_some() && o.user.is_none(),
                "has a `password` and no `user`: whose it is",
            ),
            (
                o.user.is_some() && o.password.is_none() && !o.assertion,
                "has a `user` and no `password` (or a `grant: assertion`, which acts for them)",
            ),
            (
                o.actor.is_some() && o.subject.is_none(),
                "has an `actor` and no `subject`: whom it acts for",
            ),
        ] {
            if wrong {
                return said(what.into());
            }
        }
        Ok(o)
    }

    /// `tries: 1`, of an `api` or a tool server.
    fn tries_of_a_call(&mut self, line: usize) -> PResult<u64> {
        match self.bump() {
            Tok::Int(n @ 1..=20) => Ok(n as u64),
            _ => Err(format!(
                "line {line}: `tries` is how many times one call is sent at most while the service is busy or briefly down: from 1 (sent once, and its failure is the program's) to 20"
            )),
        }
    }

    /// `db stats { url: STATS_DB per tenant  timeout: 10s
    ///   tool top(days: Int) -> List<Sale> sql "select ... where workspace = {tenant}" "Best sellers." }`:
    /// tools that are queries on a database (Postgres, MySQL, SQLite, said by
    /// the connection string), which only read unless they say `acts` or
    /// `once`. Each is an api tool whose
    /// method is `sql` and whose path is its query.
    fn db(&mut self) -> PResult<Endpoint> {
        let mut e = Endpoint {
            line: self.line(),
            db: true,
            ..Default::default()
        };
        e.name = self.ident()?;
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let line = self.line();
            if self.setting("url")? {
                let what = format!("db `{}`", e.name);
                // The connection string holds a password: written out only
                // for a file (`"sqlite:data/shop.db"`), else a variable,
                // read like a key, each tenant's own when `per tenant`.
                let (url, var) = self.place(&what)?;
                e.url = url;
                e.key = var;
                if self.per_tenant() {
                    if e.key.is_none() {
                        return Err(format!(
                            "line {line}: db `{}`: `per tenant` names a variable (`url: SHOP_DB per tenant`), each tenant's own connection string",
                            e.name
                        ));
                    }
                    e.key_per_tenant = true;
                }
            } else if self.setting("kind")? {
                let w = self.ident()?;
                if !matches!(w.as_str(), "postgres" | "mysql" | "sqlite") {
                    return Err(format!(
                        "line {line}: db `{}`: `kind` is `postgres`, `mysql` or `sqlite`, not `{w}`",
                        e.name
                    ));
                }
                e.db_kind = Some(w);
            } else if self.is_kw("metadata") && matches!(self.peek_n(1), Tok::Sym(":")) {
                self.bump();
                self.bump();
                e.metadata = self.facts("metadata")?;
            } else if self.setting("tenant")? {
                let w = self.ident()?;
                if w != "none" {
                    return Err(format!(
                        "line {line}: db `{}`: `tenant` is `none` (its data is no tenant's), not `{w}`",
                        e.name
                    ));
                }
                e.no_tenant = true;
            } else if self.setting("timeout")? {
                e.timeout =
                    Some(self.set_time("`timeout` takes a duration of 10ms or more: 10s, 1m", 10)?)
            } else if self.eat_kw("tool") {
                let mut t = self.tool_contract(line, true)?;
                // A query reads, and what it answers changes nothing, but
                // for one that says it does.
                if t.reads && t.once {
                    return Err(format!(
                        "line {line}: tool `{}` of db `{}` says both `once` and `reads`: it changes rows, or it does not",
                        t.name, e.name
                    ));
                }
                t.reads = !(t.acts || t.once);
                e.names.push(t.name.clone());
                e.apis.push(t);
            } else {
                return Err(format!(
                    "line {line}: a db holds `url`, `kind`, `timeout`, `tenant: none` and its `tool`s, each a query: `tool top(days: Int) -> List<Sale> sql \"select ...\" \"What it answers.\"`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(e)
    }

    /// `post "/notes/{id}"`, and `post "/hook" body payload`: a request whose
    /// whole body is one input, as it is.
    fn request_of(&mut self, t: &mut ApiTool) -> PResult<()> {
        let line = self.line();
        if !matches!(self.peek(), Tok::Ident(w) if named_method(w)) {
            return self.stop(&format!(
                "tool `{}`: its request is `get`, `post`, `put`, `patch`, `delete`, `head` or `options` (or another, `method \"PROPFIND\"`) and a path, like `get \"/contacts/{{id}}\"`",
                t.name
            ));
        }
        t.method = self.ident()?;
        if t.method == "method" {
            // Any other: `method "PROPFIND" "/files/{+path}"`.
            let said = self.string()?;
            // `method "{verb}"`: the word is an input of the tool.
            t.method_in = crate::uri_template::alone(&said, crate::uri_template::Op::Plain)
                .map(str::to_string);
            let why = match &t.method_in {
                Some(_) => "",
                None => crate::endpoint::no_method(&said).unwrap_or(""),
            };
            if !why.is_empty() {
                return Err(format!(
                    "line {line}: tool `{}`: `method {said:?}` {why}",
                    t.name
                ));
            }
            t.method = match &t.method_in {
                Some(_) => said.clone(),
                None => said.to_ascii_lowercase(),
            };
            if !matches!(self.peek(), Tok::Str(_)) {
                return self.stop(&format!(
                    "after its method comes the path of the request: `method {said:?} \"/files/{{id}}\"`"
                ));
            }
        }
        t.path = self.raw_string()?.replace(OPEN, "{").replace(CLOSE, "}");
        // `body { query: "...", variables: { id: id } }`: written out. One
        // name alone is that input, as it is.
        let written = match (self.peek_n(1), self.peek_n(2)) {
            (Tok::Str(_) | Tok::Sym("{" | "[" | "("), _) => true,
            (Tok::Ident(w), _) if matches!(w.as_str(), "if" | "match") => true,
            (Tok::Ident(_), Tok::Sym("(" | ".")) => true,
            (Tok::Ident(w), Tok::Sym("{")) => w.starts_with(|c: char| c.is_ascii_uppercase()),
            _ => false,
        };
        if self.is_kw("body") && written {
            self.bump();
            self.made(t, None)?;
        } else if self.is_kw("body") && matches!(self.peek_n(1), Tok::Ident(w) if w == "none") {
            let line = self.line();
            self.bump();
            self.bump();
            if matches!(t.method.as_str(), "get" | "head" | "options" | "delete") {
                return Err(format!(
                    "line {line}: tool `{}`: a `{}` has no body by itself: leave `body none` out",
                    t.name, t.method
                ));
            }
            if self.is_kw("as") {
                return Err(format!(
                    "line {line}: tool `{}`: with `body none` it sends no body, and there is nothing for `as` to say of it: leave one of the two out",
                    t.name
                ));
            }
            t.empty = true;
        } else if self.is_kw("body") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
            t.whole = Some(self.ident()?);
        }
        if self.is_kw("as") {
            let line = self.line();
            self.bump();
            if self.eat_kw("parts") {
                t.parts = true;
                return Ok(());
            }
            if self.eat_kw("json") {
                if matches!(t.method.as_str(), "post" | "put" | "patch") {
                    return Err(format!(
                        "line {line}: tool `{}`: the inputs of a `{}` go as JSON by themselves: leave `as json` out",
                        t.name, t.method
                    ));
                }
                t.json = true;
                return Ok(());
            }
            if self.is_kw("xml") {
                self.bump();
                if !matches!(self.peek(), Tok::Str(_)) {
                    return self.stop(&format!(
                        "tool `{}`: `as xml` is followed by the name of the element around what it sends: `as xml \"order\"`. A text that is XML already is sent with its type, `body {} as \"application/xml\"`",
                        t.name,
                        t.whole.as_deref().unwrap_or("document")
                    ));
                }
                t.xml = Some(self.raw_string()?.replace(OPEN, "{").replace(CLOSE, "}"));
                return Ok(());
            }
            if let Tok::Str(_) = self.peek() {
                t.media = Some(self.string()?);
                return Ok(());
            }
            if !self.eat_kw("form") {
                return Err(format!(
                    "line {line}: tool `{}`: a body is JSON unless the program says `as form` (`post \"/charges\" as form \"...\"`), the fields of a form, `as parts`, a form in parts, `as xml \"order\"`, one element of that name, or its media type, `as \"text/csv\"`",
                    t.name
                ));
            }
            t.form = Some(match self.eat_sym("[") {
                true => {
                    self.expect_sym("]")?;
                    Repeats::Brackets
                }
                false => Repeats::Name,
            });
        }
        Ok(())
    }

    /// What of a tool's request is worked out from its inputs.
    fn made(&mut self, t: &mut ApiTool, header: Option<String>) -> PResult<()> {
        let line = self.line();
        let (expr, src) = self.expr_src()?;
        let mut reads = vec![];
        crate::expr::reads(&expr, &mut vec![], &mut reads);
        t.made.push(WorkedOut {
            header,
            rule: String::new(),
            src,
            reads,
            expr: Some(expr),
            line,
        });
        Ok(())
    }

    /// `headers { "X-Run": "run-{id}" }`, of one tool: each is worked out
    /// from what the tool takes.
    fn made_headers(&mut self, t: &mut ApiTool, api: bool) -> PResult<bool> {
        let open = matches!(self.peek_n(1), Tok::Sym("{"));
        let one = self.is_kw("header") && (open || matches!(self.peek_n(1), Tok::Str(_)));
        if !(self.is_kw("headers") && open || one) {
            return Ok(false);
        }
        if one || !api {
            let made = match api {
                true => "headers of its request that are made of its inputs are `headers { \"X-Run\": \"run-{id}\" }`; ",
                false => "",
            };
            return self.stop(&format!(
                "tool `{}`: {made}a header that is one of its inputs as it is, `etag: Text as header \"If-Match\"`; and one that every tool sends stands beside the `url`, `headers {{ \"Accept-Language\": \"fr\" }}`",
                t.name
            ));
        }
        self.bump();
        self.bump();
        while !self.is_sym("}") {
            if !matches!(self.peek(), Tok::Str(_)) {
                return self.stop(
                    "the name of a header is in quotes: `headers { \"X-Run\": \"run-{id}\" }`",
                );
            }
            let name = self.raw_string()?.replace(OPEN, "{").replace(CLOSE, "}");
            self.expect_sym(":")?;
            self.made(t, Some(name))?;
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(true)
    }

    /// `once`, or `once by order`, in a tool's contract.
    fn once_word(&mut self, t: &mut ApiTool) -> PResult<()> {
        let line = self.line();
        self.bump();
        if t.once {
            return Err(format!("line {line}: tool `{}` says `once` twice", t.name));
        }
        t.once = true;
        if self.is_kw("by") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
            let mut by = self.ident()?;
            // `once by bill.number`: a field of what it is given.
            while self.is_sym(".") && matches!(self.peek_n(1), Tok::Ident(_)) {
                self.bump();
                by.push('.');
                by.push_str(&self.ident()?);
            }
            if self.is_sym(",") {
                return self.stop(&format!(
                    "`once by {by}` names one input, or a field of one: what is done once for two things together takes them as one, a record (`once by place.id`) or a text made of both"
                ));
            }
            t.once_by = Some(by);
        }
        Ok(())
    }

    /// `untrusted`, `acts` or `reads`, in a tool's contract: what the tool
    /// answers, and what it does. Whether one was there.
    fn contract_mark(&mut self, t: &mut ApiTool) -> PResult<bool> {
        let mut labels = std::mem::take(&mut t.labels);
        let said = self.eat_label(&mut labels)?;
        t.labels = labels;
        if said {
            return Ok(true);
        }
        for word in ["untrusted", "acts", "reads"] {
            if self.is_kw(word) && !matches!(self.peek_n(1), Tok::Sym(":")) {
                let line = self.line();
                self.bump();
                let slot = match word {
                    "untrusted" => &mut t.untrusted,
                    "acts" => &mut t.acts,
                    _ => &mut t.reads,
                };
                if std::mem::replace(slot, true) {
                    return Err(format!(
                        "line {line}: tool `{}` says `{word}` twice",
                        t.name
                    ));
                }
                if t.acts && t.reads {
                    return Err(format!(
                        "line {line}: tool `{}` says both `acts` and `reads`: it changes something outside the program, or it does not",
                        t.name
                    ));
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `fails 409 as ok`, `fails "quota exceeded" as quota`, in a tool's
    /// contract: how one of its failures is classed. Whether one was there.
    fn fails_clause(&mut self, t: &mut ApiTool) -> PResult<bool> {
        // (`4xx`, `500..599`: one status a line, said below.)
        let range = matches!(self.peek_n(1), Tok::Dur(w) if w.len() == 3 && w.ends_with("xx"))
            || matches!(
                (self.peek_n(1), self.peek_n(2)),
                (Tok::Int(_), Tok::Sym(".." | "," | "-"))
            );
        if !(self.is_kw("fails") && (range || matches!(self.peek_n(1), Tok::Int(_) | Tok::Str(_))))
        {
            return Ok(false);
        }
        let line = self.line();
        self.bump();
        if range {
            return Err(format!(
                "line {line}: `fails` takes one HTTP status a line: `fails 409 as ok`, then `fails 422 as ok`. To read every refusal of a service as an answer, have the tool give the whole reply: `-> HttpReply`"
            ));
        }
        let (status, text) = match self.bump() {
            Tok::Int(n) if (100..600).contains(&n) => (Some(n as u16), None),
            Tok::Str(s) if !s.trim().is_empty() => (None, Some(s)),
            _ => {
                return Err(format!(
                    "line {line}: `fails` takes an HTTP status (409) or the words the tool says (\"quota exceeded\")"
                ))
            }
        };
        self.expect_kw("as")?;
        let word = self.ident()?;
        let class = match word.as_str() {
            "ok" => crate::failure::FailClass::Ok,
            w => match crate::failure::FailKind::parse(w) {
                Some(k) => crate::failure::FailClass::Kind(k),
                None => {
                    return Err(format!(
                        "line {line}: `fails ... as {w}`: `{w}` is `ok` or one of the kinds of failure ({})",
                        crate::failure::FailKind::names()
                    ))
                }
            },
        };
        t.fails.push(crate::failure::FailRule {
            status,
            text,
            class,
            line,
        });
        Ok(true)
    }

    /// `name { get "/path" describe: "..." input { a: Type } output: Type }`:
    /// what the program says of a tool. Only an api's tool has a request.
    fn tool_contract(&mut self, line: usize, api: bool) -> PResult<ApiTool> {
        let mut t = ApiTool {
            name: self.ident()?,
            line,
            ..Default::default()
        };
        // Written like a function: what it takes, what it answers, then
        // (for an api) its request, `once`, and what the agent is told.
        //   tool add_note(id: Int, body: Text) -> Text once post "/notes/{id}" "Add a note."
        if self.eat_sym("(") {
            t.has_input = true;
            while !self.is_sym(")") {
                self.tool_input(&mut t, api)?;
            }
            self.expect_sym(")")?;
            if self.eat_sym("->") {
                t.output = Some(self.ty()?);
            }
            loop {
                if self.is_kw("once") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                    self.once_word(&mut t)?;
                } else if self.contract_mark(&mut t)?
                    || self.fails_clause(&mut t)?
                    || self.made_headers(&mut t, api)?
                {
                } else if self.is_kw("require") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                    let g = self.guard("a call", "a refund is at most 500.00")?;
                    t.guards.push(g);
                } else if api
                    && t.method.is_empty()
                    && matches!(self.peek(), Tok::Ident(m) if named_method(m))
                    && matches!(self.peek_n(1), Tok::Str(_))
                {
                    self.request_of(&mut t)?;
                } else if api
                    && t.method.is_empty()
                    && matches!(self.peek(), Tok::Ident(m) if matches!(m.as_str(), "operationId" | "operation_id" | "op" | "endpoint"))
                    && matches!(self.peek_n(1), Tok::Str(_))
                {
                    return self.stop("a request is `get \"/path\"`, or `operation \"getOrder\"` in an `api` with the document of its service (`openapi: \"service.yaml\"`)");
                } else if api
                    && t.method.is_empty()
                    && matches!(self.peek(), Tok::Ident(m) if matches!(m.to_ascii_lowercase().as_str(), "propfind" | "proppatch" | "report" | "query" | "search" | "purge" | "copy" | "move" | "link" | "unlink" | "mkcol" | "lock" | "unlock" | "subscribe" | "notify" | "request" | "http"))
                    && matches!(self.peek_n(1), Tok::Str(_))
                {
                    return self.stop("a method beside `get`, `post`, `put`, `patch`, `delete`, `head` and `options` is named: `method \"PROPFIND\" \"/path\"`");
                } else if self.resource(&mut t, api)? || !api && self.whole_of_it(&mut t)? {
                } else if api && self.is_kw("grpc") && matches!(self.peek_n(1), Tok::Str(_)) {
                    return self.stop(habits::RPC.trim_end_matches(": "));
                } else if api
                    && t.method.is_empty()
                    && matches!(self.peek(), Tok::Ident(w) if w != "header" && !named_method(w))
                    && matches!(self.peek_n(1), Tok::Str(_))
                {
                    // `gett "/x"`: refused there, with what a request is.
                    self.request_of(&mut t)?;
                } else if t.describe.is_empty() && matches!(self.peek(), Tok::Str(_)) {
                    t.describe = self.label()?;
                } else if api && self.is_kw("body") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                    return self.stop(&format!(
                        "tool `{}`: a body stands right after the path of its request: `post \"/orders\" body {{ id: id }}`",
                        t.name
                    ));
                } else {
                    break;
                }
            }
            if self.is_sym("{") && matches!(self.peek_n(1), Tok::Ident(w) if w == "fails") {
                return self.stop(&format!(
                    "what `fails` says stands right after the tool, with no braces: `tool {}(...) ... \"What it does.\" fails 409 as ok`",
                    t.name
                ));
            }
            if self.is_sym("{") {
                return Err(format!(
                    "line {0}: tool `{1}` is written like a function, and has no `{{ ... }}` after it: what it does comes after its type, in quotes, with its marks (`tool {1}(id: Text) -> Text reads \"What it gives\"`)",
                    self.line(),
                    t.name
                ));
            }
            return Ok(t);
        }
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let twice = |what: &str, name: &str, line: usize| {
                format!("line {line}: tool `{name}` has two `{what}`: it says one thing of itself")
            };
            if self.setting("describe")? {
                if !t.describe.is_empty() {
                    return Err(twice("describe", &t.name, self.line()));
                }
                t.describe = self.label()?;
            } else if self.setting("output")? {
                if t.output.is_some() {
                    return Err(twice("output", &t.name, self.line()));
                }
                t.output = Some(self.ty()?);
            } else if self.is_kw("once") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                self.once_word(&mut t)?;
            } else if self.contract_mark(&mut t)?
                || self.fails_clause(&mut t)?
                || self.made_headers(&mut t, api)?
            {
            } else if self.is_kw("require") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                let g = self.guard("a call", "a refund is at most 500.00")?;
                t.guards.push(g);
            } else if self.is_kw("input") && matches!(self.peek_n(1), Tok::Sym("{")) {
                if t.has_input {
                    return Err(twice("input", &t.name, self.line()));
                }
                self.bump();
                self.bump();
                t.has_input = true;
                while !self.is_sym("}") {
                    self.tool_input(&mut t, api)?;
                }
                self.expect_sym("}")?;
            } else if self.resource(&mut t, api)? || !api && self.whole_of_it(&mut t)? {
            } else if api
                && matches!(self.peek(), Tok::Ident(_))
                && matches!(self.peek_n(1), Tok::Str(_))
            {
                self.request_of(&mut t)?;
            } else if api {
                return Err(format!(
                    "line {}: a tool of an api holds its request (`get \"/path\"`), `describe: \"...\"`, `input {{ name: Type }}`, `output: Type`, `once`, `acts`, `reads`, `untrusted` and `require`",
                    self.line()
                ));
            } else {
                return Err(format!(
                    "line {}: a tool of an MCP server holds `describe: \"...\"`, `input {{ name: Type }}`, `output: Type`, `once`, `acts`, `reads`, `untrusted`, `require`, and `resource \"docs://{{name}}\"` when it reads one; its request is the server's",
                    self.line()
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(t)
    }

    /// `body args`, of a tool of an MCP server: that input is all that the
    /// server's tool is given, and not one thing among it.
    fn whole_of_it(&mut self, t: &mut ApiTool) -> PResult<bool> {
        if !(self.is_kw("body") && matches!(self.peek_n(1), Tok::Ident(_))) {
            return Ok(false);
        }
        self.bump();
        let name = self.ident()?;
        if t.whole.replace(name).is_some() {
            return self.err(&format!(
                "tool `{}` has two `body`: one input is all that it sends",
                t.name
            ));
        }
        Ok(true)
    }

    /// `resource "docs://{name}"`: what an MCP server gives by its address,
    /// and not through a tool of its own. An `api` has requests, and an MCP
    /// server none: each is told which is which.
    fn resource(&mut self, t: &mut ApiTool, api: bool) -> PResult<bool> {
        if !matches!(self.peek_n(1), Tok::Str(_)) {
            return Ok(false);
        }
        let word = match self.peek() {
            Tok::Ident(w) => w.clone(),
            _ => return Ok(false),
        };
        let line = self.line();
        if matches!(word.as_str(), "resource" | "prompt" | "list") {
            if api {
                return Err(format!(
                    "line {line}: tool `{}`: a `{word}` is an MCP server's, in a `tools` set; a tool of an `api` has a request, like `get \"/pages/{{id}}\"`",
                    t.name
                ));
            }
            if !t.method.is_empty() {
                return Err(format!(
                    "line {line}: tool `{}` has {}: it asks its server for one thing",
                    t.name,
                    match t.method == word {
                        true => format!("two `{word}`"),
                        false => format!("a `{}` already", t.method),
                    }
                ));
            }
            self.bump();
            t.path = self.raw_string()?.replace(OPEN, "{").replace(CLOSE, "}");
            if word == "list"
                && !matches!(
                    t.path.as_str(),
                    "tools" | "prompts" | "resources" | "templates"
                )
            {
                return Err(format!(
                    "line {line}: tool `{}`: a server lists its \"tools\", its \"prompts\", its \"resources\", and the \"templates\" of their addresses, not \"{}\"",
                    t.name, t.path
                ));
            }
            t.method = word;
            return Ok(true);
        }
        if !api
            && matches!(
                word.as_str(),
                "get"
                    | "post"
                    | "put"
                    | "patch"
                    | "delete"
                    | "head"
                    | "options"
                    | "rpc"
                    | "operation"
            )
        {
            return Err(format!(
                "line {line}: tool `{}`: a request (`{word} \"/path\"`) is for a tool of an `api {{ url: ... }}`; this set is an MCP server, which has its own tools, and gives what it holds by its address (`resource \"docs://{{name}}\"`)",
                t.name
            ));
        }
        Ok(false)
    }

    /// `"notion-fetch" as notion_fetch` or `create_branch as gitlab_create_branch`:
    /// a tool its server knows by another name than the program does. The
    /// server's name, when one was written; the program's name comes next.
    fn remote_tool(&mut self, set: &str) -> PResult<Option<String>> {
        let line = self.line();
        let quoted = matches!(self.peek(), Tok::Str(_));
        if !quoted && !(matches!(self.peek(), Tok::Ident(_)) && self.is_kw_at(1, "as")) {
            return Ok(None);
        }
        let remote = if quoted {
            self.string()?
        } else {
            self.ident()?
        };
        if !self.eat_kw("as") {
            return Err(format!(
                "line {line}: tools `{set}`: \"{remote}\" is the name its server knows the tool by; give it a name of the program after `as`: \"{remote}\" as {}",
                leash_name(&remote)
            ));
        }
        if remote.trim().is_empty() || remote.trim() != remote {
            return Err(format!(
                "line {line}: tools `{set}`: a tool's name on its server is written as the server lists it, without spaces around it"
            ));
        }
        Ok(Some(remote))
    }

    /// One program of an `allow`, as (the tool, the program): `git`,
    /// `redis-cli` (the tool `redis_cli`), `"clang++" as clang`.
    fn machine_program(&mut self, set: &str) -> PResult<(String, String)> {
        let line = self.line();
        let program = match self.peek() {
            Tok::Str(_) => self.string()?,
            _ => {
                let mut name = self.ident()?;
                while self.eat_sym("-") {
                    name.push('-');
                    match self.peek().clone() {
                        Tok::Int(n) => {
                            self.bump();
                            name.push_str(&n.to_string());
                        }
                        _ => name.push_str(&self.ident()?),
                    }
                }
                name
            }
        };
        // (A whole path, given a name, is one of an image: `in_an_image`.)
        let whole = program.starts_with('/') && self.is_kw("as") && !program.contains("..");
        let letter = |c: char| c.is_ascii_alphanumeric() || "-_.+".contains(c) || whole && c == '/';
        if program.is_empty()
            || program.starts_with(['-', '.'])
            || !program.chars().all(letter)
            || matches!(self.peek(), Tok::Sym("/"))
        {
            return Err(format!(
                "line {line}: tools `{set}`: `allow` names programs on the PATH (`git`, `redis-cli`, `\"clang++\" as clang`), not a path nor a command line: \"{program}\""
            ));
        }
        let tool = match self.eat_kw("as") {
            true => self.ident()?,
            // One that is a name already keeps it, capitals and all.
            false
                if !program.contains(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    && !program.starts_with(|c: char| c.is_ascii_digit()) =>
            {
                program.clone()
            }
            false => leash_name(&program),
        };
        Ok((tool, program))
    }

    /// Records the server's name of a tool, once for each tool and each name.
    fn rename(e: &mut Endpoint, name: &str, remote: String, line: usize) -> PResult<()> {
        if let Some((n, _)) = e.remote.iter().find(|(n, r)| *r == remote && n != name) {
            return Err(format!(
                "line {line}: tools `{}`: \"{remote}\" is already named `{n}`: a tool of the server has one name in the program",
                e.name
            ));
        }
        if let Some((_, r)) = e.remote.iter().find(|(n, r)| n == name && *r != remote) {
            return Err(format!(
                "line {line}: tools `{}`: `{name}` already names \"{r}\" of its server",
                e.name
            ));
        }
        if remote != name && !e.remote.iter().any(|(n, _)| n == name) {
            e.remote.push((name.to_string(), remote));
        }
        Ok(())
    }

    fn endpoint(&mut self, handlers: bool) -> PResult<Endpoint> {
        let mut e = Endpoint {
            line: self.line(),
            ..Default::default()
        };
        let mut served = false;
        let mut short_line = 0;
        let mut image = image::Said::new();
        e.name = self.ident()?;
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            if self.is_kw("tool") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                served = true;
                let line = self.line();
                self.bump();
                let remote = self.remote_tool(&e.name)?;
                let t = self.tool_contract(line, false)?;
                let named = |(_, place, _): &&(String, Place, String)| {
                    *place == Place::Own && t.method != "prompt"
                };
                if let Some((input, ..)) = t.sent_as.iter().find(named) {
                    return Err(Self::under_its_own(line, &t.name, input));
                }
                if let Some(remote) = remote {
                    Self::rename(&mut e, &t.name, remote, line)?;
                }
                // A tool held to a contract is let in: no need to name it twice.
                if !e.names.contains(&t.name) {
                    e.names.push(t.name.clone());
                }
                e.contracts.push(t);
                self.eat_sym(",");
                continue;
            }
            let key_line = self.line();
            if !handlers && self.signs_in(&mut e)? {
                self.eat_sym(",");
                continue;
            }
            if !handlers && self.is_kw("x402") && matches!(self.peek_n(1), Tok::Sym("{")) {
                self.x402(&mut e)?;
                self.eat_sym(",");
                continue;
            }
            if self.is_kw("headers") && matches!(self.peek_n(1), Tok::Sym("{" | ":")) {
                self.headers(&mut e.headers)?;
                self.eat_sym(",");
                continue;
            }
            if !handlers && self.is_kw("mandate") && matches!(self.peek_n(1), Tok::Sym("{")) {
                self.mandate(&mut e)?;
                self.eat_sym(",");
                continue;
            }
            let key = self.ident()?;
            self.expect_sym(":")?;
            match key.as_str() {
                k if !handlers && image::SAYS.contains(&k) => {
                    self.image_setting(k, key_line, &mut image)?
                }
                "url" => {
                    served = true;
                    let what = format!("`{}`", e.name);
                    (e.url, e.url_var) = self.address_of(&what, !handlers, true)?;
                }
                "hosts" if !handlers => {
                    let what = format!("tools `{}`", e.name);
                    self.hosts(&what, key_line, &mut e.hosts)?
                }
                "ucp" if !handlers => {
                    let p = self.string()?;
                    if !(p.starts_with("https://") || p.starts_with("http://") && crate::net::is_local(&p)) {
                        return Err(format!(
                            "line {key_line}: `ucp` is the address of the profile that says who buys, on `https://`: shops read it (`ucp: \"https://example.com/ucp-profile.json\"`)"
                        ));
                    }
                    e.ucp = Some(p);
                }
                // An MCP server that is a program of this machine.
                "command" if !handlers => {
                    served = true;
                    let c = self.string()?;
                    if !crate::mcp_stdio::bare(&c) {
                        return Err(format!(
                            "line {key_line}: `command` is the name of a program on the PATH (`npx`, `uvx`, `my-server`), not a path or a command line: its arguments go in `args: [...]`"
                        ));
                    }
                    e.command = Some(c);
                }
                "args" if !handlers => {
                    self.expect_sym("[")?;
                    while !self.is_sym("]") {
                        let a = self.string()?;
                        e.args.push(a);
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                }
                "env" if !handlers && self.is_sym("{") => self.env_set(&mut e.env_set)?,
                "env" if !handlers => {
                    for v in self.ident_list()? {
                        if !e.env.contains(&v) {
                            e.env.push(v);
                        }
                    }
                }
                // Programs of this machine: each one a tool.
                "allow" => {
                    e.cli = true;
                    self.expect_sym("[")?;
                    while !self.is_sym("]") {
                        let line = self.line();
                        let (tool, program) = self.machine_program(&e.name)?;
                        self.eat_sym(",");
                        Self::rename(&mut e, &tool, program.clone(), line)?;
                        if e.contracts.iter().any(|c| c.name == tool) {
                            continue;
                        }
                        e.names.push(tool.clone());
                        let mut c = ApiTool {
                            describe: format!(
                                "Run the `{program}` program on this machine, with these arguments, in the directory it is given; answers what it printed. Paths are inside that directory."
                            ),
                            inputs: vec![("args".into(), Type::List(Box::new(Type::Text)))],
                            has_input: true,
                            output: Some(Type::Text),
                            line: e.line,
                            name: tool,
                            ..Default::default()
                        };
                        crate::reply::add(&mut c, &[crate::reply::STDIN, crate::reply::ENV]);
                        e.contracts.push(c);
                    }
                    self.expect_sym("]")?;
                }
                "root" => {
                    let r = self.string()?;
                    if r.starts_with('/') || r.starts_with('~') || r.split(['/', '\\']).any(|p| p == "..") {
                        return Err(format!(
                            "line {}: `root` is a folder inside the program's directory, without `..`",
                            self.line()
                        ));
                    }
                    e.root = Some(r)
                }
                "key" => {
                    e.key = Some(self.key_or_the_runs()?);
                    e.key_per_tenant = self.per_tenant();
                }
                // `use: all`: whatever the server lists when a run begins.
                "use" if !handlers && self.is_kw("all") => {
                    served = true;
                    self.ident()?;
                    e.all = true;
                    if !e.names.iter().any(|n| n == EVERY) {
                        e.names.push(EVERY.into());
                    }
                }
                "use" if !handlers && !self.is_sym("[") => {
                    return self.err("the names of the server's tools, `[find, lend]`, or `all` (whatever it lists when a run begins)")
                }
                "use" => {
                    served = true;
                    self.expect_sym("[")?;
                    if !handlers && self.is_sym("*") {
                        return Err(format!("line {}: every tool the server lists is `use: all`", self.line()));
                    }
                    while !self.is_sym("]") {
                        let line = self.line();
                        let n = match self.remote_tool(&e.name)? {
                            Some(remote) => {
                                let n = self.ident()?;
                                Self::rename(&mut e, &n, remote, line)?;
                                n
                            }
                            None => self.ident()?,
                        };
                        if !e.names.contains(&n) {
                            e.names.push(n);
                        }
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                }
                "reads" | "untrusted" if !handlers => {
                    let list = match self.eat_kw("all") {
                        true => vec![EVERY.to_string()],
                        false => self.ident_list()?,
                    };
                    let twice = match key.as_str() {
                        "reads" => e.reads.replace(list).is_some(),
                        _ => {
                            let was = !e.untrusted.is_empty();
                            e.untrusted = list;
                            was
                        }
                    };
                    if twice {
                        return Err(format!(
                            "line {key_line}: tools `{}` has two `{key}:`: write the tools in one list",
                            e.name
                        ));
                    }
                    short_line = short_line.max(key_line);
                }
                "once" if !handlers => {
                    if !e.once.is_empty() {
                        return Err(format!(
                            "line {key_line}: tools `{}` has two `once:`: write the tools in one list",
                            e.name
                        ));
                    }
                    // `once: [refund by order, send_reply]`, `once: all`
                    if self.eat_kw("all") {
                        e.once.push((EVERY.to_string(), None));
                    } else {
                        self.expect_sym("[")?;
                        while !self.is_sym("]") {
                            let n = self.ident()?;
                            let by = if self.eat_kw("by") { Some(self.ident()?) } else { None };
                            e.once.push((n, by));
                            self.eat_sym(",");
                        }
                        self.expect_sym("]")?;
                    }
                    if e.once.is_empty() {
                        return Err(format!(
                            "line {key_line}: tools `{}`: `once: []` names no tool; leave it out",
                            e.name
                        ));
                    }
                    short_line = short_line.max(key_line);
                }
                "pending" if !handlers => {
                    if !e.pending.is_empty() {
                        return Err(format!(
                            "line {key_line}: tools `{}` has two `pending:`: write the tools in one list",
                            e.name
                        ));
                    }
                    // `pending: [send_reply by thread]`
                    self.expect_sym("[")?;
                    while !self.is_sym("]") {
                        let n = self.ident()?;
                        if !self.eat_kw("by") {
                            return Err(format!(
                                "line {key_line}: `pending: [{n}]`: say which input names the call, `{n} by <input>`"
                            ));
                        }
                        let by = self.ident()?;
                        e.pending.push((n, by));
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                    if e.pending.is_empty() {
                        return Err(format!(
                            "line {key_line}: tools `{}`: `pending: []` names no tool; leave it out",
                            e.name
                        ));
                    }
                    short_line = short_line.max(key_line);
                }
                "optional" if !handlers => {
                    if !e.optional.is_empty() {
                        return Err(format!(
                            "line {key_line}: tools `{}` has two `optional:`: write the tools in one list",
                            e.name
                        ));
                    }
                    e.optional = match self.eat_kw("all") {
                        true => vec![EVERY.to_string()],
                        false => self.ident_list()?,
                    };
                    short_line = short_line.max(key_line);
                }
                "acts" if !handlers => {
                    return Err(format!(
                        "line {key_line}: tools `{}`: name the tools that only read, in `reads: [...]`; every other tool of the set acts",
                        e.name
                    ));
                }
                "timeout" => {
                    e.timeout = Some(self.set_time("`timeout` takes a duration of 10ms or more: 30s, 2m", 10)?)
                }
                "quiet" if !handlers => e.quiet = Some(self.silence()?),
                "tries" if !handlers => e.tries = Some(self.tries_of_a_call(key_line)?),
                "metadata" => e.metadata = self.facts("metadata")?,
                "client" if !handlers => {
                    let (at, form) = (self.line(), "`client: { name: \"acme-desk\"  version: \"3.1\" }`: whom the server is told that it speaks with");
                    let said = if self.is_sym("{") { self.facts("client")? } else { vec![] };
                    let of = |k: &str| match said.iter().find(|(name, _)| name == k) {
                        Some((_, Value::String(v))) if !v.trim().is_empty() => Some(v.clone()),
                        _ => None,
                    };
                    e.speaks.client = match (of("name"), of("version"), said.len()) {
                        (Some(name), Some(version), 2) => Some((name, version)),
                        _ => return Err(format!("line {at}: tools `{}`: {form}", e.name)),
                    };
                }
                "protocol" if !handlers => {
                    let version = self.string()?;
                    if let Some(why) = crate::mcp::unspoken(&version) {
                        return Err(format!("line {key_line}: tools `{}`: {why}", e.name));
                    }
                    e.speaks.protocol = Some(version);
                }
                "rest" if !handlers => e.rest = Some(self.rest_after()?),
                "paths" if !handlers => match self.ident()?.as_str() {
                    "any" => e.any_path = true,
                    "inside" => e.any_path = false,
                    other => {
                        return Err(format!(
                            "line {key_line}: tools `{}`: `paths` is `inside` (an argument that leads out of `root` is refused; so it is when nothing is said) or `any` (arguments are not read for paths: a query, a text), not `{other}`",
                            e.name
                        ))
                    }
                },
                "proto" => {
                    return Err(format!(
                        "line {key_line}: a service that speaks gRPC is an `api`, not a set of `tools`: `api {} {{ url: ...  proto: \"orders.proto\"  tool get_order(id: Text) -> Order reads rpc \"shop.v1.Orders/GetOrder\" \"One order.\" }}`",
                        e.name
                    ))
                }
                "openapi" => {
                    return Err(format!(
                        "line {key_line}: a service that an OpenAPI document describes is an `api`, not a set of `tools`: `api {} {{ url: ...  openapi: \"service.yaml\"  tool get_order(id: Text) -> Order reads operation \"getOrder\" \"One order.\" }}`",
                        e.name
                    ))
                }
                _ => {
                    return Err(format!(
                        "line {}: expected `url`, `hosts`, `ucp`, `command`, `args`, `env`, `client`, `protocol`, `key`, `headers {{ ... }}`, `use`, `reads`, `untrusted`, `once`, `timeout`, `quiet`, `rest`, `tries`, `metadata`, `allow`, `root`, `paths`, `image` (and what is of its container: `volumes`, `ports`, `network`, `pull`, `container`, `cleanup`, `memory`, `options`) or a `tool`, not `{key}`",
                        self.line()
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        let listed = e.cli;
        self.in_an_image(&mut e, image, listed, served)?;
        // Programs of the machine are a set of their own: mixed with a
        // server's tools, a name of the server's would run as a program.
        if e.cli && served {
            return Err(format!(
                "line {}: `tools {}` lists programs with `allow`: a set of programs has no `url`, `use` or `tool` of its own",
                e.line, e.name
            ));
        }
        if e.command.is_some() && (e.url.is_some() || e.url_var.is_some()) {
            return Err(format!(
                "line {}: `tools {}` has both `url` and `command`: its server is reached at an address, or started on this machine, not both",
                e.line, e.name
            ));
        }
        if e.command.is_none()
            && (!e.args.is_empty() || !(e.env.is_empty() && e.env_set.is_empty()) && !e.cli)
        {
            return Err(format!(
                "line {}: `tools {}` has `args` or `env` without `command`: they are for a server started on this machine (`env` for the programs of an `allow` too)",
                e.line, e.name
            ));
        }
        let mcp = e.command.is_some() || e.url.is_some() || e.url_var.is_some();
        if (e.speaks.client.is_some() || e.speaks.protocol.is_some()) && !mcp {
            return Err(format!(
                "line {}: `tools {}`: `client` and `protocol` say how an MCP server is spoken to, and it has none: no `url` and no `command`",
                e.line, e.name
            ));
        }
        if e.any_path && !e.cli {
            return Err(format!(
                "line {}: `tools {}` has `paths` without `allow`: it is for the arguments of the machine's programs",
                e.line, e.name
            ));
        }
        if !e.headers.is_empty() && e.url.is_none() && e.url_var.is_none() {
            return Err(format!(
                "line {}: `tools {}` has `headers` and no `url`: they are said to a server reached at an address",
                e.line, e.name
            ));
        }
        if e.command.is_some() && e.key.is_some() {
            return Err(format!(
                "line {}: `tools {}` is started on this machine: it gets its key from a variable named in `env: [...]`, not `key:`",
                e.line, e.name
            ));
        }
        if handlers && !e.remote.is_empty() {
            return Err(format!(
                "line {}: `handlers {}`: a handler's name is the one the application is sent; `as` is for the tools of a server",
                e.line, e.name
            ));
        }
        if e.cli && (!e.once.is_empty() || !e.pending.is_empty()) {
            return Err(format!(
                "line {short_line}: `tools {}` lists programs with `allow`: `once:` and `pending:` are for the tools of a server; of a program, `reads: [...]` says that it only reads, and `untrusted: [...]` that it prints what others wrote",
                e.name
            ));
        }
        // A program may do anything, and is taken to act, unless the set says
        // that it only reads.
        if e.cli {
            let (reads, untrusted) = (
                e.reads.take().unwrap_or_default(),
                std::mem::take(&mut e.untrusted),
            );
            for (key, list) in [("reads", &reads), ("untrusted", &untrusted)] {
                if let Some(n) = list.iter().find(|n| *n != EVERY && !e.names.contains(n)) {
                    let hint = e
                        .remote
                        .iter()
                        .find(|(_, r)| r == n)
                        .map(|(p, _)| format!(": it is called as `{p}` here"))
                        .unwrap_or_else(|| ", which lists its programs in `allow: [...]`".into());
                    return Err(format!(
                        "line {short_line}: `{key}: [{n}]`: tools `{}` has no program `{n}`{hint}",
                        e.name
                    ));
                }
            }
            let of = |list: &[String], n: &String| list.iter().any(|w| w == n || w == EVERY);
            for c in &mut e.contracts {
                c.reads = of(&reads, &c.name);
                c.acts = !c.reads;
                c.untrusted = of(&untrusted, &c.name);
            }
        }
        if !e.cli && e.reads.is_none() && !e.untrusted.is_empty() {
            return Err(format!(
                "line {short_line}: tools `{}` says which tools answer untrusted text, and not which only read: write `reads: [...]` beside it (`reads: []` when every tool acts)",
                e.name
            ));
        }
        let reads = e.reads.clone().unwrap_or_default();
        let once: Vec<String> = e.once.iter().map(|(n, _)| n.clone()).collect();
        for n in &once {
            if reads.contains(n) {
                let what = match n == EVERY {
                    true => "says `all`".to_string(),
                    false => format!("names `{n}`"),
                };
                return Err(format!(
                    "line {short_line}: tools `{}` {what} in `reads:` and in `once:`: a tool done once acts, and is not one that only reads",
                    e.name
                ));
            }
        }
        let pending: Vec<String> = e.pending.iter().map(|(n, _)| n.clone()).collect();
        for n in &pending {
            if reads.contains(n) {
                return Err(format!(
                    "line {short_line}: tools `{}` names `{n}` in `reads:` and in `pending:`: a tool that only reads is never asked about",
                    e.name
                ));
            }
        }
        for (key, list) in [
            ("reads", &reads),
            ("untrusted", &e.untrusted.clone()),
            ("once", &once),
            ("pending", &pending),
            ("optional", &e.optional.clone()),
        ] {
            let mut seen = std::collections::HashSet::new();
            for n in list.iter().filter(|n| *n != EVERY) {
                // Of a set that is all its server lists: named here, it is
                // one the program speaks of.
                if e.all && !e.names.contains(n) {
                    e.names.push(n.clone());
                }
                if !e.names.contains(n) {
                    let hint = e
                        .remote
                        .iter()
                        .find(|(_, r)| r == n)
                        .map(|(p, _)| format!(": the program names it `{p}`"))
                        .unwrap_or_else(|| ", which names its tools in `use: [...]`".into());
                    return Err(format!(
                        "line {short_line}: `{key}: [{n}]`: tools `{}` has no tool `{n}`{hint}",
                        e.name
                    ));
                }
                if e.contracts.iter().any(|c| &c.name == n) {
                    return Err(format!(
                        "line {short_line}: `{key}: [{n}]`: `{n}` has a contract of its own, which says what it is: write `{key}` in it"
                    ));
                }
                if !seen.insert(n) {
                    return Err(format!(
                        "line {short_line}: tools `{}` names `{n}` twice in `{key}:`",
                        e.name
                    ));
                }
            }
        }
        Ok(e)
    }

    /// A call a test looks for: `cancel_hotel`, `cancel_hotel(id: "h1")`.
    fn seen(&mut self) -> PResult<CallSeen> {
        Ok(CallSeen {
            tool: self.dotted()?,
            args: if self.is_sym("(") {
                self.named_args()?
            } else {
                vec![]
            },
        })
    }

    /// `emitted paid(id: "A-1")`, by the fields of what the signal carries,
    /// or `emitted incident("till")`, by the whole of it: under no name.
    fn said_signal(&mut self) -> PResult<CallSeen> {
        let at = self.pos;
        let tool = self.dotted()?;
        let named =
            matches!(self.peek_n(1), Tok::Ident(_)) && matches!(self.peek_n(2), Tok::Sym(":"));
        if !self.is_sym("(") || named || matches!(self.peek_n(1), Tok::Sym(")")) {
            self.pos = at;
            return self.seen();
        }
        self.bump();
        let whole = self.expr()?;
        self.expect_sym(")")?;
        Ok(CallSeen {
            tool,
            args: vec![(String::new(), whole)],
        })
    }

    /// Whether the name of a workflow stands behind the word that is `at`
    /// so many from here, `cancelled job`: on its line, and not the first
    /// word of what the test says next (`expect cancelled expect said "x"`),
    /// unless its id stands behind it (`cancelled answer("t-1")`).
    fn names_one_after(&self, at: usize) -> bool {
        const NEXT: [&str; 13] = [
            "expect", "run", "fork", "answer", "later", "signal", "webhook", "cancel", "clock",
            "tool", "task", "take", "close",
        ];
        let line = |n: usize| self.toks.get(self.pos + n).map(|t| t.line);
        let with_id = matches!(self.peek_n(at + 2), Tok::Sym("("));
        matches!(self.peek_n(at + 1), Tok::Ident(w) if with_id || !NEXT.contains(&w.as_str()))
            && line(at) == line(at + 1)
    }

    /// `event lock.waiting in pay`, `begun reminder(id: 7)`, `emitted paid`,
    /// `notified owner "not charged"`: in a test, at least one; `2 times`
    /// after it, so many; `!` before it, none.
    #[inline(never)]
    fn counted(&mut self) -> PResult<Option<Expectation>> {
        let none = self.is_sym("!");
        let at = usize::from(none);
        let text = |n: usize| matches!(self.peek_n(at + n), Tok::Str(_));
        let said = self.is_kw_at(at, "said") && text(1);
        let told = self.is_kw_at(at, "told") && text(2);
        // Its name stands on its line: `expect !notified` says nobody's, and
        // what comes below it is another line.
        let there = |n: usize| self.toks.get(self.pos + n).map(|t| t.line);
        let named = matches!(self.peek_n(at + 1), Tok::Ident(_)) && there(at) == there(at + 1);
        // `cancelled account("ana")`, `told account("ana") "..."`: another run.
        let to_run = matches!(self.peek_n(at + 2), Tok::Sym("("));
        // `cancelled job "no need"`: whichever run of `job`, where the test
        // does not know the id that `spawn` gave.
        let some_run = self.is_kw_at(at, "cancelled") && self.names_one_after(at);
        let of = ["event", "begun", "emitted", "notified", "loaded", "asked"]
            .into_iter()
            .chain(["read"].into_iter().filter(|_| text(2)))
            .chain(["cancelled"].into_iter().filter(|_| to_run || some_run))
            .chain(["told"].into_iter().filter(|_| to_run))
            .find(|w| named && self.is_kw_at(at, w))
            .or(said.then_some("said"))
            .or(told.then_some("told"));
        let Some(of) = of else {
            return Ok(None);
        };
        (0..=at).for_each(|_| {
            self.bump();
        });
        let e = match of {
            "event" => {
                let kind = self.dotted()?;
                let step = match self.eat_kw("in") {
                    true => Some(self.ident()?),
                    false => None,
                };
                Expectation::Event(kind, step)
            }
            "loaded" => Expectation::Loaded(self.ident()?),
            "asked" => {
                let agent = self.ident()?;
                let task = match self.eat_kw("in") {
                    true => Some(self.ident()?),
                    false => None,
                };
                Expectation::Asked(agent, task)
            }
            "read" => {
                let skill = self.ident()?;
                Expectation::ReadSkill(skill, self.string()?)
            }
            "begun" => Expectation::Begun(self.seen()?),
            "emitted" => Expectation::Emitted(self.said_signal()?),
            "said" => Expectation::Said(self.string()?),
            "told" if !to_run => {
                let task = self.ident()?;
                Expectation::Told(task, self.string()?)
            }
            "cancelled" | "told" => {
                let workflow = self.ident()?;
                let which = match to_run {
                    true => Some(self.which_run(&format!("expect {of} {workflow}"))?),
                    false => None,
                };
                let text = match self.peek() {
                    Tok::Str(_) => Some(self.string()?),
                    _ if of == "told" && !none => {
                        return self.err("expected what it was told: a text")
                    }
                    _ => None,
                };
                Expectation::Reached {
                    workflow,
                    which,
                    text,
                    stopped: of == "cancelled",
                }
            }
            _ => {
                let role = self.ident()?;
                let text = match self.peek() {
                    Tok::Str(_) => Some(self.string()?),
                    _ => None,
                };
                Expectation::Notified(role, text)
            }
        };
        if none {
            return Ok(Some(Expectation::Count(Box::new(e), 0)));
        }
        if let (Tok::Int(n), true) = (
            self.peek().clone(),
            self.is_kw_at(1, "times") || self.is_kw_at(1, "time"),
        ) {
            self.bump();
            self.bump();
            return match usize::try_from(n) {
                Ok(n) => Ok(Some(Expectation::Count(Box::new(e), n))),
                Err(_) => self.err("what a test counts is counted from 0"),
            };
        }
        Ok(Some(e))
    }

    fn named_args(&mut self) -> PResult<Vec<(String, Expr)>> {
        // `call tell(what)`: the name of what is called stands before it.
        let called = match (self.pos.checked_sub(1)).map(|p| &self.toks[p].tok) {
            Some(Tok::Ident(n)) if self.is_sym("(") => n.clone(),
            _ => "reply".into(),
        };
        self.expect_sym("(")?;
        let mut args = vec![];
        while !self.is_sym(")") {
            // `run back(1)`: a value with no name in front of it.
            if !(matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_n(1), Tok::Sym(":"))) {
                let how = match (self.peek(), self.peek_n(1)) {
                    (Tok::Ident(v), Tok::Sym(")" | ",")) => {
                        format!("`{called}({v}: {v})`, not `{called}({v})`")
                    }
                    // The names it has, where the workflow stands above.
                    (Tok::Str(_) | Tok::Int(_), _) => {
                        let name = self.first_input(&called).unwrap_or("name");
                        let given = self.written();
                        format!("`{called}({name}: {given})`, not `{called}({given})`")
                    }
                    _ => {
                        let name = self.first_input(&called).unwrap_or("name");
                        format!("`{called}({name}: ...)`, not `{called}(...)`")
                    }
                };
                return self.stop(&format!(
                    "each value is given by the name of its input: {how}"
                ));
            }
            let name = self.ident()?;
            self.expect_sym(":")?;
            args.push((name, self.expr()?));
            self.eat_sym(",");
        }
        self.expect_sym(")")?;
        Ok(args)
    }

    /// `given account("ana") running shows State { ... }`, `... done returns
    /// ...`, `... failed "why"`: how a run of another workflow stands.
    fn given_run(&mut self, steps: &mut Vec<TestStep>) -> PResult<bool> {
        const STATES: [&str; 5] = ["running", "waiting", "done", "failed", "cancelled"];
        if !matches!(self.peek(), Tok::Ident(_)) || !matches!(self.peek_n(1), Tok::Sym("(")) {
            return Ok(false);
        }
        let mut depth = 0;
        let end = self.toks[self.pos + 1..].iter().position(|t| {
            match t.tok {
                Tok::Sym("(") => depth += 1,
                Tok::Sym(")") => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        let after = end
            .and_then(|e| self.toks.get(self.pos + e + 2))
            .map(|t| &t.tok);
        if !matches!(after, Some(Tok::Ident(w)) if STATES.contains(&w.as_str())) {
            return Ok(false);
        }
        let line = self.line();
        let workflow = self.ident()?;
        let which = self.which_run(&format!("given {workflow}"))?;
        let mut g = GivenRun {
            workflow,
            which,
            state: self.ident()?,
            after: None,
            shows: None,
            returns: None,
            why: None,
            line,
        };
        if self.is_kw("after") {
            self.bump();
            g.after = Some(self.duration("`after`")?);
        }
        if matches!(g.state.as_str(), "failed" | "cancelled") && matches!(self.peek(), Tok::Str(_))
        {
            g.why = Some(self.expr()?);
        }
        loop {
            if g.returns.is_none() && self.eat_kw("returns") {
                if g.state != "done" {
                    return Err(format!(
                        "line {line}: only a run that is done has a result: `given {}(...) done returns ...`",
                        g.workflow
                    ));
                }
                g.returns = Some(self.expr()?);
            } else if g.shows.is_none() && self.eat_kw("shows") {
                g.shows = Some(self.expr()?);
            } else {
                break;
            }
        }
        steps.push(TestStep::GivenRun(Box::new(g)));
        Ok(true)
    }

    /// `account("A-17") held`, `deploy held shared for 5m`, after `given`;
    /// nothing is read, and `false` said, when it is something else.
    #[inline(never)]
    fn given_held(&mut self, steps: &mut Vec<TestStep>) -> PResult<bool> {
        let (start, line) = (self.pos, self.line());
        if !matches!(self.peek(), Tok::Ident(_))
            || !matches!(self.peek_n(1), Tok::Ident(w) if w == "held")
        {
            // A lock with its key: `held` follows the `)` that closes it.
            if !matches!(self.peek(), Tok::Ident(_)) || !matches!(self.peek_n(1), Tok::Sym("(")) {
                return Ok(false);
            }
            let mut depth = 0;
            let end = self.toks[self.pos + 1..].iter().position(|t| {
                match t.tok {
                    Tok::Sym("(") => depth += 1,
                    Tok::Sym(")") => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            let after = end
                .and_then(|e| self.toks.get(start + e + 2))
                .map(|t| &t.tok);
            if !matches!(after, Some(Tok::Ident(w)) if w == "held") {
                return Ok(false);
            }
        }
        let lock = self.ident()?;
        let mut args = vec![];
        if self.eat_sym("(") {
            while !self.is_sym(")") {
                args.push(self.expr()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
            self.expect_sym(")")?;
        }
        self.expect_kw("held")?;
        let shared = self.eat_kw("shared");
        let time = if self.eat_kw("for") {
            Some(self.duration("`held for`")?)
        } else {
            None
        };
        let on = HoldOn {
            lock,
            args,
            one: None,
            shared,
        };
        steps.push(TestStep::GivenHeld(on, time, line));
        Ok(true)
    }

    /// `fork before write with plan = "another", tries[1] = 3`.
    #[inline(never)]
    fn test_fork(&mut self, line: usize) -> PResult<ForkTest> {
        let failed = self.eat_kw("failed");
        let before = match self.eat_kw("before") {
            true => Some(self.step_named()?),
            false => None,
        };
        let mut set = vec![];
        if self.eat_kw("with") {
            loop {
                let name = self.step_named()?;
                self.expect_sym("=")?;
                set.push((name, self.expr()?));
                if !self.eat_sym(",") {
                    break;
                }
            }
        }
        if before.is_none() && set.is_empty() && !failed {
            return self.err(
                "a `fork` says where it goes back to, what it changes, or both: `fork before write with plan = \"another\"`; or that it goes on from what failed: `fork failed`",
            );
        }
        Ok(ForkTest {
            failed,
            before,
            set,
            line,
        })
    }

    /// A step as a person names it: `write`, `write[1]` in a loop, or its
    /// path in quotes, `"main/write"`.
    fn step_named(&mut self) -> PResult<String> {
        if let Tok::Str(_) = self.peek() {
            return self.string();
        }
        let mut name = self.ident()?;
        if self.is_sym("[") {
            if let Tok::Int(n) = self.peek_n(1) {
                name.push_str(&format!("[{n}]"));
                self.bump();
                self.bump();
                self.expect_sym("]")?;
            }
        }
        Ok(name)
    }

    /// `webhook "/github" "issues" { action: "opened" }`, and `webhook
    /// "/stripe" "calls/paid.json"`: what a test has a service send.
    fn hook_call(&mut self, line: usize) -> PResult<HookCall> {
        // `events shop "parcels/7" "com.carrier.parcel" { ... }`: a message
        // that comes at a broker, on that topic.
        let block = match self.eat_kw("events") {
            true => Some(self.ident()?),
            false => {
                self.expect_kw("webhook")?;
                None
            }
        };
        let path = self.string()?;
        // (A message is any value, after its event on the same line.)
        let more = match self.toks.get(self.pos + 1) {
            Some(t) if block.is_some() => {
                t.line == self.toks[self.pos].line && !matches!(t.tok, Tok::Sym("}") | Tok::Eof)
            }
            Some(t) => matches!(t.tok, Tok::Str(_) | Tok::Sym("{")),
            None => false,
        };
        let event = match matches!(self.peek(), Tok::Str(_)) && more {
            true => self.string()?,
            false => String::new(),
        };
        let body = match self.peek() {
            _ if block.is_some() => HookBody::Said(self.expr()?),
            Tok::Str(_) => HookBody::File(self.string()?),
            Tok::Sym("{") => HookBody::Said(self.expr()?),
            _ => {
                return self.stop(&format!(
                    "`webhook` in a test says what the service sends: the address, the event, then the call, or a file that holds one: `webhook \"{path}\" \"issues\" {{ action: \"opened\" }}`, `webhook \"{path}\" \"issues\" \"calls/issue.json\"`"
                ))
            }
        };
        Ok(HookCall {
            path,
            block,
            event,
            body,
            line,
        })
    }

    fn test(&mut self) -> PResult<TestDecl> {
        let line = self.line();
        self.bump();
        let name = self.string()?;
        self.expect_sym("{")?;
        let mut t = TestDecl {
            name,
            workflow: String::new(),
            which: WhichRun::New,
            args: vec![],
            role: String::new(),
            who: None,
            hook: None,
            said: None,
            also: vec![],
            steps: vec![],
            own: 0..0,
            line,
            then: vec![],
        };
        // The runs already read, when the test has several; and where in the
        // steps of the one being read its `run` line stands.
        let mut before: Vec<TestDecl> = vec![];
        let mut ran_at = 0;
        while !self.is_sym("}") {
            let l = self.line();
            let forks = self.is_kw("fork");
            if forks && t.workflow.is_empty() {
                return self.err(
                    "a `fork` goes back in the run above it: `run draft(...) as owner` first, and what is said of it",
                );
            }
            if forks || self.is_kw("run") {
                self.bump();
                if !t.workflow.is_empty() {
                    // What is `given` since the last `run` is what this one
                    // finds, and so is a rule set once nothing more
                    // happens in the last. Something `given` before an
                    // `expect` of the last is what that one found.
                    let said = t.steps.split_off(ran_at);
                    let last = said.iter().rposition(TestStep::is_moment);
                    let held = said.iter().rposition(|s| matches!(s, TestStep::Expect(..)));
                    let mut given = vec![];
                    for (i, s) in said.into_iter().enumerate() {
                        let set = matches!(s, TestStep::RuleSet { .. }) && Some(i) > last;
                        match s.is_given() && Some(i) > held || set {
                            true => given.push(s),
                            false => t.steps.push(s),
                        }
                    }
                    let next = TestDecl {
                        name: t.name.clone(),
                        workflow: String::new(),
                        which: WhichRun::New,
                        args: vec![],
                        role: String::new(),
                        who: None,
                        hook: None,
                        said: None,
                        also: vec![],
                        steps: given,
                        own: 0..0,
                        line: l,
                        then: vec![],
                    };
                    before.push(std::mem::replace(&mut t, next));
                }
                if before.is_empty() {
                    for s in &mut t.steps {
                        match s {
                            TestStep::ItemHand(h) => h.early = true,
                            TestStep::Away(a) => a.early = true,
                            _ => {}
                        }
                    }
                }
                ran_at = t.steps.len();
                if forks {
                    let of = before.last().expect("a run above it");
                    (t.workflow, t.role) = (of.workflow.clone(), of.role.clone());
                    t.who = of.who.clone();
                    let fork = self.test_fork(l)?;
                    t.steps.push(TestStep::Fork(fork));
                    continue;
                }
                if let (Tok::Ident(w), Tok::Ident(of)) =
                    (self.peek().clone(), self.peek_n(1).clone())
                {
                    let which = match w.as_str() {
                        "begun" => WhichRun::Begun,
                        "above" => WhichRun::Above,
                        _ => WhichRun::New,
                    };
                    if which != WhichRun::New {
                        // The line ended after it: `of` begins the next one.
                        const NEXT: &[&str] = &[
                            "answer", "cancel", "clock", "expect", "fork", "given", "judge",
                            "later", "run", "signal", "task", "tool",
                        ];
                        if NEXT.contains(&of.as_str()) && !self.is_workflow(&of) {
                            let its = match (before.last(), which) {
                                (Some(t), WhichRun::Above) => &t.workflow,
                                _ => "the_workflow",
                            };
                            return self.stop(&format!(
                                "`run {w}` says of which workflow the run is: `run {w} {its}`"
                            ));
                        }
                        if before.is_empty() {
                            return self.stop(&format!(
                                "`run {w} {of}` goes on with a run the test has already, and this is its first: `run {of}(...) as ...`"
                            ));
                        }
                        self.bump();
                        t.which = which;
                        t.workflow = self.workflow_name()?;
                        if self.is_sym("(") {
                            t.args = self.named_args()?;
                        }
                        if self.is_kw("as") || self.is_kw("who") {
                            let why = match which {
                                WhichRun::Begun => "what began it says as whom",
                                _ => "it has the role it began with",
                            };
                            return self.stop(&format!("`run {w} {of}` takes no `as`: {why}"));
                        }
                        continue;
                    }
                }
                t.workflow = self.workflow_name()?;
                if self.is_kw("from")
                    && self.is_kw_at(1, "signal")
                    && matches!(self.peek_n(2), Tok::Ident(_))
                {
                    self.bump();
                    t.said = Some(self.signal_said(l)?);
                    while self.is_kw("and") && matches!(self.peek_n(1), Tok::Ident(_)) {
                        t.also.push(self.signal_said(l)?);
                    }
                    if self.is_kw("as") {
                        return self.stop(
                            "a run that a signal begins has the role that listens for it: leave the `as` out",
                        );
                    }
                    continue;
                }
                if self.is_kw("from")
                    && (self.is_kw_at(1, "webhook")
                        || (self.is_kw_at(1, "events") && matches!(self.peek_n(3), Tok::Str(_))))
                {
                    self.bump();
                    t.hook = Some(self.hook_call(l)?);
                    if self.is_kw("as") {
                        return self.stop(
                            "a run that another service begins has the role that listens for the signal it says: leave the `as` out",
                        );
                    }
                    continue;
                }
                t.args = self.named_args()?;
                if self.eat_kw("as") {
                    t.role = self.ident()?;
                }
                if self.eat_kw("who") {
                    t.who = Some(self.person()?);
                }
            } else if self.eat_kw("given") {
                // `given queue fixes has [Fix { ... }, ...]`: what a queue
                // holds before the run, as earlier runs left it.
                if self.is_kw("queue") && matches!(self.peek_n(1), Tok::Ident(_)) {
                    if let (Tok::Ident(q), false) = (
                        self.peek_n(1).clone(),
                        matches!(self.peek_n(2), Tok::Ident(w) if w == "has"),
                    ) {
                        return Err(format!(
                            "line {}: what a queue holds before the run is said `given queue {q} has [...]`",
                            self.line()
                        ));
                    }
                    let line = self.line();
                    self.bump();
                    let q = self.ident()?;
                    self.bump();
                    t.steps.push(TestStep::GivenQueue(q, self.expr()?, line));
                    continue;
                }
                // `given db shop holds schema on TEST_DB`: what a database
                // holds, for the queries of its tools to be played on.
                if self.is_kw("db") && matches!(self.peek_n(1), Tok::Ident(_)) {
                    let line = self.line();
                    self.bump();
                    let db = self.ident()?;
                    if !self.eat_kw("holds") {
                        return self.stop(&format!(
                            "what a database holds before the run is said `given db {db} holds schema`: a text of statements that make its tables and put rows in them"
                        ));
                    }
                    let text = self.expr()?;
                    let on = match self.eat_kw("on") {
                        false => None,
                        true => match self.bump() {
                            Tok::Ident(v) if crate::ast::is_variable(&v) => Some(v),
                            _ => {
                                return self.err(
                                    "`on` names a variable with the connection string of a database for tests: `given db shop holds schema on TEST_DB`",
                                )
                            }
                        },
                    };
                    t.steps.push(TestStep::GivenDb(crate::ast::GivenDb {
                        db,
                        text,
                        on,
                        line,
                    }));
                    continue;
                }
                // `given account("A-17") held`, `given prices held shared for
                // 5m`: a lock another run holds.
                if self.given_held(&mut t.steps)? || self.given_run(&mut t.steps)? {
                    continue;
                }
                // `given calendar for "u-7" not connected`: who has not
                // signed in yet; everybody has, where a test says nothing.
                let not = |n: usize| {
                    matches!(self.peek_n(n), Tok::Ident(w) if w == "not")
                        && matches!(self.peek_n(n + 1), Tok::Ident(w) if w == "connected")
                };
                let of_one = matches!(self.peek_n(1), Tok::Ident(w) if w == "for") && not(3);
                if matches!(self.peek(), Tok::Ident(_)) && (not(1) || of_one) {
                    let set = self.ident()?;
                    let who = match self.eat_kw("for") {
                        true => Some(self.person()?),
                        false => None,
                    };
                    self.bump();
                    self.bump();
                    t.steps.push(TestStep::Signs(Box::new(SignsLine {
                        set,
                        who,
                        is: false,
                        line: l,
                    })));
                    continue;
                }
                let mut n = self.ident()?;
                // `given care.last_run = "..."`: a shared note.
                if self.is_sym(".") && matches!(self.peek_n(1), Tok::Ident(_)) {
                    self.bump();
                    n = format!("{n}.{}", self.ident()?);
                }
                if self.eat_sym("(") {
                    // `given customer("42") = Profile { ... }`: what a memory
                    // or a session held of one subject before the run.
                    let key = self.expr()?;
                    self.expect_sym(")")?;
                    self.expect_sym("=")?;
                    t.steps.push(TestStep::GivenKept(n, key, self.expr()?));
                    continue;
                }
                self.expect_sym("=")?;
                t.steps.push(TestStep::Given(n, self.expr()?));
            } else if self.eat_kw("tool") {
                let n = self.tool_alone()?;
                let when = if self.eat_kw("when") {
                    Some(self.expr()?)
                } else {
                    None
                };
                let mut says = vec![];
                loop {
                    let takes = match (self.is_kw("takes"), self.peek_n(1).clone()) {
                        (true, Tok::Dur(d)) => {
                            self.bump();
                            self.bump();
                            Some(d)
                        }
                        (true, _) => {
                            self.bump();
                            return self
                                .err("a tool takes a time: `tool fetch takes 5s returns ...`");
                        }
                        _ => None,
                    };
                    let said = if self.eat_kw("fails") {
                        ToolSays::Fails(self.expr()?)
                    } else if self.eat_kw("returns") {
                        ToolSays::Returns(self.expr()?)
                    } else {
                        if matches!(self.peek(), Tok::Sym("(")) {
                            return self.stop("which call it answers is said with `when`: `tool pay when sku == \"a\" returns \"ok\"`");
                        }
                        if self.is_kw("costs") {
                            return self.stop("the money a run counts is what its models cost: `costs` is said of a `task`");
                        }
                        return self.err("expected `returns` or `fails`");
                    };
                    says.push(match takes {
                        Some(d) => ToolSays::Takes(d, Box::new(said)),
                        None => said,
                    });
                    if !self.eat_kw("then") {
                        break;
                    }
                }
                t.steps.push(TestStep::Tool(n, says, when));
            } else if self.eat_kw("judge") {
                let n = self.ident()?;
                let by = if self.eat_kw("by") {
                    Some(self.ident()?)
                } else {
                    None
                };
                if self.eat_kw("picks") {
                    let nth = match self.bump() {
                        Tok::Int(k) if k >= 1 => k as usize,
                        _ => {
                            return self
                                .err("`picks` is followed by the number of the candidate, from 1")
                        }
                    };
                    let why = if matches!(self.peek(), Tok::Str(_)) {
                        Some(plain(&self.raw_string()?))
                    } else {
                        None
                    };
                    t.steps.push(TestStep::Pick(n, by, nth, why));
                    continue;
                }
                self.expect_kw("returns")?;
                let v = match self.ident()?.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return self.err("a judge returns `true` or `false`"),
                };
                // `returns true unsure`: it says yes, and is not sure.
                let unsure = self.eat_kw("unsure");
                let why = if matches!(self.peek(), Tok::Str(_)) {
                    Some(plain(&self.raw_string()?))
                } else {
                    None
                };
                t.steps.push(TestStep::Judge(n, by, v, why, !unsure));
            } else if self.is_kw("trial") && matches!(self.peek_n(1), Tok::Ident(_)) {
                // `trial shorter_letters takes shorter`
                let at = self.line();
                self.bump();
                let name = self.ident()?;
                if !self.eat_kw("takes") {
                    return Err(format!(
                        "line {at}: a test says which agent a trial gives its run: `trial {name} takes <agent>`"
                    ));
                }
                let agent = self.ident()?;
                t.steps.push(TestStep::Trial(name, agent, at));
            } else if self.eat_kw("trusted") {
                let n = self.ident()?;
                let since =
                    if self.eat_kw("since") {
                        match self.bump() {
                            Tok::Int(k) if k >= 0 => k,
                            _ => return self.err(
                                "`since` is followed by how many runs have gone by without a judge",
                            ),
                        }
                    } else {
                        0
                    };
                t.steps.push(TestStep::Trusted(n, since));
            } else if self.eat_kw("task") {
                let n = self.ident()?;
                let when = if self.eat_kw("when") {
                    Some(self.expr()?)
                } else {
                    None
                };
                let mut attempts = vec![];
                loop {
                    let mut a = ScriptAttempt::default();
                    self.costs(&n, &mut a)?;
                    while self.eat_kw("calls") {
                        let tool = self.tool_alone()?;
                        a.calls.push((tool, self.named_args()?));
                    }
                    self.costs(&n, &mut a)?;
                    if self.eat_kw("takes") {
                        a.takes = match self.bump() {
                            Tok::Dur(d) if crate::expr::duration_ms(&d).is_some() => Some(d),
                            _ => {
                                return Err(format!(
                                    "line {l}: `takes` says how long the answer takes to come: `task {n} takes 20m returns ...`"
                                ))
                            }
                        };
                    }
                    self.costs(&n, &mut a)?;
                    if self.is_kw("so_far") {
                        let at = self.pos;
                        self.bump();
                        a.so_far = Some(self.expr()?);
                        // One that is neither stopped nor fails has written
                        // it all.
                        if a.takes.is_none() && !self.is_kw("fails") {
                            self.pos = at;
                            return self.stop(&format!(
                                "`so_far` says what the model had written when it was stopped, or failed: `task {n} takes 10m so_far \"Once upon a\" returns ...`, `task {n} so_far \"Once upon a\" fails \"529 overloaded\"`"
                            ));
                        }
                    }
                    if self.eat_kw("returns") {
                        a.returns = Some(self.expr()?);
                    } else if self.is_kw("fails") && a.costs.is_some() {
                        return self.stop("a model that did not answer is not paid: `costs` stands before what it answers, `returns ...`");
                    } else if self.eat_kw("fails") {
                        a.fails = Some(self.expr()?);
                    } else if self.is_kw("hands")
                        && matches!(self.peek_n(1), Tok::Ident(o) if o == "over")
                    {
                        self.bump();
                        self.bump();
                        self.expect_kw("to")?;
                        let to = self.ident()?;
                        a.hands = Some((to, self.expr()?));
                    } else if self.eat_kw("says") {
                        a.says = Some(self.expr()?);
                    }
                    let answers = a.ends();
                    attempts.push(a);
                    let more = self.eat_kw("then");
                    // `returns "a", "b"`, `returns "a" then "b"`.
                    let begins = matches!(self.peek(), Tok::Str(_) | Tok::Int(_) | Tok::Sym("["))
                        || matches!(self.peek(), Tok::Ident(k) if k.starts_with(char::is_uppercase));
                    if answers && (self.is_sym(",") || more && begins) {
                        return self.stop(&format!(
                            "what the next attempt hands in is said with its own `returns`: `task {n} returns \"a\" then returns \"b\"`"
                        ));
                    }
                    if !more {
                        break;
                    }
                }
                t.steps.push(TestStep::Task(n, attempts, when));
            } else if self.eat_kw("answer") {
                let n = self.ident()?;
                // `answer queued mail.send with approve`: the question of the
                // run a queued call to that tool was handed to.
                if n == "queued" && !self.is_kw("with") {
                    let tool = self.dotted()?;
                    self.expect_kw("with")?;
                    let choice = self.ident()?;
                    if choice != "approve" && choice != "reject" {
                        return Err(format!(
                            "line {l}: a queued call is answered `approve` or `reject`"
                        ));
                    }
                    // `with approve edits (body: "...")`: let through with
                    // these inputs changed.
                    let edits = if self.eat_kw("edits") {
                        if choice != "approve" {
                            return Err(format!(
                                "line {l}: `edits` goes with `approve`: a call refused is not made, so there is nothing to change in it"
                            ));
                        }
                        self.named_args()?
                    } else {
                        vec![]
                    };
                    t.steps.push(TestStep::AnswerQueued(tool, choice, edits, l));
                    continue;
                }
                // `answer ok when name == "bo" with approve`: of the times it
                // is asked, those where this holds.
                let when = if self.eat_kw("when") {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.expect_kw("with")?;
                if matches!(self.peek(), Tok::Str(_) | Tok::Int(_)) {
                    return self.stop(&format!(
                        "what is answered in words or with a value is `provide`: `answer {n} with provide ...`"
                    ));
                }
                let choice = self.ident()?;
                if when.is_some() && self.is_kw("always") {
                    return Err(format!(
                        "line {l}: `always` says what it holds for after it: `answer {n} with {choice} always when ...`"
                    ));
                }
                if self.eat_kw("always") {
                    if choice != "approve" && choice != "reject" {
                        return Err(format!(
                            "line {l}: `always` goes with `approve` or `reject`"
                        ));
                    }
                    // `always this run`: for the rest of it, and no other.
                    let this_run = self.eat_kw("this");
                    if this_run && !self.eat_kw("run") {
                        return Err(format!(
                            "line {l}: `answer {n} with {choice} always this run`: `this` is followed by `run`"
                        ));
                    }
                    let when = if self.eat_kw("when") {
                        Some(self.expr_src()?.1)
                    } else {
                        None
                    };
                    t.steps.push(TestStep::Always(n, choice, this_run, when, l));
                    continue;
                }
                // `with reject "too early"`: a no, and why. `with note
                // "..."`, `with pass "bo"`: what is said, and to whom.
                let words = matches!(self.peek(), Tok::Str(_));
                let value = match choice.as_str() {
                    // With nothing after it, the question's own `draft`.
                    "provide" if self.line() != l || self.is_kw("as") || self.is_sym("}") => None,
                    "provide" | "draft" => Some(self.expr()?),
                    "share" if !words => return self.stop(&format!(
                        "`answer {n} with share` is followed by a text: who helps, `with share \"cy\" as clerk who ana`"
                    )),
                    "pass" | "note" if !words => return self.stop(&format!(
                        "`answer {n} with {choice}` is followed by a text: {}",
                        match choice == "pass" {
                            true => "who it is passed on to, `with pass \"bo\" as clerk who ana`",
                            false =>
                                "what is noted, `with note \"asked the bank\" as clerk who ana`",
                        }
                    )),
                    "reject" | "pass" | "note" | "share" if words => Some(self.expr()?),
                    // `with critic "Too long?"`: the one who speaks next, where
                    // a person leads the talk, and what is wanted of them.
                    c if words && !["approve", "retry", "abort"].contains(&c) => {
                        Some(self.expr()?)
                    }
                    _ => None,
                };
                let by = self.by_whom(&choice)?;
                t.steps.push(TestStep::Answer(n, choice, value, when, by));
            } else if self.is_kw("rule")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "set" || w == "reset")
            {
                // `rule refunds set auto as owner when cents <= 5000`
                self.bump();
                let rule = self.ident()?;
                let level = if self.eat_kw("reset") {
                    None
                } else {
                    self.expect_kw("set")?;
                    Some(self.level()?.word())
                };
                // `for send_reply`, `for agent support and workflow main`.
                let mut scope = vec![];
                if self.eat_kw("for") {
                    loop {
                        if let Tok::Ident(w) = self.peek().clone() {
                            if matches!(w.as_str(), "tool" | "set" | "agent" | "workflow")
                                && matches!(self.peek_n(1), Tok::Ident(_))
                            {
                                self.bump();
                                scope.push(w);
                            }
                        }
                        let mut name = self.ident()?;
                        loop {
                            if self.eat_sym("::") {
                                name.push_str("::");
                            } else if self.eat_sym(".") {
                                name.push('.');
                            } else {
                                break;
                            }
                            name.push_str(&self.ident()?);
                        }
                        scope.push(name);
                        if !(self.eat_kw("and") || self.eat_sym(",")) {
                            break;
                        }
                    }
                }
                let role = if self.eat_kw("as") {
                    Some(self.ident()?)
                } else {
                    None
                };
                let when = if level.is_some() && self.eat_kw("when") {
                    Some(self.expr_src()?.1)
                } else {
                    None
                };
                t.steps.push(TestStep::RuleSet {
                    rule,
                    level,
                    role,
                    when,
                    scope,
                    line: l,
                });
            } else if self.is_kw("tenant") && matches!(self.peek_n(1), Tok::Ident(_)) {
                // `tenant acme`, `tenant acme = Shop { name: "Acme" }`
                self.bump();
                let id = self.ident()?;
                let value = if self.eat_sym("=") {
                    Some(self.expr()?)
                } else {
                    None
                };
                t.steps.push(TestStep::Tenant(id, value, l));
            } else if self.eat_kw("clock") {
                let at = self.string()?;
                if chrono::DateTime::parse_from_rfc3339(&at).is_err() {
                    return Err(format!(
                        "line {l}: `clock` takes a moment as `2026-03-02T10:00:00Z`"
                    ));
                }
                t.steps.push(TestStep::Clock(at, l));
            } else if self.eat_kw("later") {
                match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some() => {
                        t.steps.push(TestStep::Later(d))
                    }
                    _ => return Err(format!("line {l}: `later` takes a duration: 30m, 49h, 2d")),
                }
            } else if self.is_kw("events")
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "fails" || w == "sends")
            {
                self.bump();
                let block = self.ident()?;
                let mut says = vec![];
                loop {
                    says.push(match self.eat_kw("sends") {
                        true => None,
                        false if self.eat_kw("fails") => Some(self.expr()?),
                        false => {
                            return self.err(
                                "an `events` block of a test `sends` or `fails`: `events shop fails \"503\" then sends`",
                            )
                        }
                    });
                    if !self.eat_kw("then") {
                        break;
                    }
                }
                t.steps.push(TestStep::Sends(block, says, l));
            } else if (self.is_kw("webhook") && matches!(self.peek_n(1), Tok::Str(_)))
                || (self.is_kw("events") && matches!(self.peek_n(2), Tok::Str(_)))
            {
                let call = self.hook_call(l)?;
                t.steps.push(TestStep::Webhook(call));
            } else if self.is_kw("signal") && matches!(self.peek_n(1), Tok::Ident(_)) {
                let said = self.signal_said(l)?;
                t.steps.push(TestStep::Signal(said));
            } else if matches!(self.peek(), Tok::Ident(w) if crate::people::ON_ITEM.contains(&w.as_str()))
                && matches!(self.peek_n(1), Tok::Ident(w) if w != "as")
            {
                t.steps.push(self.item_hand(l)?);
            } else if (self.is_kw("away") || self.is_kw("back"))
                && matches!(self.peek_n(1), Tok::Ident(_) | Tok::Str(_))
            {
                t.steps.push(self.away_line(l)?);
            } else if self.is_kw("connect")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "for")
            {
                self.bump();
                let set = self.ident()?;
                self.bump();
                t.steps.push(TestStep::Signs(Box::new(SignsLine {
                    set,
                    who: Some(self.person()?),
                    is: true,
                    line: l,
                })));
            } else if self.is_kw("cancel") && matches!(self.peek_n(1), Tok::Ident(w) if w == "as") {
                self.bump();
                self.bump();
                let role = self.ident()?;
                let why = match self.peek() {
                    Tok::Str(_) => self.string()?,
                    _ => String::new(),
                };
                t.steps.push(TestStep::Cancel(role, why));
            } else if self.eat_kw("expect") {
                if let (Tok::Ident(no), Tok::Ident(what)) = (self.peek(), self.peek_n(1)) {
                    let seen = [
                        "said", "notified", "emitted", "begun", "called", "event", "asked", "told",
                    ];
                    if ["no", "not", "never"].contains(&no.as_str())
                        && seen.contains(&what.as_str())
                    {
                        let why =
                            format!("what did not happen is said with a `!`: `expect !{what} ...`");
                        return self.stop(&why);
                    }
                }
                // `expect refused.items.len == 1`: a queue, or a value, of
                // that name.
                let read = matches!(
                    self.peek_n(1),
                    Tok::Sym("." | "?" | "?." | "??" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "[")
                );
                let e = if !read
                    && (self.is_kw("done")
                        || self.is_kw("failed")
                        || self.is_kw("waiting")
                        || (self.is_kw("cancelled") && !self.names_one_after(0))
                        || self.is_kw("refused"))
                {
                    let state = self.ident()?;
                    match self.peek() {
                        Tok::Str(_) if matches!(state.as_str(), "failed" | "refused") => {
                            Expectation::EndedFor(state, self.string()?)
                        }
                        _ => Expectation::Outcome(state),
                    }
                } else if self.eat_kw("called") {
                    let one = self.seen()?;
                    if let (Tok::Int(n), true) = (
                        self.peek().clone(),
                        self.is_kw_at(1, "times") || self.is_kw_at(1, "time"),
                    ) {
                        self.bump();
                        self.bump();
                        match usize::try_from(n) {
                            Ok(0) => Expectation::NotCalled(one),
                            Ok(n) => Expectation::CalledTimes(one, n),
                            Err(_) => return self.err("a call is counted from 0"),
                        }
                    } else {
                        let mut all = vec![one];
                        while self.eat_kw("then") {
                            all.push(self.seen()?);
                        }
                        Expectation::Called(all)
                    }
                } else if let Some(e) = self.counted()? {
                    e
                } else if self.is_sym("!")
                    && self.is_kw_at(1, "called")
                    && matches!(self.peek_n(2), Tok::Ident(_))
                {
                    self.bump();
                    self.bump();
                    Expectation::NotCalled(self.seen()?)
                } else if self.is_kw("rule") && matches!(self.peek_n(1), Tok::Ident(_)) {
                    self.bump();
                    let name = self.ident()?;
                    Expectation::Rule(name, self.level()?.word())
                } else if self.is_kw("db") && matches!(self.peek_n(1), Tok::Ident(_)) {
                    self.bump();
                    let db = self.ident()?;
                    if !matches!(self.peek(), Tok::Str(_)) {
                        return self.stop(&format!(
                            "what a database holds after the run is a query and its rows: `expect db {db} \"select state from orders\" == [{{ state: \"paid\" }}]`"
                        ));
                    }
                    let sql = self.string()?;
                    if !self.eat_sym("==") {
                        return self.stop(&format!(
                            "the rows of a query are said whole, in their order: `expect db {db} \"...\" == [{{ state: \"paid\" }}]`, or `== []` for none"
                        ));
                    }
                    let (are, src) = self.expr_src()?;
                    Expectation::Rows { db, sql, are, src }
                } else if self.is_kw("snapshot")
                    && (matches!(self.peek_n(1), Tok::Str(_) | Tok::Sym("}") | Tok::Eof)
                        || self.is_kw_at(1, "of")
                        || self.toks[(self.pos + 1).min(self.toks.len() - 1)].line
                            != self.toks[self.pos].line)
                {
                    self.bump();
                    let name = match self.peek() {
                        Tok::Str(_) => Some(self.string()?),
                        _ => None,
                    };
                    let (of, src) = if self.eat_kw("of") {
                        self.expr_src()?
                    } else {
                        (Expr::Var("result".into()), "result".to_string())
                    };
                    Expectation::Snapshot { name, of, src }
                } else {
                    // `expect completed`, `expect began triage`.
                    let next = self.peek_n(1).clone();
                    if let Tok::Ident(w) = self.peek().clone() {
                        let ends = !matches!(&next, Tok::Sym(s) if *s != "}");
                        let well = [
                            "completed",
                            "complete",
                            "success",
                            "succeeded",
                            "finished",
                            "ended",
                            "passed",
                        ];
                        if ends && well.contains(&w.as_str()) {
                            return self.stop(&format!(
                                "a run that ended well is `expect done`, not `{w}`; the others are `expect failed \"...\"`, `expect waiting`, `expect cancelled` and `expect refused`"
                            ));
                        }
                        if let (Tok::Ident(n), "began" | "started" | "spawned") =
                            (&next, w.as_str())
                        {
                            return self
                                .stop(&format!("a workflow that was begun is `expect begun {n}`"));
                        }
                    }
                    let (e, src) = self.expr_src()?;
                    // `expect result[1] == "x"`, `expect a and b`.
                    if let Some(meant) = self.after_value() {
                        return self.err(meant);
                    }
                    Expectation::Expr(e, src)
                };
                t.steps.push(TestStep::Expect(e, l));
            } else if self.is_kw("when") {
                return self.err(
                    "a test's `when` stands before the answer it is for: `task look when part == \"one\" returns \"good\"`, `tool take when n == 1 returns \"ok\"`",
                );
            } else {
                return self.err(
                    "a test takes `run`, `fork`, `given`, `tool`, `task`, `judge`, `trusted`, `answer`, `later`, `clock`, `tenant`, `signal`, `webhook`, `cancel as`, `away`, `back`, `connect`, `rule` and `expect`, and what a person does with an item of a queue: `take`, `begin`, `pass`, `share`, `draft`, `suspend`, `resume`, `release`, `note` and `close`",
                );
            }
        }
        self.expect_sym("}")?;
        if t.workflow.is_empty() {
            return Err(format!(
                "line {line}: this test has no `run workflow(...) as role`"
            ));
        }
        before.push(t);
        let mut t = before.remove(0);
        t.then = before;
        Ok(t)
    }

    /// `eval "name" { ... }`, or `eval "name" = desk(care)`: an eval made
    /// of a template.
    fn eval_decl(&mut self) -> PResult<EvalDecl> {
        let line = self.line();
        self.bump();
        let name = self.string()?;
        if self.eat_sym("=") {
            let template = self.ident()?;
            let (args, names) = if self.is_sym("(") {
                self.given(&template)?
            } else {
                (vec![], vec![])
            };
            return Ok(EvalDecl {
                name,
                made_of: Some(EvalUse {
                    template,
                    args,
                    names,
                }),
                ..self.eval_body(line, &[], false)?
            });
        }
        let mut ev = self.eval_body(line, &[], true)?;
        ev.name = name;
        Ok(ev)
    }

    /// `trial shorter_letters { agent: writer  tries: shorter 20%  by: customer }`
    fn trial_decl(&mut self) -> PResult<Trial> {
        let line = self.line();
        self.bump();
        let mut t = Trial {
            name: self.ident()?,
            agent: String::new(),
            tries: vec![],
            by: None,
            by_src: None,
            line,
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let l = self.line();
            if self.setting("agent")? {
                if !t.agent.is_empty() {
                    return Err(format!("line {l}: trial `{}` is of one agent", t.name));
                }
                t.agent = self.ident()?;
            } else if self.setting("tries")? {
                loop {
                    let agent = self.ident()?;
                    let share = match self.bump() {
                        Tok::Int(n) => Some(n as f64),
                        Tok::Dec(d) => d.parse::<f64>().ok(),
                        _ => None,
                    };
                    match (share, self.eat_sym("%")) {
                        (Some(n), true) if n > 0.0 && n < 100.0 => t.tries.push((agent, n)),
                        _ => {
                            return Err(format!(
                                "line {l}: `tries` says the share of the runs that have the other agent, above 0% and under 100%: `tries: {agent} 20%`"
                            ))
                        }
                    }
                    if !(self.is_sym(",")
                        && matches!(self.peek_n(1), Tok::Ident(_))
                        && matches!(self.peek_n(2), Tok::Int(_) | Tok::Dec(_)))
                    {
                        break;
                    }
                    self.bump();
                }
            } else if self.setting("by")? {
                if t.by.is_some() {
                    return Err(format!("line {l}: trial `{}` has two `by`", t.name));
                }
                let (by, src) = self.expr_src()?;
                (t.by, t.by_src) = (Some(by), Some(src));
            } else {
                return self.err(
                    "a `trial` takes `agent: <the agent of today>`, `tries: <another> 20%` and `by: <an input of the run>`",
                );
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if t.agent.is_empty() || t.tries.is_empty() {
            return Err(format!(
                "line {line}: trial `{}` says no {}: `trial {} {{ agent: writer  tries: shorter 20% }}`",
                t.name,
                if t.agent.is_empty() { "`agent`, the one whose place another takes" } else { "`tries`, the agent tried and its share" },
                t.name
            ));
        }
        Ok(t)
    }

    /// `eval live "tone" sample 10% { workflow support  judge referee
    /// score "polite": "The reply is polite" at least 90% }`: a share of the
    /// finished runs, read by a judge.
    fn live_eval(&mut self) -> PResult<LiveEval> {
        let line = self.line();
        self.bump();
        self.bump();
        let name = self.string()?;
        if !self.eat_kw("sample") {
            return Err(format!(
                "line {line}: `eval live` says what share of the runs it reads: `eval live \"{name}\" sample 10% {{ ... }}`"
            ));
        }
        let share = |p: &mut Self, l: usize, what: &str| -> PResult<f64> {
            let n = match p.bump() {
                Tok::Int(n) => Some(n as f64),
                Tok::Dec(d) => d.parse::<f64>().ok(),
                _ => None,
            };
            match (n, p.eat_sym("%")) {
                (Some(n), true) => Ok(n),
                _ => Err(format!("line {l}: `{what}` takes a share: `{what} 10%`")),
            }
        };
        let sample = share(self, line, "sample")?;
        if !(sample > 0.0 && sample <= 100.0) {
            return Err(format!(
                "line {line}: `sample` is a share above 0% and up to 100%"
            ));
        }
        let mut ev = LiveEval {
            name,
            workflow: String::new(),
            sample,
            judge: String::new(),
            criteria: vec![],
            line,
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let l = self.line();
            if self.eat_kw("workflow") {
                ev.workflow = self.ident()?;
            } else if self.eat_kw("judge") {
                self.eat_sym(":");
                ev.judge = self.ident()?;
            } else if self.eat_kw("score") {
                let name = self.string()?;
                self.expect_sym(":")?;
                let criterion = self.string()?;
                let at_least = if self.is_kw("at")
                    && matches!(self.peek_n(1), Tok::Ident(w) if w == "least")
                {
                    self.bump();
                    self.bump();
                    let n = share(self, l, "at least")?;
                    if !(0.0..=100.0).contains(&n) {
                        return Err(format!("line {l}: `at least` takes a share up to 100%"));
                    }
                    Some(n)
                } else {
                    None
                };
                ev.criteria.push(LiveScore {
                    name,
                    criterion,
                    at_least,
                });
            } else {
                return self.err("an `eval live` takes `workflow`, `judge` and `score`");
            }
        }
        self.expect_sym("}")?;
        if ev.judge.is_empty() {
            return Err(format!(
                "line {line}: this `eval live` has no `judge`: the agent that reads the runs"
            ));
        }
        if ev.criteria.is_empty() {
            return Err(format!(
                "line {line}: this `eval live` scores nothing: `score \"name\": \"what the judge says yes to\"`"
            ));
        }
        Ok(ev)
    }

    /// `eval desk(brain: Agent, emails: Text = "evals/threads.json") { ... }`:
    /// an eval written once, with inputs.
    fn eval_template(&mut self) -> PResult<EvalTemplate> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        let mut params = vec![];
        if self.eat_sym("(") {
            params = self.params()?;
        }
        if let Some(p) = params
            .iter()
            .find(|p| p.name == "case" || p.name == "result")
        {
            return Err(format!(
                "line {line}: eval `{name}`: `{}` is what an eval reads on its own, and cannot be the name of an input",
                p.name
            ));
        }
        let body = self.eval_body(line, &params, true)?;
        Ok(EvalTemplate {
            name,
            params,
            body,
            line,
        })
    }

    /// What is between the braces of an eval, or of a template.
    /// `inputs` are those a template takes; `whole` says the eval is written
    /// out, and must hold everything an eval needs.
    fn eval_body(&mut self, line: usize, inputs: &[Param], whole: bool) -> PResult<EvalDecl> {
        let mut ev = EvalDecl {
            name: String::new(),
            workflow: String::new(),
            args: vec![],
            against: None,
            role: String::new(),
            cases: EvalCases::List(Expr::List(vec![])),
            times: 1,
            answers: vec![],
            measures: vec![],
            scores: vec![],
            made_of: None,
            cases_input: None,
            times_input: None,
            line,
        };
        if !whole {
            return Ok(ev);
        }
        self.expect_sym("{")?;
        let input = |s: &Self| match s.peek() {
            Tok::Ident(n) if inputs.iter().any(|p| &p.name == n) => Some(n.clone()),
            _ => None,
        };
        let mut has_cases = false;
        while !self.is_sym("}") {
            let l = self.line();
            if self.eat_kw("run") {
                let workflow = self.ident()?;
                let args = self.named_args()?;
                let role = match self.eat_kw("as") {
                    true => Some(self.ident()?),
                    false => None,
                };
                // `run closeness(answer: result) -> close`: said of each run.
                if self.eat_sym("->") {
                    ev.measures.push(Measure {
                        name: self.ident()?,
                        workflow,
                        args,
                        role,
                        line: l,
                    });
                    continue;
                }
                if !ev.workflow.is_empty() {
                    return Err(format!(
                        "line {l}: an eval plays one workflow, `{}`: one that says something of each run gives it a name, `run {workflow}(...) -> said`, which the scores read",
                        ev.workflow
                    ));
                }
                (ev.workflow, ev.args) = (workflow, args);
                ev.role = role.unwrap_or_default();
            } else if self.eat_kw("against") {
                // `against brain: [care, qwen35]`: the input `brain` takes
                // each agent in turn.
                if ev.against.is_some() {
                    return Err(format!("line {l}: an eval says `against` once"));
                }
                let input = self.ident()?;
                self.expect_sym(":")?;
                let agents = self.ident_list()?;
                ev.against = Some(Against { input, agents });
            } else if self.eat_kw("cases") {
                has_cases = true;
                ev.cases = if self.eat_kw("from") {
                    match input(self) {
                        Some(n) => {
                            self.bump();
                            ev.cases_input = Some(n);
                            EvalCases::File(String::new())
                        }
                        // `cases from run labelled(kind: "refund")`: a
                        // workflow of the program gives them.
                        None if self.eat_kw("run") => {
                            let workflow = self.ident()?;
                            let args = self.named_args()?;
                            let role = match self.eat_kw("as") {
                                true => Some(self.ident()?),
                                false => None,
                            };
                            EvalCases::Run(Measure {
                                name: "cases".into(),
                                workflow,
                                args,
                                role,
                                line: l,
                            })
                        }
                        None => {
                            let at = self.string()?;
                            if at.contains("://") {
                                return Err(format!(
                                    "line {l}: `cases from` names a file of the program, or a workflow of it that asks a service: `cases from \"evals/cases.json\"`, `cases from run labelled()`, and not an address (`{at}`)"
                                ));
                            }
                            EvalCases::File(at)
                        }
                    }
                } else {
                    EvalCases::List(self.expr()?)
                };
            } else if self.eat_kw("times") {
                if let Some(n) = input(self) {
                    self.bump();
                    ev.times_input = Some(n);
                    continue;
                }
                ev.times = match self.bump() {
                    Tok::Int(n) if (1..=10_000).contains(&n) => n as u32,
                    _ => return Err(format!("line {l}: `times` takes a whole number, 1 or more")),
                };
            } else if self.eat_kw("answer") {
                let n = self.ident()?;
                self.expect_kw("with")?;
                let on = self.line();
                let choice = self.ident()?;
                let value = if choice == "provide" && self.line() == on && !self.is_sym("}") {
                    Some(self.expr()?)
                } else {
                    None
                };
                ev.answers.push((n, choice, value));
            } else if self.eat_kw("score") {
                let name = self.string()?;
                self.expect_sym(":")?;
                let (cond, src) = self.expr_src()?;
                let side = |s: &Self| match s.peek_n(1) {
                    Tok::Ident(w) if s.is_kw("at") && w == "least" => Some(false),
                    Tok::Ident(w) if s.is_kw("at") && w == "most" => Some(true),
                    _ => None,
                };
                let mut bar = None;
                if let Some(most) = side(self) {
                    self.bump();
                    self.bump();
                    let less = self.eat_sym("-");
                    let n = match self.bump() {
                        Tok::Int(n) => Some(n as f64),
                        Tok::Dec(d) => d.parse::<f64>().ok(),
                        _ => None,
                    };
                    let n = n.map(|n| if less { -n } else { n });
                    let share = self.eat_sym("%");
                    bar = match n {
                        Some(n) if !share || (0.0..=100.0).contains(&n) => {
                            Some(Bar { most, share, n })
                        }
                        _ => {
                            let side = if most { "most" } else { "least" };
                            return Err(format!(
                                "line {l}: `at {side}` takes the share of the runs a score holds on, `at {side} 90%`, or what one that is a number comes to on average, `at {side} 0.8`"
                            ));
                        }
                    };
                }
                let because = match self.eat_kw("because") {
                    true => Some(self.expr()?),
                    false => None,
                };
                ev.scores.push(Score {
                    name,
                    cond,
                    src,
                    bar,
                    because,
                    line: l,
                });
            } else {
                return self
                    .err("an eval takes `run`, `against`, `cases`, `times`, `answer` and `score`");
            }
        }
        self.expect_sym("}")?;
        if ev.workflow.is_empty() {
            return Err(format!(
                "line {line}: this eval has no `run workflow(...) as role`"
            ));
        }
        if !has_cases {
            return Err(format!(
                "line {line}: this eval has no `cases`: `cases from \"evals/cases.json\"` or `cases [ ... ]`"
            ));
        }
        if ev.scores.is_empty() {
            return Err(format!(
                "line {line}: this eval scores nothing: `score \"name\": result... == case...`"
            ));
        }
        Ok(ev)
    }

    /// `{ quota: Int, region }`: what a run is given from outside, each with
    /// its type or without.
    fn context_block(&mut self, f: &mut File) -> PResult<()> {
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let line = self.line();
            let name = self.ident()?;
            if self.eat_sym(":") {
                let ty = self.ty()?;
                f.context_types.push((name.clone(), ty, line));
            }
            f.context.push(name);
            if !self.eat_sym(",") && !self.is_sym("}") && self.line() == line {
                return Err(format!(
                    "line {line}: names stand apart by a comma or a new line: `use context {{ quota: Int, region: Text }}`"
                ));
            }
        }
        self.expect_sym("}")
    }

    fn ident_block(&mut self) -> PResult<Vec<String>> {
        self.expect_sym("{")?;
        self.idents_to("}")
    }

    fn ident_list(&mut self) -> PResult<Vec<String>> {
        self.expect_sym("[")?;
        self.idents_to("]")
    }

    /// Names up to there, each apart from the next: a comma, or a new line.
    fn idents_to(&mut self, end: &str) -> PResult<Vec<String>> {
        let mut v = vec![];
        while !self.is_sym(end) {
            let line = self.toks[self.pos].line;
            v.push(self.ident()?);
            if self.eat_sym(",") || self.is_sym(end) {
                continue;
            }
            if self.toks[self.pos].line == line && matches!(self.peek(), Tok::Ident(_)) {
                let last = v.last().map_or("", String::as_str);
                if self.is_kw("per") && self.is_kw_at(1, "tenant") {
                    return Err(format!(
                        "line {line}: `{last} per tenant` cannot stand in this list: it names what is the same for every tenant. A tenant's own key is sent to a service, with `key: {last} per tenant` in an `api` or in the `tools` of an MCP server"
                    ));
                }
                return self.stop(&format!(
                    "expected `,` or `{end}` after `{last}`: names stand apart by a comma"
                ));
            }
        }
        self.expect_sym(end)?;
        Ok(v)
    }

    /// A tool where it is named without its set: in a task, and in a test.
    fn tool_alone(&mut self) -> PResult<String> {
        let name = self.ident()?;
        match (self.peek(), self.peek_n(1)) {
            (Tok::Sym("."), Tok::Ident(tool)) => {
                let tool = tool.clone();
                self.err(&format!(
                    "`{name}.{tool}`: a tool is named alone here, `{tool}` (a policy and a rule name it with its set)"
                ))
            }
            _ => Ok(name),
        }
    }

    /// Whether a role of the program is named here, and no agent.
    fn is_role(&self) -> bool {
        let Tok::Ident(n) = self.peek() else {
            return false;
        };
        let all = self.all_tokens();
        let role = ELSEWHERE.with(|e| e.borrow().roles.contains(n)) || roles_of(all).contains(n);
        role && !toks_named(all, "agent").contains(n)
    }

    /// `handoffs: [billing, tech] up to 4`, `speakers: [critic, manager] up
    /// to 10 led by owner timeout 1d`: whom a task may go to while it is done.
    fn hands(&mut self) -> PResult<Hands> {
        let line = self.line();
        let word = self.ident()?;
        self.expect_sym(":")?;
        if !self.is_sym("[") {
            return self.stop(&format!(
                "`{word}` is a list of agents: `{word}: [billing, tech] up to 4`"
            ));
        }
        self.expect_sym("[")?;
        let led = word == "speakers";
        let (mut to, mut people) = (vec![], vec![]);
        let mut links: Vec<Link> = vec![];
        let mut arrows = false;
        while !self.is_sym("]") {
            match self.is_role() {
                true if !led => return self.stop(
                    "`handoffs` goes from agent to agent, and this is a role: a person says their words in a task with `speakers: [...]`, and is given the whole of the work by a step of its own, `ask`",
                ),
                true => people.push(self.asked_role()?),
                false => {
                    let one = self.agent_ref()?;
                    if self.is_sym("->") {
                        if led {
                            return self.stop("in a talk only the one who leads gives the floor, to any of the `speakers`: name them alone, `speakers: [critic, writer]`. Who may hand the task to whom is said among `handoffs`");
                        }
                        arrows = true;
                        self.link(one, &mut to, &mut links)?;
                    } else {
                        let at = to.len();
                        links.push(Link { from: None, to: at });
                        to.push(one);
                    }
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        if !arrows {
            links.clear();
        }
        let mut most = crate::desks::MOST;
        if self.is_kw("max") || self.is_kw("at") {
            return self.stop(&format!(
                "how often the task changes hands is said with `up to`: `{word}: [...] up to 4`"
            ));
        }
        if self.eat_kw("up") {
            self.expect_kw("to")?;
            most = match self.bump() {
                Tok::Int(n) if (1..=100).contains(&n) => n as u32,
                _ => {
                    return Err(format!(
                        "line {line}: `{word}: [...] up to 4` says how many times the task changes hands at most, from 1 to 100"
                    ))
                }
            };
        }
        let (mut leader, mut timeout) = (None, None);
        loop {
            if leader.is_none() && self.is_kw("led") {
                self.bump();
                self.expect_kw("by")?;
                if !led {
                    return self.err("nobody leads a task that goes from hand to hand (`handoffs`): `led by` is said of a talk, `speakers: [critic, writer] up to 10 led by manager`");
                }
                if !self.is_role() {
                    return self.stop("`led by` names a role of the program (`use roles { manager }`), whose people say who speaks next. An agent leads as the one that does the task: `by: editor`");
                }
                leader = Some(self.asked_role()?);
            } else if timeout.is_none()
                && self.is_kw("timeout")
                && matches!(self.peek_n(1), Tok::Dur(_))
            {
                self.bump();
                timeout = Some(self.duration("timeout")?);
                if self.is_kw("then") {
                    return self.stop("nothing is said after the `timeout` of a talk: where a person has not answered by then, it goes on without them");
                }
            } else {
                break;
            }
        }
        Ok(Hands {
            to,
            links,
            people,
            leader,
            timeout,
            most,
            led,
            line,
            floor: Default::default(),
        })
    }

    /// `triage -> billing`, `triage -> [billing, tech]` among `handoffs`: who
    /// may hand the task to whom.
    fn link(
        &mut self,
        from: AgentRef,
        to: &mut Vec<AgentRef>,
        links: &mut Vec<Link>,
    ) -> PResult<()> {
        let by = from.spelled();
        if !from.args.is_empty() {
            return self.stop(&format!(
                "what `{by}` is given is said where the task comes to it, `... -> {by}(...)`, or in `by:`; before an arrow it is named alone: `{by} -> ...`"
            ));
        }
        self.expect_sym("->")?;
        let several = self.eat_sym("[");
        loop {
            if several && self.eat_sym("]") {
                break;
            }
            if self.is_role() {
                return self.stop(
                    "`handoffs` goes from agent to agent, and this is a role: a person is given the whole of the work by a step of its own, `ask`",
                );
            }
            let one = self.agent_ref()?;
            if self.is_sym("->") {
                return self.stop(&format!(
                    "one arrow says who may hand the task to whom: `{by} -> {0}, {0} -> ...`",
                    one.spelled()
                ));
            }
            let known = to.iter().position(|r| r.spelled() == one.spelled());
            if known.is_some() && !one.args.is_empty() {
                return self.stop(&format!(
                    "what `{0}` is given is said once, where `{0}` is first named among these `handoffs`",
                    one.spelled()
                ));
            }
            links.push(Link {
                from: Some(from.clone()),
                to: known.unwrap_or(to.len()),
            });
            if known.is_none() {
                to.push(one);
            }
            if !several {
                break;
            }
            self.eat_sym(",");
        }
        Ok(())
    }

    /// `questions: reply`, `questions: reply(order: o)`: who answers what a
    /// `remote` agent asks while it is at the task.
    fn questions(&mut self, t: &mut Task) -> PResult<()> {
        let line = self.line();
        if t.questions.is_some() {
            return self.err("a task says `questions:` once");
        }
        if !matches!(self.peek(), Tok::Ident(_)) {
            return self.stop("`questions: reply` names the workflow of the program that is given what the agent asks, a `Text`, and returns the answer: `workflow reply(question: Text) -> Text { ... }`");
        }
        let name = self.tool_alone()?;
        if self.is_sym("(") {
            t.fixed.push(Fixed {
                tool: name.clone(),
                args: self.named_args()?,
                line,
            });
        }
        t.tools.push(name.clone());
        t.questions = Some(name);
        Ok(())
    }

    /// `[search, refund(customer: order.customer)]`: the tools of a task,
    /// some with inputs the program gives them itself.
    #[allow(clippy::type_complexity)]
    fn offered_list(&mut self) -> PResult<(Vec<String>, Vec<Fixed>, Vec<Sometimes>)> {
        self.expect_sym("[")?;
        let (mut tools, mut fixed, mut sometimes) = (vec![], vec![], vec![]);
        while !self.is_sym("]") {
            let line = self.line();
            // `notion.*`: every tool of the set.
            let every = matches!(self.peek(), Tok::Ident(_))
                && matches!(self.peek_n(1), Tok::Sym("."))
                && matches!(self.peek_n(2), Tok::Sym("*"));
            let tool = match every {
                true => {
                    let set = self.ident()?;
                    self.bump();
                    self.bump();
                    format!("{set}.{EVERY}")
                }
                false => self.tool_alone()?,
            };
            if every && self.is_sym("(") {
                return Err(format!(
                    "line {line}: `{tool}` is every tool of the set, and they do not take the same inputs: name the one that is given some, beside it"
                ));
            }
            if self.is_sym("(") {
                let args = self.named_args()?;
                if args.is_empty() {
                    return Err(format!(
                        "line {line}: `{tool}()` gives the tool nothing: name it alone, `{tool}`, or give it an input, `{tool}(name: value)`"
                    ));
                }
                fixed.push(Fixed {
                    tool: tool.clone(),
                    args,
                    line,
                });
            }
            if self.eat_kw("when") {
                sometimes.push(Sometimes {
                    name: tool.clone(),
                    when: Some(self.expr_src()?),
                    line,
                });
            }
            tools.push(tool);
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        Ok((tools, fixed, sometimes))
    }

    /// `[Handoff, "refunds" when desk == "refunds"]`: the forms of a result
    /// left out, each always or under a condition.
    fn left_out(&mut self) -> PResult<Vec<Sometimes>> {
        self.expect_sym("[")?;
        let mut out = vec![];
        while !self.is_sym("]") {
            let line = self.line();
            let name = match self.peek() {
                Tok::Str(_) => self.string()?,
                _ => self.ident()?,
            };
            let when = match self.eat_kw("when") {
                true => Some(self.expr_src()?),
                false => None,
            };
            out.push(Sometimes { name, when, line });
            self.eat_sym(",");
        }
        if out.is_empty() {
            return self.err("`without: []` leaves nothing out: name a shape or a choice of the result, or take the line away");
        }
        self.expect_sym("]")?;
        Ok(out)
    }

    fn type_decl(&mut self) -> PResult<TypeDecl> {
        let line = self.line();
        self.expect_kw("type")?;
        let name = self.ident()?;
        let generics = self.generics(false)?;
        let params: Vec<String> = generics.into_iter().map(|g| g.name).collect();
        // `type Kind = "bug" | "question"`: one of a few texts.
        if self.eat_sym("=") {
            if !params.is_empty() {
                return Err(format!(
                    "line {line}: `{name}` is one of a few texts: it takes no type"
                ));
            }
            match self.peek().clone() {
                Tok::Sym("{") => {
                    return self.stop(&format!(
                        "a record is written with no `=`: `type {name} {{ ... }}`"
                    ))
                }
                Tok::Ident(t) if t == "Text" && matches!(self.peek_n(1), Tok::Sym("|")) => {
                    return self.stop(&format!(
                        "the words come first, and `Text` after them for any other: `type {name} = \"a\" | \"b\" | Text`"
                    ))
                }
                Tok::Ident(other) if matches!(self.peek_n(1), Tok::Sym("|" | "(")) => {
                    return self.stop(&format!(
                        "one of several shapes is an `enum`: `enum {name} {{ {other}(...)  ... }}`, and one of a few texts has them in quotes, `type {name} = \"a\" | \"b\"`"
                    ))
                }
                Tok::Ident(other) => {
                    let from = self.pos;
                    let is = self.ty()?;
                    if !self.is_sym("{") {
                        self.pos = from;
                        return self.stop(&format!(
                            "a type has no second name: write `{other}` where `{name}` is meant. One that is held to more says to what, `type {name} = {} {{ require ... else \"...\" }}`, and one of a few texts has them in quotes, `type {name} = \"a\" | \"b\"`",
                            crate::expr::type_name(&is)
                        ));
                    }
                    return self.narrowed(name, is, line);
                }
                Tok::Sym("(") => {
                    let is = self.ty()?;
                    return self.narrowed(name, is, line);
                }
                _ => {}
            }
            let mut choices = vec![self.string()?];
            let mut open = false;
            while !open && self.eat_sym("|") {
                match self.peek() {
                    Tok::Ident(t) if t == "Text" => {
                        self.bump();
                        open = true;
                    }
                    Tok::Str(_) => choices.push(self.string()?),
                    _ => return self.stop("after `|` stands another of the words, in quotes, or `Text` where any other may come"),
                }
            }
            if open && self.is_sym("|") {
                return self.stop("`Text` is any other word: it comes last");
            }
            if open && self.is_sym("{") {
                let mut t = self.narrowed(name, Type::Text, line)?;
                t.held.known = choices;
                return Ok(t);
            }
            let (held, choices) = match open {
                true => {
                    let held = Held {
                        is: Some(Type::Text),
                        known: choices,
                        ..Default::default()
                    };
                    (held, vec![])
                }
                false => (Held::default(), choices),
            };
            return Ok(TypeDecl {
                held,
                guards: vec![],
                from: None,
                name,
                params: vec![],
                origin: None,
                fields: vec![],
                docs: vec![],
                untrusted: vec![],
                labels: vec![],
                choices,
                variants: vec![],
                line,
            });
        }
        // `type Pet from "schemas/pet.json"`: written out by the program's
        // folder, which has the file.
        let a_document = match self.peek_n(1) {
            Tok::Str(_) => true,
            Tok::Ident(v) => crate::ast::is_variable(v),
            _ => false,
        };
        if self.is_kw("from") && a_document {
            self.bump();
            let from = self.document()?;
            if self.is_kw("with") && self.is_kw_at(1, "defaults") {
                self.bump();
                self.bump();
            }
            if !params.is_empty() {
                return Err(format!(
                    "line {line}: `{name}` is read from {from:?}: it takes no type"
                ));
            }
            return Ok(TypeDecl {
                held: Default::default(),
                guards: vec![],
                from: Some(from),
                name,
                params: vec![],
                origin: None,
                fields: vec![],
                docs: vec![],
                untrusted: vec![],
                labels: vec![],
                choices: vec![],
                variants: vec![],
                line,
            });
        }
        self.expect_sym("{")?;
        self.type_params = params.clone();
        let mut fields = vec![];
        let mut guards = vec![];
        let mut held = Held::default();
        let mut untrusted = vec![];
        let mut said_labels: Vec<(String, Labels)> = vec![];
        let mut docs: Vec<(String, String)> = vec![];
        while !self.is_sym("}") {
            let mut said = self.docs_before();
            // A field may have that name: `require: Bool`.
            if self.is_kw("require") && !matches!(self.peek_n(1), Tok::Sym(":")) {
                if !params.is_empty() {
                    return self.stop(&format!("`{name}` takes types: what a value of it must hold to is said of a type that takes none"));
                }
                guards.push(self.guard("a value", "an age is no less than zero")?);
                self.eat_sym(",");
                continue;
            }
            let f = self.field_name()?;
            self.expect_sym(":")?;
            fields.push((f.clone(), self.ty()?));
            if let (true, Tok::Str(name)) = (self.is_kw("as"), self.peek_n(1).clone()) {
                return self.stop(&format!(
                    "a field has one name, the one it is sent under, in quotes where it is none of the language's: `\"{name}\": {}`, read as `x.\"{name}\"`",
                    crate::expr::type_name(&fields[fields.len() - 1].1)
                ));
            }
            let (marked, labels) = self.eat_marks()?;
            if self.eat_sym("=") {
                held.defaults.push((f.clone(), self.expr()?));
                let mark = self.is_kw("untrusted") || self.is_kw("pii") || self.is_kw("secret");
                if mark && !matches!(self.peek_n(1), Tok::Sym(":")) {
                    return self.stop(&format!(
                        "what is said of `{f}` stands before its default: `{f}: {} untrusted = ...`",
                        crate::expr::type_name(&fields[fields.len() - 1].1)
                    ));
                }
            }
            if marked {
                untrusted.push(f.clone());
            }
            if !labels.is_empty() {
                said_labels.push((f.clone(), labels));
            }
            self.eat_sym(",");
            said.extend(self.doc_after());
            if !said.is_empty() {
                docs.push((f, said.join(" ")));
            }
        }
        self.type_params.clear();
        self.expect_sym("}")?;
        Ok(TypeDecl {
            held,
            guards,
            from: None,
            name,
            params,
            origin: None,
            fields,
            docs,
            untrusted,
            labels: said_labels,
            choices: vec![],
            variants: vec![],
            line,
        })
    }

    /// `type Percent = Int { require it >= 0 && it <= 100 else "..." }`: a
    /// type whose values are of another and held to more. `it` is the value.
    fn narrowed(&mut self, name: String, is: Type, line: usize) -> PResult<TypeDecl> {
        if let Type::Optional(of) = &is {
            return Err(format!(
                "line {line}: `{name}` says what a value is when there is one: `type {name} = {} {{ ... }}`, and `{name}?` where it may be none",
                crate::expr::type_name(of)
            ));
        }
        self.expect_sym("{")?;
        let mut guards = vec![];
        while !self.is_sym("}") {
            if !self.is_kw("require") {
                return self.stop(&format!(
                    "`{name}` is {}, and within its braces stands what each is held to: `require it ... else \"...\"`",
                    crate::expr::a_type(&is)
                ));
            }
            if self.is_kw_at(1, "no") && self.is_kw_at(2, "other") {
                return self
                    .stop("`require no other field` is said of a type with fields of its own");
            }
            guards.push(self.guard("a value", "a percentage is from 0 to 100")?);
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(TypeDecl {
            held: Held {
                is: Some(is),
                ..Default::default()
            },
            guards,
            from: None,
            name,
            params: vec![],
            origin: None,
            fields: vec![],
            docs: vec![],
            untrusted: vec![],
            labels: vec![],
            choices: vec![],
            variants: vec![],
            line,
        })
    }

    /// What lies in the source between the token before this one and this
    /// one: comments, which the lexer leaves out.
    fn gap_before(&self) -> &'s str {
        let (Some(prev), Some(here)) = (
            self.pos.checked_sub(1).and_then(|p| self.toks.get(p)),
            self.toks.get(self.pos),
        ) else {
            return "";
        };
        self.src.get(prev.end..here.start).unwrap_or("")
    }

    /// `///` lines on their own just before the next token. The first line
    /// of the gap ends the line of the token before: a comment there is that
    /// token's.
    fn docs_before(&self) -> Vec<String> {
        self.gap_before()
            .split('\n')
            .skip(1)
            .filter_map(|l| l.trim().strip_prefix("///"))
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect()
    }

    /// A `///` after the token just read, on its line.
    fn doc_after(&self) -> Option<String> {
        let first = self.gap_before().split('\n').next()?;
        let d = first.trim().strip_prefix("///")?.trim();
        (!d.is_empty()).then(|| d.to_string())
    }

    /// `enum Outcome { Sent(to: Text, at: Int)  Bounced(reason: Text)  Skipped }`
    fn enum_decl(&mut self) -> PResult<TypeDecl> {
        let line = self.line();
        self.expect_kw("enum")?;
        let name = self.ident()?;
        let generics = self.generics(false)?;
        let params: Vec<String> = generics.into_iter().map(|g| g.name).collect();
        if self.is_sym("=") {
            return self.stop(&format!(
                "an `enum` holds its shapes between braces: `enum Outcome {{ Won {{ at: Date }}, Lost }}`; one of a few texts is a `type`: `type {name} = \"new\" | \"known\"`"
            ));
        }
        self.expect_sym("{")?;
        self.type_params = params.clone();
        let mut variants = vec![];
        // What `///` says of a shape, under its name, and of what a shape
        // carries, under `Shape.field`.
        let mut docs: Vec<(String, String)> = vec![];
        while !self.is_sym("}") {
            let vline = self.line();
            let mut said = self.docs_before();
            let vname = self.ident()?;
            let mut fields = vec![];
            if self.eat_sym("(") {
                said.extend(self.doc_after());
                while !self.is_sym(")") {
                    if !matches!(self.peek_n(1), Tok::Sym(":")) {
                        if self.is_kw("untrusted") && !fields.is_empty() {
                            return self.stop(&format!(
                                "what a shape carries is not marked `untrusted` by itself: `{vname}(message: Message)`, with the mark on a field of the `type Message {{ words: Text untrusted }}`, or on the whole where it comes in (`(turn: {name} untrusted)`)"
                            ));
                        }
                        return Err(format!(
                            "line {}: what `{vname}` carries has a name: `{vname}(reason: Text)`",
                            self.line()
                        ));
                    }
                    let mut of_field = self.docs_before();
                    let f = self.ident()?;
                    self.expect_sym(":")?;
                    fields.push((f.clone(), self.ty()?));
                    if self.is_sym("=") {
                        return Err(format!(
                            "line {}: `{f}` of `{vname}` has no value of its own: what a shape carries is said where it is made. Where it may be missing, write `{f}: Text?`",
                            self.line()
                        ));
                    }
                    self.eat_sym(",");
                    of_field.extend(self.doc_after());
                    if !of_field.is_empty() {
                        docs.push((format!("{vname}.{f}"), of_field.join(" ")));
                    }
                }
                self.expect_sym(")")?;
            } else if self.is_sym("{") {
                return Err(format!(
                    "line {}: what `{vname}` carries goes in brackets: `{vname}(reason: Text)`",
                    self.line()
                ));
            }
            if !self.eat_sym(",") {
                self.eat_sym("|");
            }
            said.extend(self.doc_after());
            if !said.is_empty() {
                docs.push((vname.clone(), said.join(" ")));
            }
            variants.push(Variant {
                name: vname,
                fields,
                line: vline,
            });
        }
        self.type_params.clear();
        self.expect_sym("}")?;
        if variants.is_empty() {
            return Err(format!(
                "line {line}: enum `{name}` has no shape: a value of it could be nothing"
            ));
        }
        Ok(TypeDecl {
            held: Default::default(),
            guards: vec![],
            from: None,
            name,
            params,
            origin: None,
            fields: vec![],
            docs,
            untrusted: vec![],
            labels: vec![],
            choices: vec![],
            variants,
            line,
        })
    }

    /// `fn total(count: Int, price: Int = 7) -> Int { count * price }`, or
    /// on one line, `fn double(n: Int) -> Int = n * 2`.
    fn fn_decl(&mut self) -> PResult<FnDecl> {
        Ok(self.fn_with(None, false)?.0)
    }

    /// `<T, U: Describe + Ranked>` after a declaration's name: the types
    /// it takes. Only an `fn` says what one must be able to do.
    fn generics(&mut self, bounds_too: bool) -> PResult<Vec<TypeParam>> {
        let mut out: Vec<TypeParam> = vec![];
        if !self.eat_sym("<") {
            return Ok(out);
        }
        while !self.is_sym(">") {
            let line = self.line();
            let name = self.ident()?;
            if out.iter().any(|p| p.name == name) {
                return Err(format!(
                    "line {line}: `{name}` is taken twice between `<` and `>`"
                ));
            }
            if matches!(
                name.as_str(),
                "Text"
                    | "Int"
                    | "Bool"
                    | "Url"
                    | "Audio"
                    | "Image"
                    | "Video"
                    | "Document"
                    | "Model3D"
                    | "File"
                    | "Approval"
                    | "Agent"
                    | "List"
                    | "Self"
            ) {
                return Err(format!(
                    "line {line}: `{name}` is a type already: a type that is taken has a name of its own (`T`)"
                ));
            }
            let mut bounds = vec![];
            if self.is_sym(":") {
                if !bounds_too {
                    return Err(format!(
                        "line {line}: a type holds a `{name}` whatever it can do: what it must be able to do is said by the `fn` that needs it (`fn show<{name}: Describe>(...)`)"
                    ));
                }
                self.bump();
                bounds.push(self.ident()?);
                while self.eat_sym("+") {
                    bounds.push(self.ident()?);
                }
            }
            out.push(TypeParam { name, bounds });
            self.eat_sym(",");
        }
        self.expect_sym(">")?;
        if out.is_empty() {
            return Err(format!(
                "line {}: between `<` and `>` goes the name of a type that is taken: `<T>`",
                self.line()
            ));
        }
        Ok(out)
    }

    /// An `fn`, from its `fn`. `of` is the type it is a method of, which
    /// `self` then is; in a `trait` it may be only said (`may_only_say`),
    /// and the second thing given back is whether it was written out.
    fn fn_with(&mut self, of: Option<&Type>, may_only_say: bool) -> PResult<(FnDecl, bool)> {
        let line = self.line();
        self.expect_kw("fn")?;
        let name = if of.is_none() {
            self.binder("an `fn`")?
        } else {
            self.ident()?
        };
        let outer = self.type_params.len();
        let generics = self.generics(true)?;
        for g in &generics {
            if self.type_params.contains(&g.name) {
                return Err(format!(
                    "line {line}: `{}` is already a type taken here: give this one another name",
                    g.name
                ));
            }
            self.type_params.push(g.name.clone());
        }
        if !self.is_sym("(") {
            return Err(format!(
                "line {line}: `fn {name}` says what it is given, in brackets: `fn {name}(n: Int) -> Int {{ ... }}`"
            ));
        }
        self.bump();
        let mut params = vec![];
        let own = self.is_kw("self") && !matches!(self.peek_n(1), Tok::Sym(":"));
        match (of, own) {
            (Some(ty), true) => {
                self.bump();
                self.eat_sym(",");
                params.push(Param {
                    name: "self".into(),
                    ty: ty.clone(),
                    default: None,
                    untrusted: false,
                    labels: Default::default(),
                    doc: None,
                });
            }
            (Some(_), false) => {
                return Err(format!(
                    "line {line}: a method is given the value it is called on, first and by the name `self`: `fn {name}(self, ...)`"
                ))
            }
            (None, true) => {
                return Err(format!(
                    "line {line}: `self` is the value a method is called on: `fn {name}` is of no type (write it inside `impl Type {{ ... }}`)"
                ))
            }
            (None, false) => {}
        }
        params.extend(self.params()?);
        if !self.eat_sym("->") {
            return Err(format!(
                "line {line}: `fn {name}` says what it gives: `fn {name}(...) -> Type {{ ... }}`"
            ));
        }
        let out = self.ty()?;
        let mut written = true;
        let body = if self.eat_sym("=") {
            // `= { let ... }`: a record has `name: value` between its braces.
            let named = matches!(self.peek_n(2), Tok::Sym(":" | "," | "}"));
            let a_record = named || matches!(self.peek_n(1), Tok::Sym("}" | "..."));
            if self.is_sym("{") && !a_record {
                return self.stop(&habits::a_body(&name));
            }
            Block {
                lets: vec![],
                value: self.expr()?,
            }
        } else if self.is_sym("{") {
            self.block_expr("an `fn`")?
        } else if may_only_say {
            written = false;
            Block {
                lets: vec![],
                value: Expr::Lit(Value::Null),
            }
        } else {
            return Err(format!(
                "line {}: after its type, `fn {name}` has its value: `{{ ... }}`, or `= ...` on one line",
                self.line()
            ));
        };
        self.type_params.truncate(outer);
        Ok((
            FnDecl {
                name,
                generics,
                method: None,
                params,
                out,
                body,
                line,
            },
            written,
        ))
    }

    /// `trait Describe { fn describe(self) -> Text }`.
    fn trait_decl(&mut self) -> PResult<TraitDecl> {
        let line = self.line();
        self.expect_kw("trait")?;
        let name = self.ident()?;
        if self.is_sym("<") {
            return Err(format!(
                "line {line}: a trait takes no type: `trait {name} {{ ... }}`"
            ));
        }
        self.expect_sym("{")?;
        let me = Type::Param("Self".into());
        self.self_ty = Some(me.clone());
        let (mut methods, mut required) = (vec![], vec![]);
        while !self.is_sym("}") {
            if !self.is_kw("fn") {
                return Err(format!(
                    "line {}: a trait holds methods: `fn name(self) -> Type` (found {})",
                    self.line(),
                    describe(self.peek())
                ));
            }
            let (mut m, written) = self.fn_with(Some(&me), true)?;
            if methods.iter().any(|x: &FnDecl| x.name == m.name) {
                return Err(format!(
                    "line {}: trait `{name}` says `{}` twice",
                    m.line, m.name
                ));
            }
            m.method = Some(Method {
                of: "Self".into(),
                name: m.name.clone(),
                by_trait: Some(name.clone()),
            });
            if !written {
                required.push(m.name.clone());
            }
            methods.push(m);
        }
        self.self_ty = None;
        self.expect_sym("}")?;
        if methods.is_empty() {
            return Err(format!(
                "line {line}: trait `{name}` asks for nothing: say at least one method"
            ));
        }
        Ok(TraitDecl {
            name,
            methods,
            required,
            line,
        })
    }

    /// `impl Lead { ... }`, `impl Describe for Lead { ... }`,
    /// `impl<T> Page<T> { ... }`: the methods of a type, each an `fn` that
    /// is given the value as `self`.
    fn impl_decl(&mut self) -> PResult<(ImplDecl, Vec<FnDecl>)> {
        let line = self.line();
        self.expect_kw("impl")?;
        let generics = self.generics(false)?;
        self.type_params = generics.iter().map(|g| g.name.clone()).collect();
        let first = self.ty()?;
        let (by_trait, target) = if self.eat_kw("for") {
            let Type::Named(t) = &first else {
                return Err(format!(
                    "line {line}: before `for` goes the name of a trait: `impl Describe for Lead`"
                ));
            };
            (Some(t.clone()), self.ty()?)
        } else {
            (None, first)
        };
        // The type the methods are looked up under.
        let of = match &target {
            Type::Text | Type::Int | Type::Number | Type::Bool | Type::Url | Type::Money | Type::Duration | Type::Json | Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D | Type::File => {
                crate::expr::type_name(&target)
            }
            Type::Named(n) => match self.applied.get(n) {
                Some((base, args)) => {
                    let whole = args.len() == generics.len()
                        && args
                            .iter()
                            .zip(&generics)
                            .all(|(a, g)| *a == Type::Param(g.name.clone()));
                    if !whole {
                        return Err(format!(
                            "line {line}: an `impl` is for every `{base}`, whatever it is given: after `impl` go the names `{base}` takes its types under, each once and in order (`impl<T> Page<T> {{ ... }}`)"
                        ));
                    }
                    base.clone()
                }
                None => n.clone(),
            },
            other => {
                return Err(format!(
                    "line {line}: an `impl` is for a declared type, or for Text, Int, Bool or Url, not for {}",
                    crate::expr::type_name(other)
                ))
            }
        };
        if !generics.is_empty()
            && !matches!(&target, Type::Named(n) if self.applied.contains_key(n))
        {
            return Err(format!(
                "line {line}: `impl<{}>` is for a type that takes it: `impl<{0}> {of}<{0}> {{ ... }}`",
                generics[0].name
            ));
        }
        self.expect_sym("{")?;
        self.self_ty = Some(target.clone());
        let (mut fns, mut names) = (vec![], vec![]);
        while !self.is_sym("}") {
            if !self.is_kw("fn") {
                return Err(format!(
                    "line {}: an `impl` holds methods: `fn name(self) -> Type {{ ... }}` (found {})",
                    self.line(),
                    describe(self.peek())
                ));
            }
            let (mut m, _) = self.fn_with(Some(&target), false)?;
            if names.contains(&m.name) {
                return Err(format!(
                    "line {}: this `impl` writes `{}` twice",
                    m.line, m.name
                ));
            }
            names.push(m.name.clone());
            m.method = Some(Method {
                of: of.clone(),
                name: m.name.clone(),
                by_trait: by_trait.clone(),
            });
            m.name = method_name(&of, &m.name);
            let mut all = generics.clone();
            all.append(&mut m.generics);
            m.generics = all;
            fns.push(m);
        }
        self.self_ty = None;
        self.type_params.clear();
        self.expect_sym("}")?;
        Ok((
            ImplDecl {
                of,
                target,
                generics,
                by_trait,
                methods: names,
                line,
                from: None,
            },
            fns,
        ))
    }

    /// Whether the `if` or the `match` that begins at this word holds
    /// steps: somewhere in its branches a `yield` hands a value out.
    fn holds_steps(&self, from: usize) -> bool {
        let mut depth = 0i32;
        let mut i = from;
        while let Some(t) = self.toks.get(i) {
            match &t.tok {
                Tok::Sym("{") => depth += 1,
                Tok::Sym("}") => {
                    depth -= 1;
                    let goes_on = matches!(
                        self.toks.get(i + 1).map(|t| &t.tok),
                        Some(Tok::Ident(k)) if k == "else"
                    );
                    if depth <= 0 && !goes_on {
                        return false;
                    }
                }
                Tok::Ident(k) if k == "yield" && depth >= 1 => return true,
                Tok::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// After `if` or `match`: whether a value begins here. A program may
    /// have given either word to a name of its own (`match.score`).
    fn value_follows(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Ident(_) | Tok::Int(_) | Tok::Str(_) | Tok::Sym("(" | "[" | "-" | "!")
        )
    }

    /// What follows `x =>`: a value, or, as in Rust, a block of `let`s
    /// ending on the value (`x => { let n = x.qty  n * 2 }`). A brace that
    /// opens fields (`{ name, total: t }`, `{ ...r }`) is a record, not a
    /// block. The block is kept as a `match` of one arm that takes
    /// anything: names, then the value, as an arm's body is.
    fn lambda_body(&mut self) -> PResult<Expr> {
        let fields = matches!(self.peek_n(1), Tok::Sym("..." | "}"))
            || (matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("," | ":" | "}")))
            || (matches!(self.peek_n(1), Tok::Str(_)) && matches!(self.peek_n(2), Tok::Sym(":")));
        if !self.is_sym("{") || fields {
            return self.expr();
        }
        let line = self.line();
        let body = self.block_expr("the body of `x => { ... }`")?;
        Ok(Expr::Match(
            Box::new(Expr::Lit(Value::Bool(true))),
            vec![Arm {
                pats: vec![Pattern::Wild],
                guard: None,
                body,
                line,
                head: 0,
            }],
            None,
        ))
    }

    /// `{ let half = n / 2  half + 1 }`: names, then the value.
    fn block_expr(&mut self, of: &str) -> PResult<Block> {
        self.expect_sym("{")?;
        let mut lets = vec![];
        loop {
            if self.is_kw("let") && matches!(self.peek_n(1), Tok::Sym("(")) {
                // `let (a, b) = pair`: each part under its own name.
                self.bump();
                let (whole, names) = self.tuple_names()?;
                self.expect_sym("=")?;
                lets.push((whole.clone(), self.expr()?));
                for (i, name) in names.into_iter().enumerate() {
                    if let Some(name) = name {
                        lets.push((
                            name,
                            Expr::Field(Box::new(Expr::Var(whole.clone())), i.to_string()),
                        ));
                    }
                }
            } else if self.is_kw("let")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Sym("="))
            {
                self.bump();
                let name = self.binder("a value")?;
                self.bump();
                lets.push((name, self.expr()?));
            } else if self.is_kw("let") && matches!(self.peek_n(2), Tok::Sym(":")) {
                return self.stop(&habits::a_typed_let(self.peek_n(1), of));
            } else {
                break;
            }
        }
        if self.is_sym("}") {
            return Err(format!(
                "line {}: {of} ends on the value it gives: after its `let`s, one expression",
                self.line()
            ));
        }
        // What other languages write on the last line of a function.
        if self.is_kw("return") {
            return Err(format!(
                "line {}: `return` is not written here: {of} gives the value it ends with, so write that value alone",
                self.line()
            ));
        }
        if matches!(self.peek(), Tok::Ident(k) if matches!(k.as_str(), "task" | "run" | "call" | "ask" | "spawn" | "emit" | "say" | "wait" | "yield" | "fail" | "ensure" | "post" | "start"))
            && matches!(self.peek_n(1), Tok::Ident(_) | Tok::Str(_) | Tok::Dur(_))
        {
            let Tok::Ident(k) = self.peek().clone() else {
                unreachable!()
            };
            return Err(format!(
                "line {}: `{k}` is a step, and {of} works a value out without one: steps go in a workflow (`name = if ... {{ ... yield ... }}`, `match ... {{ ... => {{ ... }} }}`)",
                self.line()
            ));
        }
        let value = self.expr()?;
        if !self.is_sym("}") {
            return Err(format!(
                "line {}: {of} ends on the value it gives: one expression, then `}}` (found {})",
                self.line(),
                describe(self.peek())
            ));
        }
        self.bump();
        Ok(Block { lets, value })
    }

    /// `(a, _, c)` after a `let`: the names the parts of a tuple are given,
    /// and the name the whole goes by meanwhile, which no program writes.
    /// `(a, b) =>` is next: what a lambda takes, a tuple taken apart.
    fn tuple_lambda_ahead(&self) -> bool {
        if !self.is_sym("(") {
            return false;
        }
        let mut k = 1;
        loop {
            if !matches!(self.peek_n(k), Tok::Ident(_)) {
                return false;
            }
            match self.peek_n(k + 1) {
                Tok::Sym(",") => k += 2,
                Tok::Sym(")") => return matches!(self.peek_n(k + 2), Tok::Sym("=>")),
                _ => return false,
            }
        }
    }

    /// A `(` that opens what a call is given stands on the line of the
    /// name it follows: on a later line it begins something else (an arm
    /// of a `match` that takes a tuple).
    fn opens_call(&self) -> bool {
        self.is_sym("(") && self.pos > 0 && self.toks[self.pos].line == self.toks[self.pos - 1].line
    }

    /// `((a, b)) => ...`, `(x: Int) => ...`: a lambda whose names are not
    /// plain names, and what to write.
    fn odd_lambda(&self) -> Option<String> {
        if let (Tok::Sym("("), Tok::Ident(x), Tok::Sym(")"), Tok::Sym("=>")) =
            (self.peek(), self.peek_n(1), self.peek_n(2), self.peek_n(3))
        {
            return Some(format!(
                "a lambda given one value names it without brackets: `{x} => ...`"
            ));
        }
        if !self.is_sym("(") || self.tuple_lambda_ahead() {
            return None;
        }
        let (mut depth, mut k, mut inner, mut typed) = (0, 0, false, false);
        loop {
            match self.peek_n(k) {
                Tok::Sym("(") => {
                    depth += 1;
                    inner |= depth > 1;
                }
                Tok::Sym(")") => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Sym(":") => typed = true,
                Tok::Ident(_) | Tok::Sym("," | "<" | ">" | "?") => {}
                _ => return None,
            }
            k += 1;
        }
        if !matches!(self.peek_n(k + 1), Tok::Sym("=>")) {
            return None;
        }
        Some(match (inner, typed) {
            (_, true) => "a lambda says no type for what it is given, which is what the list holds: `x => ...`, `(a, b) => ...`".to_string(),
            (true, _) => "a lambda takes one tuple apart, `(a, b) => ...`, and not one inside it: name it, and take it apart in a block, `(i, pair) => { let (a, b) = pair  a + b }`".to_string(),
            _ => return None,
        })
    }

    fn tuple_names(&mut self) -> PResult<(String, Vec<Option<String>>)> {
        let line = self.line();
        self.expect_sym("(")?;
        let mut names = vec![];
        while !self.is_sym(")") {
            if !matches!(self.peek(), Tok::Ident(_)) {
                return Err(format!(
                    "line {line}: `let (a, b) = ...` gives each part a name, or `_` for a part that is not read (found {})",
                    describe(self.peek())
                ));
            }
            let name = self.binder("a part of a tuple")?;
            if name != "_" && names.contains(&Some(name.clone())) {
                return Err(format!(
                    "line {line}: `{name}` is given twice in `let (...)`"
                ));
            }
            names.push((name != "_").then_some(name));
            if !self.eat_sym(",") {
                break;
            }
        }
        self.expect_sym(")")?;
        if names.len() < 2 {
            return Err(format!(
                "line {line}: `let (...)` takes a tuple apart: two names or more"
            ));
        }
        let shown: Vec<&str> = names.iter().map(|n| n.as_deref().unwrap_or("_")).collect();
        Ok((format!("({})", shown.join(", ")), names))
    }

    /// `if n > 10 { "many" } else { "few" }`, the `if` already read.
    fn if_expr(&mut self) -> PResult<Expr> {
        let line = self.line();
        let cond = self.head(Self::expr)?;
        let then = self.block_expr("a branch of an `if`")?;
        if !self.eat_kw("else") {
            return Err(format!(
                "line {line}: an `if` that gives a value has an `else`: there is a value either way"
            ));
        }
        let els = if self.eat_kw("if") {
            Block {
                lets: vec![],
                value: self.inside(VALUE, VALUE_TOO_DEEP, Self::if_expr)?,
            }
        } else {
            self.block_expr("a branch of an `if`")?
        };
        Ok(Expr::If(Box::new(cond), Box::new(then), Box::new(els)))
    }

    /// One thing an arm of a `match` takes.
    fn pattern(&mut self) -> PResult<Pattern> {
        self.inside(1, VALUE_TOO_DEEP, Self::pattern_whole)
    }

    fn pattern_whole(&mut self) -> PResult<Pattern> {
        let line = self.line();
        Ok(match self.peek().clone() {
            Tok::Str(raw) => {
                self.bump();
                if raw.contains('{') {
                    return Err(format!(
                        "line {line}: an arm takes a text written out: nothing is worked into it"
                    ));
                }
                Pattern::Lit(Value::String(plain(&raw)))
            }
            Tok::Int(n) => {
                self.bump();
                Pattern::Lit(Value::from(n))
            }
            Tok::Sym("-") if matches!(self.peek_n(1), Tok::Int(_)) => {
                self.bump();
                Pattern::Lit(Value::from(-self.int()?))
            }
            // `(0, name)`: a tuple, part by part.
            Tok::Sym("(") => {
                self.bump();
                let mut parts = vec![];
                while !self.is_sym(")") {
                    parts.push(self.pattern()?);
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(")")?;
                if parts.len() < 2 {
                    return Err(format!(
                        "line {line}: a tuple holds two values or more: `(0, name) => ...`"
                    ));
                }
                Pattern::Tuple(parts)
            }
            Tok::Ident(name) => {
                self.bump();
                match name.as_str() {
                    "_" => return Ok(Pattern::Wild),
                    "true" => return Ok(Pattern::Lit(Value::Bool(true))),
                    "false" => return Ok(Pattern::Lit(Value::Bool(false))),
                    "none" => return Ok(Pattern::Lit(Value::Null)),
                    _ => {}
                }
                if self.eat_sym("(") {
                    let mut parts = vec![];
                    while !self.is_sym(")") {
                        let by_name = matches!(self.peek(), Tok::Ident(_))
                            && matches!(self.peek_n(1), Tok::Sym(":"));
                        if by_name {
                            let f = self.ident()?;
                            self.bump();
                            parts.push((Some(f), self.pattern()?));
                        } else {
                            parts.push((None, self.pattern()?));
                        }
                        self.eat_sym(",");
                    }
                    self.expect_sym(")")?;
                    return Ok(Pattern::Variant(name, parts));
                }
                let last = name.rsplit("::").next().unwrap_or(&name);
                if last.chars().next().is_some_and(|c| c.is_uppercase()) {
                    Pattern::Variant(name, vec![])
                } else {
                    Pattern::Bind(name)
                }
            }
            other => {
                // `=> n  (0, _) => ...` on one line reads as `n(0, _)`.
                let hint = if matches!(other, Tok::Sym("=>")) {
                    " (arms written on one line are parted with `,`)"
                } else {
                    ""
                };
                return Err(format!(
                    "line {line}: an arm takes a text, a number, `true`, `false`, `none`, a shape of an enum, a tuple, a name or `_`, found {}{hint}",
                    describe(&other)
                ));
            }
        })
    }

    /// `"bug" | "question" if urgent =>`: what an arm takes, up to its arrow.
    fn arm_head(&mut self) -> PResult<(Vec<Pattern>, Option<Expr>)> {
        let line = self.line();
        let mut pats = vec![self.pattern()?];
        while self.eat_sym("|") {
            pats.push(self.pattern()?);
        }
        // Whichever of them takes the value, the arm reads the same names.
        let names = |p: &Pattern| {
            let mut out = vec![];
            p.binds(&mut out);
            out.sort();
            out
        };
        let first = names(&pats[0]);
        if let Some(dup) = first.windows(2).find(|w| w[0] == w[1]) {
            return Err(format!(
                "line {line}: this arm gives the name `{}` to two things",
                dup[0]
            ));
        }
        if pats.iter().any(|p| names(p) != first) {
            return Err(format!(
                "line {line}: every side of a `|` gives the same names: the arm reads them whichever side took the value"
            ));
        }
        let ends = guarded(&self.toks, self.pos);
        let guard = if self.eat_kw("if") {
            let was = self.arrow;
            self.arrow = ends;
            let read = self.expr();
            self.arrow = was;
            Some(read?)
        } else {
            None
        };
        if !self.eat_sym("=>") {
            return Err(format!(
                "line {}: after what an arm takes comes `=>` and what it gives (found {})",
                self.line(),
                describe(self.peek())
            ));
        }
        Ok((pats, guard))
    }

    /// `match kind { "bug" => 2  _ => 1 }`, the `match` already read.
    fn match_expr(&mut self) -> PResult<Expr> {
        let line = self.line();
        let of = self.head(Self::expr)?;
        self.expect_sym("{")?;
        let mut arms = vec![];
        while !self.is_sym("}") {
            let aline = self.line();
            let (pats, guard) = self.arm_head()?;
            // `{ week: 120 }` is a value; `{ let x = ...  x }` and `{ x }`
            // are a block.
            let record = self.is_sym("{")
                && (matches!(self.peek_n(1), Tok::Sym("}"))
                    || (matches!(self.peek_n(1), Tok::Ident(_))
                        && matches!(self.peek_n(2), Tok::Sym(":"))));
            let body = if self.is_sym("{") && !record {
                self.block_expr("an arm of a `match`")?
            } else if self.a_step_begins() {
                return self.stop(habits::AN_ARM);
            } else {
                Block {
                    lets: vec![],
                    value: self.expr()?,
                }
            };
            arms.push(Arm {
                pats,
                guard,
                body,
                line: aline,
                head: line,
            });
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if arms.is_empty() {
            return Err(format!("line {line}: a `match` has at least one arm"));
        }
        Ok(Expr::Match(Box::new(of), arms, None))
    }

    /// `match kind { "bug" => { task ... }  _ => { ... } }` among the steps
    /// of a workflow: the arms hold steps. It is read as the chain of `if`s
    /// it stands for, so that a run goes through it, is put on record and
    /// taken up again exactly as one.
    fn match_step(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        self.expect_kw("match")?;
        let (of, of_src) = self.head(Self::expr_src)?;
        let head = self.fingerprint(start);
        self.expect_sym("{")?;
        // The value looked at, under a name no program can write.
        let held = format!("match\u{b7}{}", self.blocks + 1);
        struct Read {
            pats: Vec<Pattern>,
            guard: Option<Expr>,
            steps: Vec<Step>,
            line: usize,
            seq: usize,
            from: usize,
            arrow: usize,
            to: usize,
        }
        let mut arms: Vec<Read> = vec![];
        while !self.is_sym("}") {
            let aline = self.line();
            let from = self.pos;
            let (pats, guard) = self.arm_head()?;
            let arrow = self.pos;
            if !self.is_sym("{") {
                return Err(format!(
                    "line {}: among the steps of a workflow, an arm holds steps: `=> {{ ... }}`. To work a value out with no step, write `let name = match ...`",
                    self.line()
                ));
            }
            let seq = self.next_block();
            let steps = self.block(n)?;
            self.eat_sym(",");
            arms.push(Read {
                pats,
                guard,
                steps,
                line: aline,
                seq,
                from,
                arrow,
                to: self.pos,
            });
        }
        self.expect_sym("}")?;
        let Some(last) = arms.last() else {
            return Err(format!("line {line}: a `match` has at least one arm"));
        };
        if last.guard.is_some() {
            return Err(format!(
                "line {}: the last arm of a `match` has no `if`: it takes what the others left",
                last.line
            ));
        }
        // Said once for the whole `match`: that the arms take every value,
        // and that each can be reached.
        let whole = Expr::Match(
            Box::new(Expr::Var(held.clone())),
            arms.iter()
                .map(|a| Arm {
                    pats: a.pats.clone(),
                    guard: a.guard.clone(),
                    body: Block {
                        lets: vec![],
                        value: Expr::Lit(Value::Bool(true)),
                    },
                    line: a.line,
                    head: 0,
                })
                .collect(),
            None,
        );
        // The arms before this one that took all they were shown: a value
        // that got this far is none of theirs.
        let before: Vec<Vec<Arm>> = (0..arms.len())
            .map(|upto| {
                arms[..upto]
                    .iter()
                    .filter(|a| a.guard.is_none())
                    .map(|a| Arm {
                        pats: a.pats.clone(),
                        guard: None,
                        body: Block {
                            lets: vec![],
                            value: Expr::Lit(Value::Null),
                        },
                        line: a.line,
                        head: 0,
                    })
                    .collect()
            })
            .collect();
        let ruled_out = |upto: usize| -> Vec<Arm> { before[upto].clone() };
        let mut chain: Option<IfStep> = None;
        let count = arms.len();
        let ends: Vec<usize> = arms.iter().map(|a| a.to).collect();
        let finish = *ends.last().unwrap_or(&self.pos);
        let mut lets_of: Vec<Vec<Step>> = vec![];
        for (i, a) in arms.iter().enumerate() {
            let mut names = vec![];
            a.pats[0].binds(&mut names);
            lets_of.push(
                names
                    .into_iter()
                    .map(|name| {
                        let mut list = ruled_out(i);
                        let ruled = list.len();
                        list.push(Arm {
                            pats: a.pats.clone(),
                            guard: None,
                            body: Block {
                                lets: vec![],
                                value: Expr::Var(name.clone()),
                            },
                            line: a.line,
                            head: 0,
                        });
                        Step::Let(
                            name,
                            Expr::Match(Box::new(Expr::Var(held.clone())), list, Some(ruled)),
                            a.line,
                            None,
                        )
                    })
                    .collect(),
            );
        }
        for (i, a) in arms.into_iter().enumerate().rev() {
            let mut then = std::mem::take(&mut lets_of[i]);
            then.extend(a.steps);
            if i + 1 == count {
                // The last arm is what is left: the `else` of the one before.
                if count == 1 {
                    return Ok(Step::Seq({
                        let mut all = vec![
                            Step::Let(held.clone(), of, line, None),
                            Step::Let(format!("{held}\u{b7}ok"), whole, line, None),
                        ];
                        match &bind {
                            // `name = match x { v => { ... yield ... } }`
                            Some(_) => all.push(Step::If(IfStep {
                                bind: bind.clone(),
                                cond: Expr::Lit(Value::Bool(true)),
                                src: "match".into(),
                                then,
                                els: vec![],
                                line: a.line,
                                seq: a.seq,
                                def: head,
                                def_then: crate::journal::key_of(&[
                                    &head.to_string(),
                                    &self.fingerprint_range(a.from, a.to).to_string(),
                                ]),
                                def_else: head,
                                else_line: 0,
                                arm: false,
                                last_arm: None,
                            })),
                            None => all.extend(then),
                        }
                        all
                    }));
                }
                // Never played as an `if`: it holds the last arm's steps,
                // its line, and its pattern as written.
                let src = self.src[self.toks[a.from].start..self.toks[a.arrow - 1].start]
                    .trim()
                    .to_string();
                chain = Some(IfStep {
                    bind: None,
                    cond: Expr::Lit(Value::Bool(true)),
                    src,
                    then,
                    els: vec![],
                    line: a.line,
                    seq: a.seq,
                    def: 0,
                    def_then: 0,
                    def_else: 0,
                    else_line: 0,
                    arm: true,
                    last_arm: None,
                });
                continue;
            }
            // Whether this arm takes the value: the arm itself, then no.
            let takes = if a.guard.is_none() && a.pats.iter().any(Pattern::takes_all) {
                Expr::Lit(Value::Bool(true))
            } else {
                let mut list = ruled_out(i);
                let ruled = list.len();
                list.push(Arm {
                    pats: a.pats.clone(),
                    guard: a.guard.clone(),
                    body: Block {
                        lets: vec![],
                        value: Expr::Lit(Value::Bool(true)),
                    },
                    line: a.line,
                    head: 0,
                });
                list.push(Arm {
                    pats: vec![Pattern::Wild],
                    guard: None,
                    body: Block {
                        lets: vec![],
                        value: Expr::Lit(Value::Bool(false)),
                    },
                    line: a.line,
                    head: 0,
                });
                Expr::Match(Box::new(Expr::Var(held.clone())), list, Some(ruled))
            };
            let src = self.src[self.toks[a.from].start..self.toks[a.arrow - 1].start]
                .trim()
                .to_string();
            let def = crate::journal::key_of(&[
                &head.to_string(),
                &self.fingerprint_range(a.from, a.arrow).to_string(),
            ]);
            let def_then = crate::journal::key_of(&[
                &def.to_string(),
                &self.fingerprint_range(a.arrow, a.to).to_string(),
            ]);
            let def_else = crate::journal::key_of(&[
                &def.to_string(),
                &self.fingerprint_range(a.to, finish).to_string(),
            ]);
            let next = chain.take().expect("the arm after this one was read");
            // The arm after this one, where coverage says it was never taken.
            let (else_line, last_arm) = if i + 2 == count {
                (next.line, Some(format!("{of_src} is {}", next.src)))
            } else {
                (0, None)
            };
            // What the arms after this one hand out is handed on.
            let name = match (&bind, i) {
                (Some(b), 0) => Some(b.clone()),
                (Some(b), _) => Some(format!("{b}{}", "\u{b7}else".repeat(i))),
                (None, _) => None,
            };
            let els = if i + 2 == count {
                // The arm after this one is the last: its steps are the else.
                next.then
            } else {
                match &name {
                    Some(nm) => {
                        let inner = format!("{nm}\u{b7}else");
                        let l = next.line;
                        let mut nested = next;
                        nested.bind = Some(inner.clone());
                        vec![Step::If(nested), Step::Yield(Expr::Var(inner), l)]
                    }
                    None => vec![Step::If(next)],
                }
            };
            chain = Some(IfStep {
                bind: name,
                cond: takes,
                src: format!("{of_src} is {src}"),
                then,
                els,
                line: a.line,
                seq: a.seq,
                def,
                def_then,
                def_else,
                else_line,
                arm: true,
                last_arm,
            });
        }
        let first = chain.expect("a `match` has at least one arm");
        Ok(Step::Seq(vec![
            Step::Let(held.clone(), of, line, None),
            Step::Let(format!("{held}\u{b7}ok"), whole, line, None),
            Step::If(first),
        ]))
    }

    fn ty(&mut self) -> PResult<Type> {
        if self.is_kw("untrusted")
            && matches!(self.peek_n(1), Tok::Ident(t) if t.starts_with(char::is_uppercase))
        {
            return self.stop("`untrusted` is said after the type: `body: Text untrusted`, `tool read(url: Url) -> Text untrusted get ...`");
        }
        let t = self.inside(1, TYPE_TOO_DEEP, Self::ty_solid)?;
        if self.is_sym("[") && matches!(self.peek_n(1), Tok::Sym("]")) {
            return self.stop("a list is written with the type of its items, `List<Int>`");
        }
        if self.is_sym("??") {
            return Err(format!(
                "line {}: a type is optional or it is not: one `?`",
                self.line()
            ));
        }
        if self.eat_sym("?") {
            if self.is_sym("?") {
                return Err(format!(
                    "line {}: a type is optional or it is not: one `?`",
                    self.line()
                ));
            }
            return Ok(Type::Optional(Box::new(t)));
        }
        Ok(t)
    }

    fn ty_solid(&mut self) -> PResult<Type> {
        // `status: "open" | "closed"`: the choice, written where its name
        // goes.
        if let Tok::Str(first) = self.peek() {
            let mut texts = vec![format!("{first:?}")];
            let mut k = 1;
            while let (Tok::Sym("|"), Tok::Str(s)) = (self.peek_n(k), self.peek_n(k + 1)) {
                texts.push(format!("{s:?}"));
                k += 2;
            }
            let of = |back: usize| self.pos.checked_sub(back).map(|i| &self.toks[i].tok);
            let (field, name) = match (of(1), of(2)) {
                (Some(Tok::Sym(":")), Some(Tok::Ident(f))) => {
                    let big: String = f
                        .split('_')
                        .map(|w| {
                            let mut c = w.chars();
                            c.next()
                                .map_or(String::new(), |a| a.to_uppercase().chain(c).collect())
                        })
                        .collect();
                    (format!("{f}: "), big)
                }
                _ => (String::new(), "Kind".to_string()),
            };
            return self.stop(&format!(
                "a choice has a name of its own: `type {name} = {}` on a line of its own, then `{field}{name}` here",
                texts.join(" | ")
            ));
        }
        // `(Int, Text)`: a few values side by side.
        if self.is_sym("(") {
            let line = self.line();
            self.bump();
            let mut parts = vec![];
            while !self.is_sym(")") {
                parts.push(self.ty()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
            self.expect_sym(")")?;
            if parts.len() < 2 {
                return Err(format!(
                    "line {line}: a tuple holds two values or more: `(Int, Text)`"
                ));
            }
            return Ok(Type::Tuple(parts));
        }
        if self.is_sym("[") {
            return self.stop("a list is written with the type of its items, `List<Int>`");
        }
        let line = self.line();
        let name = self.ident()?;
        if self.type_params.contains(&name) {
            if self.is_sym("<") {
                return Err(format!(
                    "line {line}: `{name}` is a type that is taken, whatever it is: it is given nothing"
                ));
            }
            return Ok(Type::Param(name));
        }
        if name == "Self" {
            return match &self.self_ty {
                Some(t) => Ok(t.clone()),
                None => Err(format!(
                    "line {line}: `Self` is the type of an `impl` or of a `trait`: there is none here"
                )),
            };
        }
        Ok(match name.as_str() {
            "Text" => Type::Text,
            "Int" => Type::Int,
            // A type the program declares by that name is its own.
            "Number" if !self.own_number => Type::Number,
            "Bool" => Type::Bool,
            "Url" => Type::Url,
            // A type the program declares by that name is its own.
            "Money" if !self.own_money => Type::Money,
            "Duration" if !self.own_duration => Type::Duration,
            "Secret" if !self.own_secret => Type::Secret,
            "Json" if !self.own_json => Type::Json,
            "Audio" => Type::Audio,
            "Image" => Type::Image,
            "Video" => Type::Video,
            "Document" => Type::Document,
            "Model3D" => Type::Model3D,
            "File" => Type::File,
            "Approval" => Type::Approval,
            "Agent" => Type::Agent,
            "List" => {
                self.expect_sym("<")?;
                let inner = self.ty()?;
                self.expect_sym(">")?;
                Type::List(Box::new(inner))
            }
            // `Map<Text, Int>`: values under texts. A key is a text, as it
            // is in JSON, the form a map is written in outside the program.
            "Map" => {
                self.expect_sym("<")?;
                let key = self.ty()?;
                if !self.eat_sym(",") {
                    return Err(format!(
                        "line {line}: a map says what its keys and its values are: `Map<Text, {}>`",
                        crate::expr::type_name(&key)
                    ));
                }
                let value = self.ty()?;
                self.expect_sym(">")?;
                if key != Type::Text {
                    return Err(format!(
                        "line {line}: the keys of a map are texts, as JSON's are: `Map<Text, {}>`, not `{}`; a number is a key written as a text, `\"{{n}}\"`",
                        crate::expr::type_name(&value),
                        crate::expr::type_name(&key)
                    ));
                }
                Type::Map(Box::new(value))
            }
            // `Page<Lead>`: a declared type, given the types it takes.
            _ if self.is_sym("<") => {
                self.bump();
                let mut args = vec![];
                while !self.is_sym(">") {
                    args.push(self.ty()?);
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(">")?;
                if args.is_empty() {
                    return Err(format!(
                        "line {line}: `{name}<>` is given nothing: `{name}<Text>`"
                    ));
                }
                apply(&name, args, &mut self.applied)
            }
            // What `work(...)` gives, for a value that holds it.
            crate::attributes::HOP
            | crate::work::CALL
            | crate::work::WORK
            | crate::work::ANSWER
            | crate::failure::FAILURE
            | crate::failure::KIND
            | crate::reply::REPLY
            | crate::a2a::calls::TASK
            | crate::a2a::calls::STATE => {
                self.asked.borrow_mut().insert(name.clone());
                Type::Named(name)
            }
            _ => Type::Named(name),
        })
    }

    fn workflow(&mut self, top: bool) -> PResult<Workflow> {
        let line = self.line();
        let start = self.pos;
        // What `///` lines above it say: above `public` when it is written.
        let marked = self.pos > 0
            && matches!(self.toks.get(self.pos - 1).map(|t| &t.tok), Some(Tok::Ident(w)) if w == "public" || w == "private");
        let at = if marked { self.pos - 1 } else { self.pos };
        let doc: Vec<String> = if at == 0 {
            // The first declaration of a file: what is above it is the
            // file's top, every line of it.
            let first = self.toks.first().map(|t| t.start).unwrap_or(0);
            let gap = self.src.get(..first).unwrap_or("");
            let lines: Vec<&str> = gap.lines().collect();
            let mut out: Vec<String> = lines
                .iter()
                .rev()
                .map(|l| l.trim())
                .take_while(|l| l.starts_with("///"))
                .map(|l| l.trim_start_matches("///").trim().to_string())
                .collect();
            out.reverse();
            out.into_iter().filter(|d| !d.is_empty()).collect()
        } else {
            let keep = self.pos;
            self.pos = at;
            let d = self.docs_before();
            self.pos = keep;
            d
        };
        let doc = (!doc.is_empty()).then(|| doc.join(" "));
        self.expect_kw("workflow")?;
        let name = self.binder("a workflow")?;
        let mut params = vec![];
        if self.eat_sym("(") {
            while !self.is_sym(")") {
                params.push(self.input()?);
            }
            self.expect_sym(")")?;
        }
        // One written inside another is played where it stands: nobody is
        // there to give it anything, so each input says its own value.
        if let (false, Some(p)) = (top, params.iter().find(|p| p.default.is_none())) {
            return Err(format!(
                "line {line}: `{name}` is played where it is written, so `{}` says its value there: `{}: {} = value`",
                p.name,
                p.name,
                crate::expr::type_name(&p.ty)
            ));
        }
        if self.is_sym("{") {
            return Err(format!(
                "line {}: workflow `{name}` says what it returns, between its inputs and its `{{`: `workflow {name}(...) -> Text {{ ... }}` (a `Text`, an `Int`, a type of the program). `main {{ ... }}` needs no type: it returns what it returns",
                self.line()
            ));
        }
        self.expect_sym("->")?;
        let out_name =
            if matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_n(1), Tok::Sym(":")) {
                let n = self.ident()?;
                self.bump();
                Some(n)
            } else {
                None
            };
        let out_type = self.ty()?;
        let header = self.fingerprint(start);
        self.expect_sym("{")?;
        // Blocks are numbered within their own workflow.
        let outer = std::mem::replace(&mut self.blocks, 0);
        let returned = std::mem::replace(&mut self.returned, 0);
        self.out_types.push(out_type.clone());
        self.inside.push((
            name.clone(),
            params.iter().map(|p| p.name.clone()).collect(),
            top,
        ));
        if let Some(why) = self.another_of_that_name(&params) {
            return self.stop(&why);
        }
        let body = self.body();
        self.inside.pop();
        self.out_types.pop();
        self.returned = returned;
        let body = body?;
        let body_frame = body.frame;
        self.blocks = outer;
        self.expect_sym("}")?;
        let def = self.fingerprint(start);
        Ok(Workflow {
            undone: false,
            name,
            params,
            out_name,
            out_type,
            body,
            line,
            num: 0,
            def,
            frame: crate::journal::key_of(&[&header.to_string(), &body_frame.to_string()]),
            from_task: false,
            doc,
            by_has_policy: false,
            leans: vec![],
            rests: vec![],
        })
    }

    /// `main { ... }`, or `main(name: Text = "Ana") -> Int { ... }`: the
    /// workflow `leash run` plays. Without `->`, it hands back a text.
    fn main_block(&mut self) -> PResult<Workflow> {
        let at = self.pos;
        let here = self.toks[at].clone();
        let word = |w: &str| Token {
            tok: Tok::Ident(w.into()),
            ..here.clone()
        };
        let name = match &here.tok {
            Tok::Ident(n) => n.clone(),
            _ => "main".into(),
        };
        self.toks[at] = word("workflow");
        self.toks.insert(at + 1, word(&name));
        // Past its inputs, if it has any.
        let mut i = at + 2;
        if matches!(self.toks[i].tok, Tok::Sym("(")) {
            let mut depth = 0;
            loop {
                match self.toks.get(i).map(|t| &t.tok) {
                    Some(Tok::Sym("(")) => depth += 1,
                    Some(Tok::Sym(")")) => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    None | Some(Tok::Eof) => {
                        self.pos = self.toks.len() - 1;
                        return self.expected("expected `)`");
                    }
                    _ => {}
                }
                i += 1;
            }
        }
        let mut closed = false;
        if !matches!(self.toks[i].tok, Tok::Sym("->")) {
            let arrow = Token {
                tok: Tok::Sym("->"),
                ..here.clone()
            };
            self.toks.insert(i, arrow);
            self.toks.insert(i + 1, word("Text"));
            // `main { say "hi" }` says what it has to say and is done: with
            // no result written and no `return` of its own, it returns "".
            let open = i + 2;
            if matches!(self.toks.get(open).map(|t| &t.tok), Some(Tok::Sym("{"))) {
                let (mut depth, mut j, mut returns) = (0, open, false);
                loop {
                    match self.toks.get(j).map(|t| &t.tok) {
                        Some(Tok::Sym("{")) => depth += 1,
                        Some(Tok::Sym("}")) => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        Some(Tok::Ident(w)) if depth == 1 && w == "return" => returns = true,
                        None | Some(Tok::Eof) => break,
                        _ => {}
                    }
                    j += 1;
                }
                if !returns && j < self.toks.len() && matches!(self.toks[j].tok, Tok::Sym("}")) {
                    closed = true;
                    let at = self.toks[j].clone();
                    self.toks.insert(
                        j,
                        Token {
                            tok: Tok::Str(String::new()),
                            ..at.clone()
                        },
                    );
                    self.toks.insert(
                        j,
                        Token {
                            tok: Tok::Ident("return".into()),
                            ..at
                        },
                    );
                }
            }
        }
        let mut main = self.workflow(true)?;
        // `if new { return "a" } else { return "b" }`: it returns whatever
        // is true, and needs no more.
        if closed && crate::ast::ends(&main.body.steps[..main.body.steps.len().saturating_sub(1)]) {
            main.body.steps.pop();
        }
        Ok(main)
    }

    /// `task welcome(name: Text, company: Text) -> note: Text { ... }`, at
    /// the top of a file: a task written once and run by name
    /// (`run welcome(name, company) -> note`). It is a workflow of one task,
    /// whose agent and failure policy are those of the workflow that runs it.
    fn task_of_its_own(&mut self) -> PResult<Workflow> {
        let line = self.line();
        let start = self.pos;
        let name = match self.peek_n(1) {
            Tok::Ident(n) => n.clone(),
            _ => return self.err("a task's name comes after `task`"),
        };
        // Its inputs are read here, then taken out, so that the task itself
        // is read as any other.
        let mut params = vec![];
        if matches!(self.peek_n(2), Tok::Sym("(")) {
            self.pos += 2;
            let open = self.pos;
            self.expect_sym("(")?;
            while !self.is_sym(")") {
                params.push(self.input()?);
            }
            self.expect_sym(")")?;
            let close = self.pos;
            self.toks.drain(open..close);
            self.pos = start;
        }
        let mut t = self.task()?;
        t.num = 1;
        t.number_needs(&mut 1);
        let def = self.fingerprint(start);
        let out = t.out_name.clone();
        let out_type = t.out_type.clone();
        let body = Body {
            steps: vec![Step::Task(t), Step::Return(Expr::Var(out), line)],
            frame: def,
            ..Default::default()
        };
        Ok(Workflow {
            undone: false,
            name,
            params,
            out_name: None,
            out_type,
            body,
            line,
            num: 0,
            def,
            frame: def,
            from_task: true,
            doc: None,
            by_has_policy: false,
            leans: vec![],
            rests: vec![],
        })
    }

    /// `let qwen = await huggingface::download("owner/name", "q4_k_m")`, at
    /// the top of a file: a model named for the agents that run it.
    fn model_decl(&mut self) -> PResult<ModelDecl> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        // As an `fn` is named: with a small letter.
        let small = match name.chars().next().is_some_and(|c| c.is_uppercase()) {
            true => name.to_lowercase(),
            false => name.clone(),
        };
        if self.eat_sym(":") {
            let ty = crate::expr::type_name(&self.ty()?);
            return Err(format!(
                "line {line}: a value every workflow reads is an `fn` that takes nothing: `fn {small}() -> {ty} = ...`, read as `{small}()`; `let` names a value inside a workflow"
            ));
        }
        self.expect_sym("=")?;
        self.eat_kw("await");
        if !self.at_hub() {
            if let Some(ty) = self.plainly_a() {
                return Err(format!(
                    "line {line}: a value every workflow reads is an `fn` that takes nothing: `fn {small}() -> {ty} = ...`, read as `{small}()`; at the top of a file, `let` names a model (`let {small} = await hub::text::qwen_0_5b`)"
                ));
            }
            return Err(format!(
                "line {line}: at the top of a file, `let` names a model: `let {name} = await hub::text::qwen_0_5b`, or `hub::text(\"owner/name\", \"q4_k_m\")` for any model of the hub; another value is named inside a workflow, or given to all of them by an `fn` that takes nothing: `fn {small}() -> Int = 3`, read as `{small}()`"
            ));
        }
        let m = self.hub_model()?;
        Ok(ModelDecl {
            name,
            repo: m.repo,
            file: m.file,
            kind: m.kind,
            with: m.with,
            serve: m.serve,
            line,
        })
    }

    /// Whether a model of the hub is written here: `hub::...`, or the
    /// older `huggingface(...)` and `huggingface::download(...)`.
    fn at_hub(&self) -> bool {
        match self.peek() {
            Tok::Ident(w) if w.starts_with("hub::") || w == "huggingface::download" => true,
            // A name of the program's own may be `hub`: it is the hub only
            // where it is given a model.
            Tok::Ident(w) if w == "hub" || w == "huggingface" => {
                matches!(self.peek_n(1), Tok::Sym("("))
            }
            _ => false,
        }
    }

    /// A model of the hub: one of the catalogue by its path
    /// (`hub::text::qwen_0_5b`), or any other written out under what it
    /// does (`hub::text("owner/name", "q4_k_m")`).
    fn hub_model(&mut self) -> PResult<HubModel> {
        let line = self.line();
        let what = self.ident()?;
        let fail = |why: String| format!("line {line}: {why}");
        if !self.is_sym("(") {
            if !what.starts_with("hub") {
                return Err(fail(format!(
                    "`{what}` takes the model: `{what}(\"owner/name\", \"file\")`"
                )));
            }
            let m = crate::catalogue::find(&what).map_err(fail)?;
            return Ok(HubModel {
                kind: m.kind,
                repo: m.repo.to_string(),
                file: m.file.to_string(),
                with: m.with.map(String::from),
                serve: m.serve.map(String::from),
            });
        }
        let kind = if what.starts_with("huggingface") {
            crate::catalogue::Kind::Text
        } else {
            match crate::catalogue::kind_of(&what).map_err(fail)? {
                (kind, None) => kind,
                (_, Some(_)) => {
                    return Err(fail(format!(
                        "`{what}` is a model of the catalogue: it is written alone, without `(...)`"
                    )))
                }
            }
        };
        self.expect_sym("(")?;
        let repo = self.string()?;
        self.eat_sym(",");
        let file = if !self.is_sym(")") {
            self.string()?
        } else if kind == crate::catalogue::Kind::Text {
            "gguf".to_string()
        } else {
            return Err(fail(format!(
                "`{what}(\"{repo}\")`: say which file of the repository is the model, by a part of its name: `{what}(\"{repo}\", \"file\")`"
            )));
        };
        self.eat_sym(",");
        // A second file some models need beside the first.
        let with = if self.is_sym(")") {
            None
        } else {
            Some(self.string()?)
        };
        self.expect_sym(")")?;
        Ok(HubModel {
            kind,
            repo,
            file,
            with,
            serve: None,
        })
    }

    /// `watch r: Review in list_reviews() every 10m as owner by r.id changed
    /// from now emit review_received(r)`: a workflow of its own, begun on
    /// its schedule, whose one step looks with the tool, compares the items
    /// with those it has seen and emits a signal for each new one.
    fn watch(&mut self, f: &File) -> PResult<Workflow> {
        let line = self.line();
        let start = self.pos;
        self.bump();
        let item = self.ident()?;
        self.expect_sym(":")?;
        let item_ty = self.ty()?;
        self.expect_kw("in")?;
        let tool = self.ident()?;
        let args = self.named_args()?;
        let (mut every, mut role, mut key) = (None, None, None);
        let (mut changed, mut from_start, mut said_from) = (false, false, false);
        let mut emit = None;
        loop {
            if self.is_kw("every") && every.is_none() {
                self.bump();
                let Tok::Dur(d) = self.bump() else {
                    return Err(format!(
                        "line {line}: `every` takes a duration: `every 10m`"
                    ));
                };
                every = Some(d);
            } else if self.is_kw("as") && role.is_none() {
                self.bump();
                role = Some(self.ident()?);
            } else if self.is_kw("by") && key.is_none() {
                self.bump();
                key = Some(self.expr_src()?);
            } else if self.is_kw("changed") && !changed {
                self.bump();
                changed = true;
            } else if self.is_kw("from") && !said_from {
                self.bump();
                said_from = true;
                match self.ident()?.as_str() {
                    "start" => from_start = true,
                    "now" => {}
                    _ => return Err(format!("line {line}: `from` is `from now` or `from start`")),
                }
            } else if self.is_kw("emit") && emit.is_none() {
                self.bump();
                let signal = self.ident()?;
                self.expect_sym("(")?;
                let value = self.expr()?;
                self.expect_sym(")")?;
                emit = Some((signal, value));
            } else {
                break;
            }
        }
        let (Some(every), Some(role), Some((key, key_src)), Some((signal, value))) =
            (every, role, key, emit)
        else {
            return Err(format!(
                "line {line}: a `watch` says how often, as whom, by which key and what it emits: `watch r: Review in list_reviews() every 10m as owner by r.id emit review_received(r)`"
            ));
        };
        if !crate::expr::duration_ms(&every).is_some_and(|ms| (60_000..=86_400_000).contains(&ms)) {
            return Err(format!(
                "line {line}: `every` takes from 1m to 1d (`every 10m`)"
            ));
        }
        let mut name = format!("watch_{signal}");
        let mut k = 1;
        while f.workflows.iter().any(|w| w.name == name) {
            k += 1;
            name = format!("watch_{signal}_{k}");
        }
        let mut n = 0usize;
        let look = vec![Step::Call(CallStep {
            tool: tool.clone(),
            args,
            out_name: "seen_now".into(),
            out_type: Type::List(Box::new(item_ty)),
            on_fail: None,
            within: None,
            quiet: None,
            shared: None,
            metadata: None,
            line,
            num: next_num(&mut n),
            def: self.fingerprint(start),
        })];
        let def = self.fingerprint(start);
        let watch = Step::Watch(Watch {
            name: name.clone(),
            item,
            look,
            key,
            key_src,
            changed,
            from_start,
            signal,
            value,
            line,
            num: next_num(&mut n),
            def,
        });
        let body = Body {
            schedules: vec![Schedule {
                when: When::Every(every),
                zone: None,
                role,
                overlap: false,
                inputs: vec![],
                inputs_src: String::new(),
                cond: None,
                cond_src: String::new(),
                spread: None,
                late: None,
                shift: None,
                at_shift: false,
                line,
            }],
            steps: vec![watch, Step::Return(Expr::Var("sent".into()), line)],
            frame: def,
            ..Default::default()
        };
        Ok(Workflow {
            undone: false,
            name,
            params: vec![],
            out_name: None,
            out_type: Type::Int,
            body,
            line,
            num: 0,
            def,
            frame: def,
            from_task: false,
            doc: None,
            by_has_policy: false,
            leans: vec![],
            rests: vec![],
        })
    }

    /// `shift pricing cron "30 7 * * *" zone "Europe/Paris"`, `shift sweep
    /// every 4h`: the hours a part of the program works, which a tenant may
    /// set for itself.
    fn shift_decl(&mut self) -> PResult<ShiftDecl> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        let when = match (self.ident()?.as_str(), self.peek().clone()) {
            ("cron", Tok::Str(_)) => When::Cron(self.string()?),
            ("every", Tok::Dur(d)) => {
                self.bump();
                When::Every(d)
            }
            _ => {
                return Err(format!(
                    "line {line}: a shift says its hours: `shift {name} cron \"30 7 * * *\"`, or `shift {name} every 4h`"
                ))
            }
        };
        let zone = if self.is_kw("zone") && matches!(self.peek_n(1), Tok::Str(_)) {
            self.bump();
            Some(self.string()?)
        } else {
            None
        };
        Ok(ShiftDecl {
            name,
            when,
            zone,
            line,
        })
    }

    fn schedule(&mut self) -> PResult<Schedule> {
        let line = self.line();
        self.bump();
        let (mut shift, mut at_shift) = (None, false);
        let when = match self.ident()?.as_str() {
            "cron" => When::Cron(self.string()?),
            "at" if self.eat_kw("start") => When::Start,
            "at" => When::At(self.string()?),
            "shift" => {
                // The shift's own moments, written with it: put here once
                // every file is read (`shift::settle`).
                shift = Some(self.ident()?);
                at_shift = true;
                When::Cron(String::new())
            }
            word => match (self.bump(), word) {
                (Tok::Dur(d), "after") => When::After(d),
                (Tok::Dur(d), _) => When::Every(d),
                (_, "after") => {
                    return Err(format!(
                        "line {line}: `schedule after` takes a duration, how long after its last run has ended the next begins: 30s, 10m, 1d"
                    ))
                }
                _ => {
                    return Err(format!(
                        "line {line}: `schedule every` takes a duration: 15m, 6h, 1d"
                    ))
                }
            },
        };
        let (mut zone, mut role, mut overlap) = (None, None, false);
        let (mut inputs, mut inputs_src) = (vec![], String::new());
        let (mut cond, mut cond_src) = (None, String::new());
        let (mut spread, mut late) = (None, None);
        loop {
            if self.is_kw("spread") && matches!(self.peek_n(1), Tok::Dur(_)) && spread.is_none() {
                self.bump();
                if let Tok::Dur(d) = self.bump() {
                    spread = Some(d);
                }
            } else if self.is_kw("late") && matches!(self.peek_n(1), Tok::Dur(_)) && late.is_none()
            {
                self.bump();
                if let Tok::Dur(d) = self.bump() {
                    late = Some(d);
                }
            } else if self.is_kw("when") && cond.is_none() {
                // `when tenant.hired.contains("care")`: the last thing a
                // schedule says, since an expression runs to the end.
                self.bump();
                let start = self.toks[self.pos].start;
                cond = Some(self.expr()?);
                cond_src = self.src[start..self.toks[self.pos - 1].end].to_string();
            } else if self.is_kw("zone") && matches!(self.peek_n(1), Tok::Str(_)) {
                self.bump();
                zone = Some(self.string()?);
            } else if self.is_kw("zone") {
                self.bump();
                return self.err("a schedule's zone is written out, `zone \"Europe/Paris\"`: it is read before there is a run, and so before an input");
            } else if self.is_kw("as") && role.is_none() {
                self.bump();
                role = Some(self.ident()?);
            } else if self.is_kw("in")
                && matches!(self.peek_n(1), Tok::Ident(k) if k == "shift")
                && matches!(self.peek_n(2), Tok::Ident(_))
                && shift.is_none()
            {
                // `in shift pricing`: it moves with the shift.
                self.bump();
                self.bump();
                shift = Some(self.ident()?);
            } else if self.is_kw("overlap")
                && matches!(self.peek_n(1), Tok::Ident(k) if k == "allow")
            {
                self.bump();
                self.bump();
                overlap = true;
            } else if self.is_kw("with")
                && matches!(self.peek_n(1), Tok::Sym("("))
                && inputs.is_empty()
            {
                // `with (segment: "SMEs")`: what the run is given, since
                // nobody is there to give it.
                self.bump();
                let start = self.toks[self.pos].start;
                inputs = self.named_args()?;
                inputs_src = self.src[start..self.toks[self.pos - 1].end].to_string();
            } else {
                break;
            }
        }
        let role = role.ok_or(format!(
            "line {line}: a schedule says who the run is started as: `schedule ... as owner`"
        ))?;
        Ok(Schedule {
            when,
            zone,
            role,
            overlap,
            inputs,
            inputs_src,
            cond,
            cond_src,
            spread,
            late,
            shift,
            at_shift,
            line,
        })
    }

    /// `expose "/sdr" as visitor { describe: "..."  key: SDR_KEY  limit: 60
    /// per minute  origins: ["https://app.example.com"]  wait: 30s }`
    fn expose(&mut self) -> PResult<Expose> {
        let line = self.line();
        self.bump();
        let path = self.string()?;
        self.door("expose", path, line, None)
    }

    /// `route post "/orders/{id}" as visitor { open: yes  body: order }`, in a
    /// workflow: a plain address of the web, answered by what the run returns.
    fn plain_address(&mut self) -> PResult<Route> {
        const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
        let line = self.line();
        self.bump();
        let method = match self.peek() {
            Tok::Ident(m) => m.to_string(),
            _ => String::new(),
        };
        if !METHODS.contains(&method.as_str()) {
            return Err(format!(
                "line {line}: a route says how it is asked, `get`, `post`, `put`, `patch` or `delete`, then its path: `route get \"/orders/{{id}}\" as visitor {{ open: yes }}`"
            ));
        }
        self.bump();
        let path = self.string()?;
        let mut r = Route {
            path: path.clone(),
            ..Default::default()
        };
        let named = format!("{} {path}", method.to_uppercase());
        r.method = method;
        let mut own = RouteOwn::default();
        r.door = self.door("route", named, line, Some(&mut own))?;
        (r.reply, r.body, r.headers, r.scripts) = own;
        // Its own page may post a form back to it.
        r.door.page = r.reply == Reply::Html;
        Ok(r)
    }

    /// What follows the path of an endpoint, or of a route: who its callers
    /// act as, and its settings.
    fn door(
        &mut self,
        word: &str,
        path: String,
        line: usize,
        mut route: Option<&mut RouteOwn>,
    ) -> PResult<Expose> {
        let mut e = Expose {
            path,
            line,
            ..Default::default()
        };
        if !self.eat_kw("as") {
            if let Some((m, p)) = e.path.split_once(' ').filter(|_| route.is_some()) {
                return Err(format!(
                    "line {line}: a route says who its callers act as: `{word} {} \"{p}\" as visitor {{ ... }}`",
                    m.to_lowercase()
                ));
            }
            return Err(format!(
                "line {line}: an endpoint says who its callers act as: `expose \"{}\" as visitor {{ ... }}`",
                e.path
            ));
        }
        e.role = self.ident()?;
        if !self.is_sym("{") {
            if let Some((m, p)) = e.path.split_once(' ').filter(|_| route.is_some()) {
                return Err(format!(
                    "line {line}: a route says who may call it: `{word} {} \"{p}\" as {} {{ key: NAME_OF_A_VARIABLE }}`, or `{{ open: yes }}` for anyone",
                    m.to_lowercase(), e.role
                ));
            }
            return Err(format!(
                "line {line}: an endpoint says who may call it: `expose \"{}\" as {} {{ key: NAME_OF_A_VARIABLE }}`, or `{{ open: yes }}` for anyone",
                e.path, e.role
            ));
        }
        self.bump();
        while !self.is_sym("}") {
            let l = self.line();
            let key = self.ident()?;
            self.expect_sym(":")?;
            match key.as_str() {
                "describe" => e.describe = Some(self.string()?),
                "key" => e.key = Some(self.key_name()?),
                "open" => match self.ident()?.as_str() {
                    "yes" => e.open = true,
                    "no" => e.open = false,
                    _ => return Err(format!("line {l}: `open` is `yes` or `no`")),
                },
                "signed_in" => {
                    const FORM: &str = "`signed_in: \"https://login.example.com\" for \"desk\"`";
                    let told = |p: &mut Self| match p.peek() {
                        Tok::Str(_) => Ok(Told::Text(p.string()?)),
                        Tok::Ident(_) => Ok(Told::Var(p.key_name()?)),
                        _ => Err(format!("line {l}: `signed_in` says where its callers sign in, and for whom their token is, each a text or the NAME of a variable: {FORM}")),
                    };
                    let issuer = told(self)?;
                    if !self.eat_kw("for") {
                        return Err(format!(
                            "line {l}: `signed_in` says for whom the token is, as the sign-in knows this program (its audience): {FORM}"
                        ));
                    }
                    let audience = told(self)?;
                    let tenant = match self.eat_kw("tenant") {
                        true => Some(self.string()?),
                        false => None,
                    };
                    let had = e.signed_in.take().unwrap_or_default();
                    e.signed_in = Some(SignedIn {
                        issuer,
                        audience,
                        tenant,
                        line: l,
                        ..had
                    });
                }
                "claims" => {
                    self.expect_sym("{")?;
                    let mut claims = vec![];
                    while !self.is_sym("}") {
                        let l = self.line();
                        let name = self.ident()?;
                        self.expect_sym(":")?;
                        if self.eat_kw("bearer") {
                            claims.push((name, crate::ast::SignedIn::BEARER.to_string()));
                            self.eat_sym(",");
                            continue;
                        }
                        let Tok::Str(_) = self.peek() else {
                            return Err(format!(
                                "line {l}: `claims` says which claim of the token an input is read from, its name in quotes: `claims: {{ {name}: \"sub\" }}`, or `{name}: bearer` for the token itself, where the input is a `Secret`"
                            ));
                        };
                        claims.push((name, self.string()?));
                        self.eat_sym(",");
                    }
                    self.expect_sym("}")?;
                    e.signed_in.get_or_insert_with(Default::default).claims = claims;
                }
                "introspect" => {
                    let i = self.introspect()?;
                    e.signed_in
                        .get_or_insert_with(Default::default)
                        .introspect = Some(i);
                }
                "limit" => {
                    let Tok::Int(n) = self.bump() else {
                        return Err(format!(
                            "line {l}: `limit` is a number of requests and a time: `limit: 60 per minute`"
                        ));
                    };
                    if !self.eat_kw("per") {
                        return Err(format!(
                            "line {l}: `limit` is a number of requests and a time: `limit: {n} per minute`"
                        ));
                    }
                    e.limit = Some((n, self.ident()?));
                }
                "origins" => {
                    if self.eat_kw("any") {
                        e.origins = vec!["*".to_string()];
                    } else {
                        self.expect_sym("[")?;
                        while !self.is_sym("]") {
                            e.origins.push(self.string()?);
                            self.eat_sym(",");
                        }
                        self.expect_sym("]")?;
                    }
                }
                "wait" => match self.bump() {
                    Tok::Dur(d) => e.wait = Some(d),
                    _ => {
                        return Err(format!(
                            "line {l}: `wait` is a duration: `wait: 30s`"
                        ))
                    }
                },
                "reply" if route.is_some() => {
                    let how = match self.ident().unwrap_or_default().as_str() {
                        "json" => Reply::Json,
                        "html" => Reply::Html,
                        "text" => Reply::Text,
                        _ => return Err(format!(
                            "line {l}: `reply` is `json`, `html` or `text`: how what the run returns is sent"
                        )),
                    };
                    route.iter_mut().for_each(|r| r.0 = how);
                }
                "body" if route.is_some() => {
                    let name = self.ident()?;
                    route.iter_mut().for_each(|r| r.1 = Some(name.clone()));
                }
                "headers" if route.is_some() => {
                    self.expect_sym("{")?;
                    while !self.is_sym("}") {
                        let l = self.line();
                        let name = self.ident()?;
                        self.expect_sym(":")?;
                        let Tok::Str(_) = self.peek() else {
                            return Err(format!(
                                "line {l}: `headers` says from which header an input is read, its name in quotes: `headers: {{ {name}: \"User-Agent\" }}`"
                            ));
                        };
                        let header = self.string()?;
                        route.iter_mut().for_each(|r| r.2.push((name.clone(), header.clone())));
                        self.eat_sym(",");
                    }
                    self.expect_sym("}")?;
                }
                "scripts" if route.is_some() => {
                    let many = self.eat_sym("[");
                    while !self.is_sym("]") {
                        let name = self.ident()?;
                        route.iter_mut().for_each(|r| r.3.push(name.clone()));
                        if !many {
                            break;
                        }
                        self.eat_sym(",");
                    }
                    if many {
                        self.expect_sym("]")?;
                    }
                }
                "streams" => {
                    let many = self.eat_sym("[");
                    while !self.is_sym("]") {
                        let mut name = self.ident()?;
                        if self.eat_sym(".") {
                            name = format!("{name}.{}", self.ident()?);
                        }
                        e.streams.push(name);
                        if !many {
                            break;
                        }
                        self.eat_sym(",");
                    }
                    if many {
                        self.expect_sym("]")?;
                    }
                }
                other if route.is_some() => {
                    return Err(format!(
                        "line {l}: a route takes `describe`, `key`, `signed_in`, `claims`, `introspect`, `open`, `limit`, `origins`, `wait`, `reply`, `streams`, `body`, `headers` and `scripts`, not `{other}`"
                    ))
                }
                "a2a" => e.a2a = self.yes_or_no("a2a", l)?,
                "ag_ui" => e.ag_ui = self.yes_or_no("ag_ui", l)?,
                "mcp" => e.mcp = self.yes_or_no("mcp", l)?,
                "page" if self.is_kw("chat") => {
                    self.bump();
                    (e.page, e.chat) = (true, true);
                    if self.is_sym("{") {
                        e.opens = self.opens(true)?;
                    }
                }
                "page" => {
                    e.page = (self.yes_or_no("page", l))
                        .map_err(|_| format!("line {l}: `page` is `yes`, `no` or `chat`"))?;
                    if e.page && self.is_sym("{") {
                        e.opens = self.opens(false)?;
                    }
                }
                "files" => {
                    let many = self.eat_sym("[");
                    while !self.is_sym("]") {
                        e.files.push(self.string()?);
                        if !many {
                            break;
                        }
                        self.eat_sym(",");
                    }
                    if many {
                        self.expect_sym("]")?;
                    }
                }
                other => {
                    return Err(format!(
                        "line {l}: an endpoint takes `describe`, `key`, `signed_in`, `claims`, `introspect`, `open`, `limit`, `origins`, `wait`, `streams`, `a2a`, `ag_ui`, `mcp`, `page` and `files`, not `{other}`"
                    ))
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(e)
    }

    /// `introspect: { client: DESK_CLIENT  secret: DESK_SECRET  keep: 30s }`
    fn introspect(&mut self) -> PResult<Introspect> {
        const FORM: &str = "`introspect: { client: DESK_CLIENT  secret: DESK_SECRET }`";
        let line = self.line();
        let mut i = Introspect {
            line,
            ..Introspect::default()
        };
        if !self.is_sym("{") {
            return Err(format!(
                "line {line}: `introspect` says as whom the place that gave a token is asked about it: {FORM}"
            ));
        }
        self.bump();
        while !self.is_sym("}") {
            let l = self.line();
            let k = self.ident()?;
            self.expect_sym(":")?;
            let told = |p: &mut Self| match p.peek() {
                Tok::Str(_) => p.string().map(Told::Text),
                _ => p.key_name().map(Told::Var),
            };
            match k.as_str() {
                "client" => i.client = told(self)?,
                "at" => i.at = Some(told(self)?),
                "secret" if matches!(self.peek(), Tok::Str(_)) => return Err(format!(
                    "line {l}: `secret` is the NAME of the variable that holds it, without quotes (`secret: DESK_SECRET`): the secret itself is never written in a program"
                )),
                "secret" => i.secret = self.key_name()?,
                "keep" => {
                    i.keep = Some(match self.bump() {
                        Tok::Dur(d) => d,
                        _ => return Err(format!(
                            "line {l}: `keep` is a duration, how long an answer about a token holds: `keep: 30s`, or `0s` to ask at each request"
                        )),
                    })
                }
                other => return Err(format!(
                    "line {l}: `introspect` takes `client`, `secret`, `at` and `keep`, not `{other}`"
                )),
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(i)
    }

    fn yes_or_no(&mut self, setting: &str, l: usize) -> PResult<bool> {
        let said = self.ident().unwrap_or_default();
        match said.as_str() {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err(format!("line {l}: `{setting}` is `yes` or `no`")),
        }
    }

    /// `webhook "/github" from github key GITHUB_SECRET as robot { on
    /// "pull_request" p: PullEvent where p.action == "opened" emit
    /// pr_opened(p.pull_request) }`, at the top of a file.
    #[inline(never)]
    fn webhook(&mut self) -> PResult<Webhook> {
        const FORM: &str =
            "`webhook \"/github\" from github key GITHUB_SECRET as robot { on \"issues\" i: IssueEvent emit issue_changed(i) }`";
        let line = self.line();
        self.bump();
        let path = self.string()?;
        let (mut from, mut header, mut key, mut role) = (None, String::new(), None, None);
        while !self.is_sym("{") {
            if self.is_kw("from") && from.is_none() {
                self.bump();
                let who = self.ident()?;
                if matches!(who.as_str(), "header" | "token") {
                    if !matches!(self.peek(), Tok::Str(_)) {
                        return Err(format!(
                            "line {}: {}",
                            self.line(),
                            match who.as_str() {
                                "header" => "`from header` names the header the signature is in: `from header \"X-Acme-Signature\"`",
                                _ => "`from token` names the header the key itself is in: `from token \"X-Gitlab-Token\"`",
                            }
                        ));
                    }
                    header = self.string()?;
                }
                from = Some(who);
            } else if self.is_kw("key") && key.is_none() {
                self.bump();
                self.eat_sym(":");
                key = Some(self.key_name()?);
            } else if self.is_kw("as") && role.is_none() {
                self.bump();
                role = Some(self.ident()?);
            } else {
                return Err(format!(
                    "line {}: a webhook says who calls, the variable that holds their key, and as whom the program hears it: {FORM}",
                    self.line()
                ));
            }
        }
        let (Some(from), Some(key), Some(role)) = (from, key, role) else {
            return Err(format!(
                "line {line}: a webhook says who calls (`from`), the variable that holds their key (`key`), and as whom the program hears it (`as`): {FORM}"
            ));
        };
        let mut h = Webhook {
            path,
            from,
            header,
            event: None,
            id: None,
            key,
            role,
            verify: None,
            heard: None,
            trail: false,
            lines: vec![],
            line,
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let l = self.line();
            if self.is_kw("event") && h.event.is_none() {
                self.bump();
                self.expect_sym(":")?;
                h.event = Some(self.string()?);
            } else if self.is_kw("id") && h.id.is_none() {
                self.bump();
                self.expect_sym(":")?;
                h.id = Some(self.string()?);
            } else if self.is_kw("verify") && h.verify.is_none() {
                self.bump();
                self.expect_sym(":")?;
                h.verify = Some(self.key_name()?);
            } else if self.setting("trail")? {
                h.trail = self.trail_shared(l, &format!("webhook \"{}\"", h.path))?;
            } else if self.eat_kw("on") {
                h.lines.push(self.heard(l)?);
            } else {
                return Err(format!(
                    "line {l}: a webhook holds the events it hears: `on \"issues\" i: IssueEvent emit issue_changed(i)`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(h)
    }

    /// `signal order_placed(Order { ... }) { source: "..." }`, in a test.
    fn signal_said(&mut self, line: usize) -> PResult<Emit> {
        self.bump();
        let signal = self.ident()?;
        let value = self.one_value(&format!("signal {signal}"))?;
        if self.is_kw("as") {
            return self.stop(&format!(
                "a test says no role with a signal: `signal {signal}(...)` is enough, and who hears it is written where it is waited for"
            ));
        }
        let said = self.said_of_it(&signal)?;
        Ok(Emit {
            signal,
            value,
            said,
            sent: None,
            line,
            num: 0,
            def: 0,
        })
    }

    /// `events shop { url: EVENTS_URL  key: EVENTS_KEY  source: "https://..."
    /// send order_placed as "com.example.order.placed" }`.
    fn events_out(&mut self) -> PResult<(EventsDecl, Vec<Webhook>)> {
        fn fixed(what: &str, k: &str, said: &str, line: usize, else_: &str) -> PResult<()> {
            match said.contains(['{', '}']) {
                false => Ok(()),
                true => Err(format!(
                    "line {line}: {what}: the `{k}` of its events is \"{said}\", the same for each, and nothing is filled in: {else_}"
                )),
            }
        }
        const FORM: &str = "`events shop { url: EVENTS_URL  key: EVENTS_KEY  source: \"https://shop.example\"  send order_placed }`";
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        let what = format!("events {name}");
        let mut d = EventsDecl {
            name,
            url: None,
            url_var: None,
            key: None,
            header: None,
            door: None,
            source: String::new(),
            form: Form::Whole,
            document: None,
            own_ids: false,
            trail: false,
            group: None,
            subscribe: vec![],
            data: None,
            registry: None,
            registry_var: None,
            sends: vec![],
            hears: 0,
            line,
        };
        let mut hears = vec![];
        let mut operations = vec![];
        let mut door = Endpoint {
            name: format!("events {}", d.name),
            line,
            ..Default::default()
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let l = self.line();
            if self.signs_in(&mut door)? {
                if d.door.is_some() {
                    return Err(format!(
                        "line {l}: {what} signs in twice: it is signed in to in one way"
                    ));
                }
                d.door = Some(Box::new(door.clone()));
            } else if self.setting("url")? {
                (d.url, d.url_var) = match self.peek() {
                    // A broker's: `mqtt://`, `kafka://`.
                    Tok::Str(s) if crate::broker::kind_of(s).is_some() => self.place(&what)?,
                    Tok::Str(s)
                        if s.contains("://")
                            && !["http://", "https://"].iter().any(|h| s.starts_with(h)) =>
                    {
                        let of = s.split("://").next().unwrap_or("");
                        return self.stop(&format!("{what}: `{of}://` is no address events are sent to: they go to a service over `https`, or to a message broker, by {}", crate::broker::NAMES));
                    }
                    _ => self.address(&what)?,
                };
            } else if self.setting("key")? {
                if self.is_kw("per") && self.is_kw_at(1, "run") {
                    return Err(format!(
                        "line {l}: {what}: `key: per run`: what a run says is sent once the run went on, or is over, and its keys are gone by then. An `api` is asked with a key of the run: a `tool` of one can send it"
                    ));
                }
                d.key = Some(self.key_name()?);
            } else if self.setting("group")? {
                d.group = Some(self.string()?);
            } else if self.setting("subscribe")? {
                let several = self.eat_sym("[");
                while !(several && self.is_sym("]")) {
                    let s = self.raw_string()?;
                    if s.contains(['{', '}']) {
                        return Err(format!(
                            "line {l}: {what}: `subscribe` is said as it stands, and nothing is filled in. Between `r\"\"\"` and `\"\"\"`, braces and quotes are its own: `subscribe: r\"\"\"{{\"op\": \"subscribe\"}}\"\"\"`"
                        ));
                    }
                    (d.subscribe).push(s.replace(OPEN, "{").replace(CLOSE, "}"));
                    if !several {
                        break;
                    }
                    self.eat_sym(",");
                }
                if several {
                    self.expect_sym("]")?;
                }
            } else if self.setting("header")? {
                d.header = Some(self.string()?);
            } else if self.setting("registry")? {
                (d.registry, d.registry_var) = self.address(&what)?;
            } else if self.setting("data")? {
                use crate::coded::Sort;
                d.data = match self.ident()?.as_str() {
                    "json" => None,
                    "avro" => Some(Sort::Avro),
                    "protobuf" => Some(Sort::Protobuf),
                    other => {
                        return Err(format!(
                            "line {l}: {what}: `data` is `json`, `avro` or `protobuf`: what the value of a message is written in, not `{other}`"
                        ))
                    }
                };
            } else if self.setting("source")? {
                d.source = self.string()?;
                fixed(&what, "source", &d.source, l, "a signal says one of its own: `emit order_placed(o) { source: \"https://shop.example/tills/{o.till}\" }`")?;
            } else if self.setting("ids")? {
                d.own_ids = match self.ident()?.as_str() {
                    "own" => true,
                    "whole" => false,
                    other => {
                        return Err(format!(
                            "line {l}: {what}: `ids` is `whole` (the signal's name before the id it was given: `order_placed/A-17`) or `own` (`A-17`, where no two signals of one source are given the same), not `{other}`"
                        ))
                    }
                };
            } else if self.setting("trail")? {
                d.trail = self.trail_shared(l, &what)?;
            } else if self.setting("form")? {
                d.form = match self.ident()?.as_str() {
                    "headers" => Form::Headers,
                    "whole" => Form::Whole,
                    "plain" => Form::Plain,
                    other => {
                        return Err(format!(
                            "line {l}: {what}: `form` is `whole` (all of the event in the body), `headers` (its attributes as `ce-` headers, its value as the body) or `plain` (its value alone, no CloudEvent), not `{other}`"
                        ))
                    }
                };
            } else if self.setting("asyncapi")? {
                if d.document.as_ref().is_some_and(|x| !x.path.is_empty()) {
                    return Err(format!("line {l}: {what} has two `asyncapi`"));
                }
                let of = d.document.get_or_insert_with(Default::default);
                of.path = self.document()?;
                of.line = l;
                if !crate::documents::is_address(&of.path) {
                    fixed(
                        &what,
                        "asyncapi",
                        &of.path,
                        l,
                        "it names a file of the program, or an address",
                    )?;
                }
            } else if self.setting("server")? {
                let name = self.string()?;
                let mut vars = vec![];
                if self.eat_sym("{") {
                    while !self.is_sym("}") {
                        let n = self.ident()?;
                        self.expect_sym(":")?;
                        vars.push((n, self.string()?));
                        self.eat_sym(",");
                    }
                    self.expect_sym("}")?;
                }
                d.document.get_or_insert_with(Default::default).server = Some((name, vars));
            } else if self.is_kw("send") {
                self.bump();
                loop {
                    let l = self.line();
                    let signal = self.ident()?;
                    let bind = match (
                        self.peek(),
                        ["as", "to", "headers"].iter().any(|w| self.is_kw_at(1, w)),
                    ) {
                        (Tok::Ident(_), true) => Some(self.ident()?),
                        _ => None,
                    };
                    let kind = match self.eat_kw("as") {
                        true => Some(self.string()?),
                        false => None,
                    };
                    if let Some(k) = &kind {
                        fixed(&what, "type", k, l, "what differs from one to the next is of the value, or stands in the `subject` or the `attributes` of the signal")?;
                    }
                    let to = match self.eat_kw("to") {
                        true if self.is_kw("operation") => {
                            let at = crate::asyncapi::Line::Send(d.sends.len());
                            let one = self.operation(at)?;
                            operations.push(one);
                            None
                        }
                        true if matches!(self.peek(), Tok::Str(_)) => {
                            let to = self.expr()?;
                            if !matches!(to, Expr::Lit(_) | Expr::Str(_)) {
                                return Err(format!(
                                    "line {l}: `to` is one text, with what differs in it: `to \"orders/{{o.id}}\"`"
                                ));
                            }
                            Some(to)
                        }
                        true => {
                            return self.stop(&format!(
                                "`to` says the topic, the queue or the subject on the broker, between quotes: `send {signal} to \"orders/placed\"`"
                            ))
                        }
                        false => None,
                    };
                    let mut headers = vec![];
                    if self.is_kw("headers") && matches!(self.peek_n(1), Tok::Sym("{")) {
                        self.bump();
                        self.bump();
                        while !self.is_sym("}") {
                            let n = self.string()?;
                            self.expect_sym(":")?;
                            headers.push((n, self.expr()?));
                            self.eat_sym(",");
                        }
                        self.expect_sym("}")?;
                    }
                    d.sends.push(Sends {
                        signal,
                        bind,
                        kind,
                        to,
                        headers,
                        line: l,
                    });
                    if !self.eat_sym(",") {
                        break;
                    }
                }
            } else if self.is_kw("hear") {
                let (h, of) = self.hear(&d.name, d.hears)?;
                hears.push(h);
                operations.extend(of);
                d.hears += 1;
            } else {
                return Err(format!(
                    "line {l}: {what} says where the program's signals go besides, and which: {FORM}; of a message broker, also what it hears: `hear \"parcels/#\" as carrier {{ on any p: Parcel emit parcel_arrived(p) }}`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        if let Some(of) = d.document.as_ref().filter(|x| x.path.is_empty()) {
            let name = of.server.as_ref().map_or("", |(n, _)| n);
            return Err(format!("line {line}: {what}: `server: \"{name}\"` is one of an AsyncAPI document, and none is named: `asyncapi: \"shop.yaml\"`"));
        }
        if let Some(one) = operations.first().filter(|_| d.document.is_none()) {
            return Err(format!("line {}: {what}: `operation \"{}\"` is one of an AsyncAPI document, and none is named: `asyncapi: \"shop.yaml\"`", one.line, one.name));
        }
        if let Some(of) = &mut d.document {
            of.operations = operations;
        }
        if d.url.is_none() && d.url_var.is_none() && d.document.is_none() {
            return Err(format!("line {line}: {what} says where they go: {FORM}"));
        }
        hears.iter_mut().for_each(|h| h.trail = d.trail);
        Ok((d, hears))
    }

    /// `trail: shared`, once its name is read.
    fn trail_shared(&mut self, l: usize, what: &str) -> PResult<bool> {
        match self.ident()?.as_str() {
            "shared" => Ok(true),
            other => Err(format!(
                "line {l}: {what}: `trail` is `shared` (an event says where its signal has been, `received(o).trail`, and one that comes goes on from there), or left out, not `{other}`"
            )),
        }
    }

    /// `hear "parcels/#" as carrier { on "com.carrier.parcel" p: Parcel emit
    /// parcel_arrived(p) }`, in an `events` block.
    fn hear(
        &mut self,
        block: &str,
        count: usize,
    ) -> PResult<(Webhook, Option<crate::asyncapi::Named>)> {
        const FORM: &str =
            "`hear \"parcels/#\" as carrier { on any p: Parcel emit parcel_arrived(p) }`";
        let line = self.line();
        self.bump();
        let mut topics = vec![];
        let operation = match self.is_kw("operation") {
            true => Some(self.operation(crate::asyncapi::Line::Hear(count))?),
            false => None,
        };
        while operation.is_none() {
            if !matches!(self.peek(), Tok::Str(_)) {
                return self.stop(&format!(
                    "`hear` names the topic, the queue or the subject, between quotes, and as whom the program hears it: {FORM}"
                ));
            }
            topics.push(self.string()?);
            if !self.eat_sym(",") {
                break;
            }
        }
        if let Some(t) = topics.iter().find(|t| t.contains(['{', '}'])) {
            return Err(format!(
                "line {line}: `hear \"{t}\"`: what is heard is the same for as long as the server runs, and nothing is filled in; a part that differs is `+` or `#` (MQTT), `*` or `>` (NATS), `*` or `#` (RabbitMQ)"
            ));
        }
        if !self.eat_kw("as") {
            return self.stop(&format!("`hear` says as whom the program hears it: {FORM}"));
        }
        let role = self.ident()?;
        let named: Vec<String> = topics.iter().map(|t| format!("\"{t}\"")).collect();
        let named = match &operation {
            Some(o) => format!("operation \"{}\"", o.name),
            None => named.join(", "),
        };
        let mut h = Webhook {
            // (No address of the server begins so.)
            path: format!("{block}, hear {named}"),
            from: crate::webhook::BROKER.into(),
            header: String::new(),
            event: None,
            id: None,
            key: String::new(),
            role,
            verify: None,
            trail: false,
            heard: Some(Hears {
                block: block.to_string(),
                topics,
            }),
            lines: vec![],
            line,
        };
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let l = self.line();
            if !self.eat_kw("on") {
                return Err(format!(
                    "line {l}: `hear` holds the events it hears: `on \"com.carrier.parcel\" p: Parcel emit parcel_arrived(p)`, or `on any`"
                ));
            }
            h.lines.push(self.heard(l)?);
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok((h, operation))
    }

    /// `operation "placeOrder" { city: o.city }`: a place by what the document
    /// of the broker calls it, and what fills in its address.
    fn operation(&mut self, of: crate::asyncapi::Line) -> PResult<crate::asyncapi::Named> {
        let line = self.line();
        self.bump();
        if !matches!(self.peek(), Tok::Str(_)) {
            return self.stop("`operation` is named between quotes, as the AsyncAPI document of the block names it: `operation \"placeOrder\"`");
        }
        let name = self.string()?;
        let hears = matches!(of, crate::asyncapi::Line::Hear(_));
        let mut given: Vec<(String, Expr)> = vec![];
        // (After `hear` it stands before `as`, and never before what is heard.)
        if self.eat_sym("{") {
            while !self.is_sym("}") {
                let l = self.line();
                let k = match self.peek() {
                    Tok::Str(_) => self.string()?,
                    _ => self.ident()?,
                };
                self.expect_sym(":")?;
                let v = self.expr()?;
                let v = crate::bus::fixed(&v).map_or(v, |s| Expr::Lit(Value::String(s)));
                if hears && !matches!(v, Expr::Lit(_)) {
                    return Err(format!("line {l}: `hear operation \"{name}\"`: `{k}` is a text between quotes: what is heard is the same for as long as the server runs"));
                }
                if given.iter().any(|(x, _)| *x == k) {
                    return Err(format!(
                        "line {l}: `operation \"{name}\"`: `{k}` is given twice"
                    ));
                }
                given.push((k, v));
                self.eat_sym(",");
            }
            self.expect_sym("}")?;
        }
        Ok(crate::asyncapi::Named {
            name,
            of,
            given,
            line,
        })
    }

    /// One line of a `webhook`, after its `on`.
    fn heard(&mut self, line: usize) -> PResult<Heard> {
        let mut events = vec![];
        if !self.eat_kw("any") {
            loop {
                if !matches!(self.peek(), Tok::Str(_)) {
                    return Err(format!(
                        "line {line}: `on` names the event as the service does, between quotes, or `any`: `on \"issues\" i: IssueEvent emit issue_changed(i)`"
                    ));
                }
                events.push(self.string()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
        }
        let bind = self.ident()?;
        self.expect_sym(":")?;
        let ty = self.ty()?;
        let cond = if self.eat_kw("where") {
            Some(self.expr_src()?)
        } else {
            None
        };
        if !self.eat_kw("emit") {
            return Err(format!(
                "line {line}: a webhook says a signal for what it hears: `on \"issues\" {bind}: ... emit issue_changed({bind})`"
            ));
        }
        let signal = self.ident()?;
        self.expect_sym("(")?;
        let value = self.expr()?;
        self.expect_sym(")")?;
        let said = self.said_of_it(&signal)?;
        Ok(Heard {
            events,
            bind,
            ty,
            cond,
            signal,
            value,
            said,
            line,
        })
    }

    fn body(&mut self) -> PResult<Body> {
        let around = self.persons.clone();
        // What one workflow skips is no matter of the next one.
        let gone = self.gone.clone();
        let read = self.body_of();
        self.persons = around;
        self.gone = gone;
        read
    }

    fn body_of(&mut self) -> PResult<Body> {
        let mut b = Body::default();
        let mut n = 0usize;
        let mut frame = String::new();
        let mut held = None;
        let began = self.line();
        while !self.is_sym("}") {
            let (at, steps_before) = (self.pos, b.steps.len());
            if self.setting("label")? {
                b.label = Some(self.label()?);
            } else if self.marks(&mut b.marks)? {
                // `version: "2.0.0"  tags: ["eu"]  metadata: { team: "pay" }`
            } else if self.is_kw("person") && matches!(self.peek_n(1), Tok::Sym(":")) {
                // `person: clerk(handler)`: whom each `ask clerk` of it is
                // for that names nobody.
                let line = self.line();
                self.bump();
                self.bump();
                let role = self.ident()?;
                let people = self.asked_of(&role)?;
                if people.is_empty() {
                    return Err(format!(
                        "line {line}: `person` says who, in brackets: `person: {role}(handler)`"
                    ));
                }
                // One written in place has those of the one around it, but
                // where it says so itself.
                match self.persons.iter().position(|(r, ..)| *r == role) {
                    Some(i) if self.persons[i].2 >= began => {
                        return Err(format!("line {line}: `person: {role}(...)` is said twice"));
                    }
                    Some(i) => self.persons[i] = (role, people, line),
                    None => self.persons.push((role, people, line)),
                }
            } else if self.is_kw("agent") && matches!(self.peek_n(1), Tok::Sym(":")) {
                let line = self.line();
                self.bump();
                self.bump();
                if !b.agents.is_empty() {
                    return Err(format!(
                        "line {line}: a workflow names its agents once: `agent: name`, or `agents: [first, other]` for several"
                    ));
                }
                b.agents.push(self.agent_ref()?);
            } else if self.is_kw("agents") && matches!(self.peek_n(1), Tok::Sym(":")) {
                // `agents: [small(company), senior]`: several, each with what
                // it is given. The first performs the tasks that name none.
                let line = self.line();
                self.bump();
                self.bump();
                if !b.agents.is_empty() {
                    return Err(format!(
                        "line {line}: a workflow names its agents once: `agent: name`, or `agents: [first, other]` for several"
                    ));
                }
                self.expect_sym("[")?;
                while !self.is_sym("]") {
                    b.agents.push(self.agent_ref()?);
                    self.eat_sym(",");
                }
                self.expect_sym("]")?;
                if b.agents.is_empty() {
                    return Err(format!(
                        "line {line}: `agents: []` names nobody: list the agents that work here, the first being the one tasks get unless they say `by:`"
                    ));
                }
            } else if self.setting("system")? {
                let l = self.line();
                b.system = Some(self.system_text(l)?);
            } else if self.setting("autonomy")? {
                b.autonomy = Some(self.autonomy()?);
            } else if self.is_kw("budget") && matches!(self.peek_n(1), Tok::Sym("{")) {
                self.bump();
                b.budget = Some(self.budget()?);
            } else if self.is_kw("schedule")
                && matches!(self.peek_n(1), Tok::Ident(k) if matches!(k.as_str(), "cron" | "every" | "after" | "at" | "shift"))
            {
                b.schedules.push(self.schedule()?);
            } else if self.is_kw("notes") && matches!(self.peek_n(1), Tok::Sym("{")) {
                b.notes.extend(self.notes_block()?);
            } else if self.setting("conversation")? {
                let line = self.toks[self.pos - 2].line;
                if b.conversation.is_some() {
                    return Err(format!(
                        "line {line}: a workflow shares one conversation: it says `conversation:` once"
                    ));
                }
                b.conversation = Some(self.shares(line)?);
            } else if self.is_kw("one") && self.is_kw_at(1, "per") {
                let line = self.line();
                self.bump();
                self.bump();
                let (on, src) = self.expr_src()?;
                if b.one_per.is_some() {
                    return Err(format!(
                        "line {line}: a workflow says once what its runs are of: `one per {src}`"
                    ));
                }
                b.one_per = Some(OnePer { on, src, line });
            } else if self.is_kw("require") && !matches!(self.peek_n(1), Tok::Sym(":" | "=")) {
                let line = self.line();
                if !b.steps.is_empty() {
                    return Err(format!(
                        "line {line}: a workflow's `require` stands above its steps, with its settings: it is looked at before a run begins. Within a run, `ensure n > 0 else \"...\"` holds it to a condition"
                    ));
                }
                self.bump();
                let (on, src) = self.expr_src()?;
                if !self.eat_kw("else") {
                    if let Some(why) = self.after_value() {
                        return self.stop(why);
                    }
                    return Err(format!(
                        "line {line}: a `require` says what is told to whoever gave inputs that do not meet it: `require {src} else \"...\"`"
                    ));
                }
                let says = self.expr()?;
                b.requires.push(Require {
                    on,
                    src,
                    says,
                    line,
                });
            } else if self.is_kw("holds") && matches!(self.peek_n(1), Tok::Sym(":")) {
                self.bump();
                return self.stop("what a workflow holds is said with no `:`, as a `hold` is: `holds account(id), prices shared within 10m`");
            } else if self.is_kw("holds") && matches!(self.peek_n(1), Tok::Ident(_)) {
                // `holds account(id)`: a `hold` around all of its steps.
                let line = self.line();
                self.bump();
                if held.is_some() {
                    return Err(format!(
                        "line {line}: a workflow says once what it holds: `holds account(id), prices shared`"
                    ));
                }
                if !b.steps.is_empty() {
                    return Err(format!(
                        "line {line}: `holds` stands above the steps, which are all played while the lock is held; for some of them only, `hold account(id) {{ ... }}`"
                    ));
                }
                let (on, within, who) = self.locks_asked(line)?;
                if self.is_sym("{") {
                    return self.stop("`holds account(id)` is for the whole workflow, and has no steps of its own; for some of its steps, `hold account(id) { ... }`");
                }
                if self.is_kw("else") {
                    return self.stop("a workflow that `holds` a lock waits for it, or fails where `within` is over; to do something else then, `hold account(id) within 10m { ... } else { ... }` around its steps");
                }
                held = Some((at, next_num(&mut n), on, within, who, line));
            } else if self.is_kw("depth")
                && matches!(self.peek_n(1), Tok::Sym(":"))
                && matches!(self.peek_n(2), Tok::Int(_))
            {
                let line = self.line();
                self.bump();
                self.bump();
                let Tok::Int(n) = self.bump() else {
                    unreachable!("looked at above")
                };
                if b.depth.is_some() {
                    return Err(format!(
                        "line {line}: a workflow says once how deep it goes"
                    ));
                }
                let most = crate::deep::MOST;
                if n < 2 || n > most as i64 {
                    return Err(format!(
                        "line {line}: `depth` is from 2 to {most}: how many of the workflow may stand inside one another, itself counted"
                    ));
                }
                b.depth = Some((n as usize, line));
            } else if self.is_kw("shows") && matches!(self.peek_n(1), Tok::Ident(_)) {
                let line = self.line();
                self.bump();
                let ty = self.ty()?;
                if b.shows.is_some() {
                    return Err(format!(
                        "line {line}: a workflow says once what its runs show: `shows {}`",
                        crate::expr::type_name(&ty)
                    ));
                }
                b.shows = Some((ty, line));
            } else if self.is_kw("expose") && matches!(self.peek_n(1), Tok::Str(_)) {
                b.exposes.push(self.expose()?);
            } else if self.is_kw("route")
                && (matches!(self.peek_n(1), Tok::Str(_))
                    || matches!(self.peek_n(2), Tok::Str(_))
                        && matches!(self.peek_n(1), Tok::Ident(_)))
            {
                b.routes.push(self.plain_address()?);
            } else if self.is_kw("access") && matches!(self.peek_n(1), Tok::Sym("{")) {
                b.access = Some(self.access()?);
            } else if self.is_kw("calls") && matches!(self.peek_n(1), Tok::Sym("{")) {
                let line = self.line();
                self.bump();
                self.bump();
                if b.calls.is_some() {
                    return Err(format!("line {line}: a workflow has `calls` once"));
                }
                let (on_fail, within, quiet) = self.call_policy("calls", "", line, None)?;
                if on_fail.as_deref().is_some_and(crate::failure::skips) {
                    return Err(format!(
                        "line {line}: `calls`: `skip` goes on without the answer, and each `call` says for itself whether it can (its type is `Text?` then): write it between that call's own braces"
                    ));
                }
                b.calls = Some(Calls {
                    on_fail,
                    within,
                    quiet,
                    line,
                });
            } else if self.is_kw("before") || self.is_kw("after") {
                let before = self.bump() == Tok::Ident("before".into());
                let target = match self.ident()?.as_str() {
                    "task" => Target::Task,
                    "workflow" => Target::Workflow,
                    other => {
                        self.pos -= 1;
                        let word = if before { "before" } else { "after" };
                        let kind = match crate::around::KINDS.contains(&other) {
                            true => other,
                            false => "call",
                        };
                        return self.stop(&format!(
                            "`{word}` is said of a `task` or of the `workflow`, and tells of it (`{word} task {{ log started }}`). Steps of your own, {word} each step of a kind, stand in an `around`: `around {kind} {{ run told(step.name)  proceed }}`"
                        ));
                    }
                };
                let acts = self.actions_block()?;
                b.hooks.push(if before {
                    Hook::Before(target, acts)
                } else {
                    Hook::After(target, acts)
                });
            } else if self.arounds(0) {
                b.arounds.push(self.around()?);
            } else if self.is_kw("when") && !matches!(self.peek_n(1), Tok::Sym(":" | "=")) {
                let line = self.line();
                self.bump();
                let l = self.when_listen(true, line)?;
                b.when_listens.push(l);
            } else if self.is_kw("on") {
                let line = self.line();
                if self.is_kw_at(1, "fail") {
                    if let Some(meant) = self.of_that_step(b.steps.last()) {
                        return self.stop(&meant);
                    }
                }
                self.bump();
                if self.eat_kw("fail") {
                    let said = self.fail_block()?;
                    // One list holds a workflow's whole `on fail`: the kinds
                    // join the hook already there. A second plain block is a
                    // hook of its own, as it always was.
                    let last = b.hooks.iter_mut().rev().find_map(|h| match h {
                        Hook::OnFail(l, _) => Some(l),
                        _ => None,
                    });
                    let one_more = matches!(said, FailSection::One(None, _));
                    match last {
                        Some(list) if !one_more || crate::failure::plain(list).is_empty() => {
                            crate::failure::join(list, said)
                                .map_err(|m| format!("line {line}: this workflow has {m}"))?
                        }
                        _ => {
                            let mut list = vec![];
                            crate::failure::join(&mut list, said)
                                .map_err(|m| format!("line {line}: {m}"))?;
                            b.hooks.push(Hook::OnFail(list, line));
                        }
                    }
                } else if self.eat_kw("error") {
                    b.hooks.push(Hook::OnError(self.actions_block()?));
                } else if self.eat_kw("cancel") {
                    b.hooks.push(Hook::OnCancel(self.actions_block()?));
                } else if self.eat_kw("finalize") {
                    b.hooks.push(Hook::OnFinalize(self.actions_block()?));
                } else if self.eat_kw("change") {
                    let l = self.when_listen(false, line)?;
                    b.when_listens.push(l);
                } else if self.eat_kw("ready") {
                    let queue = self.ident()?;
                    self.expect_kw("as")?;
                    let role = self.ident()?;
                    let (mut ahead, mut skip) = (false, None);
                    loop {
                        if !ahead && self.eat_kw("ahead") {
                            ahead = true;
                        } else if skip.is_none() && self.eat_kw("skip") {
                            let name = self.ident()?;
                            self.expect_kw("when")?;
                            let (e, src) = self.expr_src()?;
                            skip = Some((name, e, src));
                        } else if self.is_kw("where") {
                            return self.stop(&format!(
                                "`on ready {queue} as {role}` says which items it does not begin for: `on ready {queue} as {role} skip x when x.kind != \"letter\"`"
                            ));
                        } else {
                            break;
                        }
                    }
                    b.ready_listens.push(ReadyListen {
                        queue,
                        role,
                        skip,
                        ahead,
                        line,
                    });
                } else if self.eat_kw("signal") {
                    let signal = self.ident()?;
                    // `and order_paid where p.order == o.id within 3d`: one run
                    // for one of each.
                    let (mut and, mut joins, mut within) = (vec![], None, None);
                    while self.eat_kw("and") {
                        and.push(self.ident()?);
                    }
                    loop {
                        if self.is_kw("where") && joins.is_none() && !and.is_empty() {
                            self.bump();
                            joins = Some(self.expr_src()?);
                        } else if self.is_kw("within")
                            && matches!(self.peek_n(1), Tok::Dur(_))
                            && within.is_none()
                            && !and.is_empty()
                        {
                            self.bump();
                            let Tok::Dur(d) = self.bump() else {
                                continue;
                            };
                            within = Some(d);
                        } else {
                            break;
                        }
                    }
                    if !self.is_kw("as") {
                        return self.stop(&format!(
                            "`on signal {signal}` says as whom the run is begun, and what it does not hear: `on signal {signal} as owner skip s when s.amount < 10`"
                        ));
                    }
                    self.expect_kw("as")?;
                    let role = self.ident()?;
                    let (mut gather, mut cap, mut skip, mut urgent) = (None, None, None, None);
                    let mut enough = None;
                    // `gather 2m until rs.len >= 9`, `at most 6 per hour`, `skip r when ...`,
                    // `urgent r when ...`, in any order, each once.
                    loop {
                        if self.is_kw("gather") && gather.is_none() {
                            self.bump();
                            let Tok::Dur(d) = self.bump() else {
                                return Err(format!(
                                    "line {line}: `gather` takes a duration, and may say what is enough before it is over: `gather 2m`, `gather 1d until all.len >= 100`"
                                ));
                            };
                            if !crate::expr::duration_ms(&d)
                                .is_some_and(|ms| (1_000..=86_400_000).contains(&ms))
                            {
                                return Err(format!(
                                    "line {line}: `gather` takes from 1s to 1d (`gather 2m`)"
                                ));
                            }
                            gather = Some(d);
                            if self.eat_kw("until") {
                                enough = Some(self.expr_src()?);
                            }
                        } else if self.is_kw("at")
                            && matches!(self.peek_n(1), Tok::Ident(k) if k == "most")
                            && cap.is_none()
                        {
                            self.bump();
                            self.bump();
                            let n = self.int()?;
                            if n < 1 || !self.eat_kw("per") || !self.eat_kw("hour") {
                                return Err(format!(
                                    "line {line}: `at most` takes a number of runs an hour, at least 1: `at most 6 per hour`"
                                ));
                            }
                            cap = Some(n);
                        } else if self.is_kw("skip") && skip.is_none() {
                            self.bump();
                            let name = self.ident()?;
                            self.expect_kw("when")?;
                            let (e, src) = self.expr_src()?;
                            skip = Some((name, e, src));
                        } else if self.is_kw("urgent")
                            && urgent.is_none()
                            && matches!(self.peek_n(1), Tok::Ident(_))
                        {
                            self.bump();
                            let name = self.ident()?;
                            self.expect_kw("when")?;
                            let (e, src) = self.expr_src()?;
                            urgent = Some((name, e, src));
                        } else {
                            break;
                        }
                    }
                    b.listens.push(Listen {
                        signal,
                        and,
                        joins,
                        within,
                        role,
                        gather,
                        enough,
                        cap,
                        skip,
                        urgent,
                        line,
                    });
                } else {
                    self.expect_kw("event")?;
                    let name = self.dotted()?;
                    b.hooks.push(Hook::OnEvent(name, self.actions_block()?));
                }
            } else if self.eat_kw("gate") {
                self.expect_kw("tool_call")?;
                let pattern = self.dotted()?;
                self.expect_sym("{")?;
                self.expect_kw("require")?;
                let (e, src) = self.expr_src()?;
                self.expect_sym("}")?;
                b.hooks.push(Hook::Gate(pattern, e, src));
            } else {
                b.steps.push(self.step(&mut n)?);
                puts_back(&mut b.steps)?;
                b.steps.append(&mut self.queued);
            }
            // Whatever was just read and is not a step frames the steps,
            // but for what is said of the workflow and changes nothing.
            let aside = self.aside.last().is_some_and(|r| r.start == at);
            if b.steps.len() == steps_before && !aside {
                frame.push_str(&self.fingerprint_range(at, self.pos).to_string());
                frame.push(' ');
            }
        }
        b.frame = crate::journal::key_of(&[&frame]);
        if let Some((at, num, on, within, who, line)) = held {
            if b.steps.is_empty() {
                return Err(format!(
                    "line {line}: `holds {}` and no step to play while it is held",
                    on[0].lock
                ));
            }
            b.steps = vec![Step::Hold(Hold {
                bind: None,
                whole: false,
                on,
                within,
                who,
                steps: std::mem::take(&mut b.steps),
                els: None,
                line,
                else_line: 0,
                num,
                def: self.fingerprint(at),
            })];
        }
        if let Some(calls) = &b.calls {
            if !calls.give(&mut b.steps) {
                return Err(format!(
                    "line {}: {CALLS_NONE} (a tool an agent calls is given its time where it is declared, `within`, and a task tried again by its `on fail`)",
                    calls.line
                ));
            }
        }
        Ok(b)
    }

    fn autonomy(&mut self) -> PResult<Autonomy> {
        match self.ident()?.as_str() {
            "auto" => Ok(Autonomy::Auto),
            "notify" => Ok(Autonomy::Notify),
            "ask" => Ok(Autonomy::Ask),
            _ => self.err("autonomy is `auto`, `notify` or `ask`"),
        }
    }

    fn budget(&mut self) -> PResult<Budget> {
        self.expect_sym("{")?;
        let mut b = Budget::default();
        while !self.is_sym("}") {
            let at = self.pos;
            let key = self.ident()?;
            if [
                "money", "price", "usd", "eur", "dollars", "spend", "max_cost",
            ]
            .contains(&key.as_str())
            {
                self.pos = at;
                return self.stop(&format!(
                    "a budget has no `{key}`: the most it may spend on models is its `cost`: `cost: 0.50 USD`"
                ));
            }
            if ["tokens", "max_tokens"].contains(&key.as_str()) {
                self.pos = at;
                return self.stop("a budget counts model turns (`credits: 20`), work (`time: 10m`) and money (`cost: 0.50 USD`): tokens are limited for a whole run, by the policy: `policy { limit tokens 250000 }`");
            }
            self.expect_sym(":")?;
            if key == "cost" {
                b.cost = Some(self.cost("cost:")?);
                self.eat_sym(",");
                continue;
            }
            match (key.as_str(), self.bump()) {
                ("credits", Tok::Int(n)) => b.credits = Some(n),
                ("time", Tok::Dur(d)) => b.time = Some(d),
                _ => {
                    return self.err(
                        "budget takes `credits: <number>`, `time: <duration>` and `cost: <amount>`",
                    )
                }
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(b)
    }

    /// `costs 0.10 USD`, in what a test says a task does.
    fn costs(&mut self, task: &str, a: &mut ScriptAttempt) -> PResult<()> {
        let at = self.pos;
        if !self.is_kw("costs") {
            return Ok(());
        }
        self.bump();
        if a.costs.is_some() {
            self.pos = at;
            return self.stop("what a turn costs is said once");
        }
        let said = self.cost("costs")?;
        let Most::Fixed { micros, currency } = said.most else {
            self.pos = at;
            return self.stop(&format!(
                "`costs` is followed by an amount written out: `task {task} costs 0.10 USD returns ...`"
            ));
        };
        a.costs = Some((micros, currency));
        Ok(())
    }

    /// `0.50 USD`, `0.005 USD`, or a `Money` that is worked out.
    fn cost(&mut self, word: &str) -> PResult<Cost> {
        let line = self.line();
        let at = self.pos;
        let amount = match self.peek() {
            Tok::Dec(d) | Tok::Str(d) => Some(d.clone()),
            Tok::Int(n) => Some(n.to_string()),
            _ => None,
        };
        if let Some(amount) = amount {
            self.bump();
            let named = matches!(self.peek(), Tok::Ident(c) if c.len() == 3 && c.chars().all(|x| x.is_ascii_uppercase()));
            if !named {
                self.pos = at;
                return self.stop(&format!(
                    "`{word} {amount}` says no currency: `{word} {amount} USD`"
                ));
            }
            let currency = self.ident()?;
            // (`0.10 USD * items.len` is worked out.)
            if matches!(self.peek(), Tok::Sym("}" | ",") | Tok::Ident(_)) {
                if crate::money::decimals(&currency).is_none() {
                    return Err(format!("line {line}: {}", crate::money::unknown(&currency)));
                }
                let micros = decimal_micros(&amount)
                    .filter(|m| *m > 0)
                    .ok_or(format!(
                        "line {line}: `{word} {amount} {currency}`: it is an amount above zero, with six decimals at most"
                    ))?;
                return Ok(Cost {
                    src: format!("{amount} {currency}"),
                    most: Most::Fixed { micros, currency },
                    line,
                });
            }
            self.pos = at;
        }
        let (on, src) = self.expr_src()?;
        Ok(Cost {
            most: Most::Of(on),
            src,
            line,
        })
    }

    fn access(&mut self) -> PResult<Access> {
        let mut a = Access {
            line: self.line(),
            ..Default::default()
        };
        self.bump();
        self.expect_sym("{")?;
        while !self.is_sym("}") {
            let at = self.pos;
            let key = self.ident()?;
            let known = ["run", "watch", "decide"].contains(&key.as_str())
                || Access::OWN.contains(&key.as_str());
            if !known {
                self.pos = at;
                let all = ["run", "watch", "decide"].into_iter().chain(Access::OWN);
                let hint = crate::check::near(&key, all);
                return self.stop(&format!(
                    "`access` says nothing of `{key}`{hint}: it takes `run`, `watch` and `decide`, and by itself each of `{}`",
                    Access::OWN.join("`, `")
                ));
            }
            // `answer finalise: [director]`: of that question alone.
            let key = match self.peek() {
                Tok::Ident(q) if Access::OF_A_QUESTION.contains(&key.as_str()) => {
                    format!("{key} {q}")
                }
                Tok::Ident(q) => {
                    return self.stop(&format!(
                        "`{key}` is of the whole run, and cannot be said of `{q}` alone: `{key}: [...]`. Of one question are `{}`",
                        Access::OF_A_QUESTION.join("`, `")
                    ))
                }
                _ => key,
            };
            if key.contains(' ') {
                self.bump();
            }
            let twice = match key.as_str() {
                "run" => !a.run.is_empty(),
                "watch" => !a.watch.is_empty(),
                "decide" => !a.decide.is_empty(),
                own => a.own(own).is_some(),
            };
            if twice {
                self.pos = at;
                return self.stop(&format!("`access` says `{key}` twice: one list of roles"));
            }
            self.expect_sym(":")?;
            let roles = self.ident_list()?;
            match key.as_str() {
                "run" => a.run = roles,
                "watch" => a.watch = roles,
                "decide" => a.decide = roles,
                _ => a.own.push((key, roles)),
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(a)
    }

    /// `task.done`, `linkedin.*`
    /// `business_hours("Europe/Berlin")`, or with the hours it is, `business_hours("Europe/Berlin",
    /// "08:00", "18:00")`: true on a weekday between them, there, by the
    /// clock the run's journal holds. Read as a name the engine gives a value
    /// to at each call a gate weighs (see `crate::policy_scope::hours_name`).
    /// `holidays: ["2026-12-24", "12-25"]` after the hours: days it is shut, one date
    /// or the same day every year.
    fn business_hours(&mut self, line: usize) -> PResult<Expr> {
        self.expect_sym("(")?;
        let mut parts = vec![];
        let mut holidays = vec![];
        while !self.is_sym(")") {
            if matches!(self.peek(), Tok::Ident(w) if w == "holidays") {
                self.bump();
                self.expect_sym(":")?;
                self.expect_sym("[")?;
                while !self.is_sym("]") {
                    holidays.push(self.string()?);
                    self.eat_sym(",");
                }
                self.expect_sym("]")?;
            } else {
                parts.push(self.string()?);
            }
            self.eat_sym(",");
        }
        self.expect_sym(")")?;
        match crate::policy_scope::hours_name(&parts, &holidays) {
            Ok(name) => Ok(Expr::Var(name)),
            Err(m) => Err(format!("line {line}: `business_hours`: {m}")),
        }
    }

    /// What follows the number of a limit: `per hour`, `per 30d`, `per
    /// customer(to)`, `per run`, `for support`, in any order.
    #[allow(clippy::type_complexity)]
    fn limit_tail(
        &mut self,
        line: usize,
    ) -> PResult<(
        Option<Window>,
        bool,
        Option<(String, Expr, String)>,
        Option<String>,
        bool,
    )> {
        let (mut window, mut run, mut key, mut agent) = (None, false, None, None);
        loop {
            if self.eat_kw("per") {
                match self.peek().clone() {
                    Tok::Dur(d) => {
                        self.bump();
                        if crate::expr::duration_ms(&d).is_none_or(|ms| ms < 60_000) {
                            return Err(format!(
                                "line {line}: a slice of the clock is a minute or more (`per hour`, `per 30d`); a shorter window is one that slides: `per sliding 10s`"
                            ));
                        }
                        if window.replace(Window::Span(d)).is_some() {
                            return Err(format!("line {line}: a limit has one window"));
                        }
                    }
                    Tok::Ident(w) if matches!(w.as_str(), "hour" | "day" | "week" | "month") => {
                        self.bump();
                        let w = match w.as_str() {
                            "hour" => Window::Hour,
                            "day" => Window::Day,
                            "week" => Window::Week,
                            _ => Window::Month,
                        };
                        if window.replace(w).is_some() {
                            return Err(format!("line {line}: a limit has one window"));
                        }
                    }
                    // `per sliding hour`: the hour before each call, not the
                    // clock's hour.
                    Tok::Ident(w)
                        if w == "sliding"
                            && matches!(self.peek_n(1), Tok::Dur(_) | Tok::Ident(_)) =>
                    {
                        self.bump();
                        let len = match self.peek().clone() {
                            Tok::Dur(d) => {
                                if crate::expr::duration_ms(&d).is_none_or(|ms| ms < 1_000) {
                                    return Err(format!(
                                        "line {line}: a sliding window is a second or more: `per sliding 1s`, `per sliding hour`, `per sliding 30m`"
                                    ));
                                }
                                d
                            }
                            Tok::Ident(w) if matches!(w.as_str(), "hour" | "day" | "week") => w,
                            _ => {
                                return Err(format!(
                                    "line {line}: a sliding window is an `hour`, a `day`, a `week` or a duration (`per sliding 30d`): months are not one length"
                                ))
                            }
                        };
                        self.bump();
                        if window.replace(Window::Sliding(len)).is_some() {
                            return Err(format!("line {line}: a limit has one window"));
                        }
                    }
                    Tok::Ident(w) if w == "run" => {
                        self.bump();
                        run = true;
                    }
                    // `per tenant`: said aloud what is always so. Each tenant
                    // has a board of its own, and a window is counted on it.
                    Tok::Ident(w) if w == "tenant" && !matches!(self.peek_n(1), Tok::Sym("(")) => {
                        self.bump();
                    }
                    Tok::Ident(name) if matches!(self.peek_n(1), Tok::Sym("(")) => {
                        self.bump();
                        self.bump();
                        let (e, src) = self.expr_src()?;
                        self.expect_sym(")")?;
                        if key.replace((name, e, src)).is_some() {
                            return Err(format!("line {line}: a limit is kept per one key"));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "line {line}: `per` takes a window (`hour`, `day`, `week`, `month`, `30d`, `sliding hour`), `run`, or a key of the call: `per customer(to)`"
                        ))
                    }
                }
            } else if self.eat_kw("for") {
                agent = Some(self.ident()?);
            } else {
                break;
            }
        }
        // `limit turns 60 per 1m else wait`
        let wait = self.is_kw("else");
        if wait {
            self.bump();
            if !self.eat_kw("wait") {
                return Err(format!(
                    "line {line}: what goes over a limit is refused, or waits for room: `limit turns 60 per 1m else wait`"
                ));
            }
            if window.is_none() {
                return Err(format!(
                    "line {line}: `else wait` waits for the next window, and this limit is over the whole run: say `per hour`, or another window, before it"
                ));
            }
        }
        Ok((window, run, key, agent, wait))
    }

    /// A limit of the policy, after `limit`: the plain ones as ever, and
    /// those over a window, a key or an agent.
    fn limit_line(&mut self, line: usize, scope: Option<&str>) -> PResult<Policy> {
        let counted = |what: Counting, most: i64, (window, _run, key, agent, wait): LimitScope| {
            Policy::Counted(Box::new(Counted {
                what,
                most,
                window,
                key,
                agent: agent.or(scope.map(String::from)),
                wait,
                line,
            }))
        };
        if self.eat_kw("tool_call") {
            let pattern = self.dotted()?;
            self.expect_kw("to")?;
            let n = self.int()?;
            let tail = self.limit_tail(line)?;
            if tail.0.is_none() && tail.2.is_none() && tail.3.is_none() && scope.is_none() {
                return Ok(Policy::LimitCalls(pattern, n, line));
            }
            return Ok(counted(Counting::Calls(pattern), n, tail));
        }
        if self.eat_kw("total") {
            // `limit total shop.refund.cents to 100000 per 30d per customer(id)`
            let path = self.dotted()?;
            self.expect_kw("to")?;
            let (most, money) = self.most()?;
            let tail = self.limit_tail(line)?;
            let Policy::LimitTotal(tool, input, _, _, money) =
                Self::total(&path, most, money, line)?
            else {
                unreachable!()
            };
            if tail.0.is_none() && tail.2.is_none() && tail.3.is_none() && scope.is_none() {
                return Ok(Policy::LimitTotal(tool, input, most, line, money));
            }
            return Ok(counted(Counting::Total(tool, input, money), most, tail));
        }
        if self.eat_kw("turns") {
            let n = self.int()?;
            let tail = self.limit_tail(line)?;
            if tail.0.is_none() && tail.2.is_none() && tail.3.is_none() && scope.is_none() {
                return Ok(Policy::LimitTurns(n, line));
            }
            return Ok(counted(Counting::Turns, n, tail));
        }
        if self.eat_kw("tokens") {
            // `limit tokens input 200000`, `limit tokens output 20000`,
            // `limit tokens 250000` (both together): for the whole program.
            if scope.is_some() {
                return Err(format!(
                    "line {line}: `limit tokens` holds for the whole program: say it in `policy {{ }}`"
                ));
            }
            let side = if self.eat_kw("input") {
                TokenSide::Input
            } else if self.eat_kw("output") {
                TokenSide::Output
            } else {
                TokenSide::Both
            };
            let n = self.int()?;
            let tail = self.limit_tail(line)?;
            if tail.0.is_some() || tail.2.is_some() || tail.3.is_some() || tail.4 {
                return Err(format!(
                    "line {line}: tokens are counted for one run (`limit tokens 250000`): over a window, for an agent or for a key, what is limited is `turns` or `money`"
                ));
            }
            return Ok(Policy::LimitTokens(side, n, line));
        }
        if let Some(which) = self.run_limit_word() {
            // `limit steps 50000000`, `limit rounds unlimited`.
            if scope.is_some() {
                return Err(format!(
                    "line {line}: `limit {}` holds for the whole program: say it in `policy {{ }}`",
                    which.word()
                ));
            }
            let n = if self.eat_kw("unlimited") {
                None
            } else {
                Some(self.int()?)
            };
            return Ok(Policy::LimitRun(which, n, line));
        }
        if self.eat_kw("money") {
            let text = self.string()?;
            let micros = decimal_micros(&text).ok_or(format!(
                "line {line}: `{text}` is not an amount: write \"2.00\""
            ))?;
            let currency = self.ident()?;
            let tail = self.limit_tail(line)?;
            if tail.2.is_some() {
                return Err(format!(
                    "line {line}: money is counted for a window or an agent, not per key of a call"
                ));
            }
            // `per run` is the default; `per day` for the whole program is
            // the one limit every run adds to.
            let plain = tail.3.is_none() && scope.is_none();
            match (&tail.0, plain) {
                (None, true) => return Ok(Policy::LimitMoney(micros, currency, text, false, line)),
                (Some(Window::Day), true) if !tail.4 => {
                    return Ok(Policy::LimitMoney(micros, currency, text, true, line))
                }
                _ => {}
            }
            return Ok(counted(Counting::Money(currency, text), micros, tail));
        }
        Err(format!(
            "line {line}: a limit is on `tool_call set.tool to N`, `total set.tool.input to N`, `turns N`, `tokens N`, `steps N`, `depth N`, `rounds N` or `money \"2.00\" USD`, and may go on with `per hour`, `per customer(input)` or `for agent`"
        ))
    }

    /// An `approve` line, after the word: who says yes, who may not, how
    /// many, how long. One line or two: the `Approve`, and its `Duty`.
    fn approve_line(&mut self, line: usize) -> PResult<Vec<Policy>> {
        self.expect_kw("tool_call")?;
        let pattern = self.dotted()?;
        let mut role = None;
        if self.eat_kw("by") {
            role = Some(self.ident()?);
        }
        let (mut not_starter, mut quorum, mut limit) = (false, None, None);
        let (mut backup, mut skip, mut queued, mut as_asked) = (None, None, false, false);
        let mut refused = None;
        loop {
            let comma = self.eat_sym(",");
            if self.is_kw("else") && backup.is_none() {
                // `else admin after 4h`: the backup, and when it is asked.
                self.bump();
                let role = self.ident()?;
                if !self.eat_kw("after") {
                    return Err(format!(
                        "line {line}: a backup says after how long it is asked: `else {role} after 4h`"
                    ));
                }
                let after = match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => d,
                    _ => {
                        return Err(format!(
                            "line {line}: `after` takes a duration of a minute or more: 30m, 4h, 1d"
                        ))
                    }
                };
                backup = Some((role, after));
            } else if self.eat_kw("not") {
                if !self.eat_kw("starter") {
                    return Err(format!(
                        "line {line}: `not` is followed by `starter`: the person who started the run may not say yes"
                    ));
                }
                not_starter = true;
            } else if self.eat_kw("quorum") {
                let n = self.int()?;
                self.expect_kw("of")?;
                self.expect_sym("[")?;
                let mut roles = vec![];
                while !self.is_sym("]") {
                    roles.push(self.ident()?);
                    self.eat_sym(",");
                }
                self.expect_sym("]")?;
                if n < 2 || roles.is_empty() {
                    return Err(format!(
                        "line {line}: `quorum` is two or more people of one or more roles: `quorum 2 of [finance, owner]`"
                    ));
                }
                quorum = Some((n as usize, roles));
            } else if self.eat_kw("timeout") {
                limit = Some(match self.bump() {
                    Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => d,
                    _ => {
                        return Err(format!(
                        "line {line}: `timeout` takes a duration of a minute or more: 30m, 24h, 2d"
                    ))
                    }
                });
                // `skip "why"`: past the timeout the call is let go, not refused.
                if self.eat_kw("skip") {
                    if !matches!(self.peek(), Tok::Str(_)) {
                        return Err(format!(
                            "line {line}: a call skipped says why, for the agent and the record: `timeout 24h skip \"nobody was there to approve it\"`"
                        ));
                    }
                    skip = Some(plain(&self.raw_string()?));
                } else {
                    // `timeout 24h fail`: what it is without a word, said.
                    let _ = self.eat_kw("fail");
                }
            } else if self.is_kw("refused") && refused.is_none() {
                refused = self.refused_skip(line)?;
            } else if self.is_kw("skip") {
                return Err(format!(
                    "line {line}: `skip` says of what: `timeout 24h skip \"...\"` once the time has passed, `refused skip` on a person's no"
                ));
            } else if self.is_kw("queued") && !queued {
                // `queued`: the call is handed to a run of its own that asks
                // the person; this run goes on.
                self.bump();
                queued = true;
                as_asked = self.as_asked(line)?;
            } else {
                let _ = comma;
                break;
            }
        }
        if self.is_kw("when") {
            let who = role.as_deref().unwrap_or("owner");
            let name = pattern
                .rsplit('.')
                .next()
                .unwrap_or("")
                .replace('*', "calls");
            return Err(format!(
                "line {line}: `approve` asks a person of every call. To ask of some, write a rule, here in the `policy`: `rule {name} for {pattern} {{ ask {who} when ...  auto otherwise }}`"
            ));
        }
        let role = match (&role, &quorum) {
            (Some(r), _) => r.clone(),
            (None, Some((_, roles))) => roles[0].clone(),
            (None, None) => {
                return Err(format!(
                    "line {line}: `approve` says who: `approve tool_call mail.* by owner`"
                ))
            }
        };
        let mut out = vec![Policy::Approve(pattern.clone(), role, limit.clone(), line)];
        if skip.is_some() && limit.is_none() {
            return Err(format!(
                "line {line}: `skip` is what happens once the `timeout` has passed: `timeout 24h skip \"...\"`"
            ));
        }
        Self::queued_or_refused(line, queued, &refused)?;
        if not_starter
            || quorum.is_some()
            || backup.is_some()
            || skip.is_some()
            || refused.is_some()
            || queued
        {
            out.push(Policy::Duty(Box::new(Duty {
                pattern,
                not_starter,
                quorum,
                backup,
                skip,
                refused,
                queued,
                as_asked,
                line,
            })));
        }
        Ok(out)
    }

    /// `refused skip`, `refused skip "write to them another way"`, `refused
    /// fail`: what a person's no does to the task of the agent that asked.
    fn refused_skip(&mut self, line: usize) -> PResult<Option<String>> {
        self.expect_kw("refused")?;
        // What it is without a word, said.
        if self.eat_kw("fail") {
            return Ok(None);
        }
        if !self.eat_kw("skip") {
            return Err(format!(
                "line {line}: `refused` says what a no does: `refused skip` (the call is not made; the agent hears the no, with its reason, and goes on), or `refused fail` (the task fails there, as it does when nothing is said)"
            ));
        }
        Ok(Some(match self.peek() {
            Tok::Str(_) => plain(&self.raw_string()?),
            _ => String::new(),
        }))
    }

    /// A queued call holds nobody up: a no to it is told to nobody's task.
    fn queued_or_refused(line: usize, queued: bool, refused: &Option<String>) -> PResult<()> {
        if queued && refused.is_some() {
            return Err(format!(
                "line {line}: `queued` and `refused skip` are two ways to go on: with `queued` the agent does not wait for the answer at all, with `refused skip` it waits, and hears a no. Write one"
            ));
        }
        Ok(())
    }

    /// `as asked`, right after `queued`: the call is approved with the inputs
    /// it was asked with, or not at all.
    fn as_asked(&mut self, line: usize) -> PResult<bool> {
        if !self.eat_kw("as") {
            return Ok(false);
        }
        if !self.eat_kw("asked") {
            return Err(format!(
                "line {line}: `queued as asked` says that whoever approves the call may not change its inputs: `as` is followed by `asked`"
            ));
        }
        Ok(true)
    }

    /// The kinds of data a line of the data policy names: `emails, cards`,
    /// `email`, `pii`, `pii(iban, card)`, `secrets`. By the word each has
    /// in a policy (`emails`), once.
    fn data_kinds(&mut self, line: usize) -> PResult<Vec<String>> {
        let mut out: Vec<String> = vec![];
        loop {
            let w = self.ident()?;
            let mut add = |k: String| {
                if !out.contains(&k) {
                    out.push(k);
                }
            };
            if w == "pii" {
                if self.eat_sym("(") {
                    while !self.is_sym(")") {
                        let k = self.ident()?;
                        match crate::redact::Kind::named(&k) {
                            Some(k) => add(k.word().to_string()),
                            None => {
                                return Err(format!(
                                    "line {line}: `{k}` is not a kind of personal data: `pii(email, phone, card, iban, ssn)`"
                                ))
                            }
                        }
                        self.eat_sym(",");
                    }
                    self.expect_sym(")")?;
                } else {
                    for k in crate::redact::KINDS {
                        add(k.word().to_string());
                    }
                }
            } else if w == "secrets" || w == "secret" {
                add("secrets".to_string());
            } else if let Some(k) = crate::redact::Kind::named(&w) {
                add(k.word().to_string());
            } else {
                return Err(format!(
                    "line {line}: `{w}` is not a kind of data: `emails`, `phones`, `cards`, `ibans`, `ssns`, `pii` (all of them), `pii(email, iban)` or `secrets`"
                ));
            }
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(out)
    }

    /// `mask emails before model [as tokens]`, `deny cards to model *`,
    /// `deny pii to tool web.*`, `allow ibans to tool bank.*`, `allow
    /// pii(iban) to model local`, `egress allow [hosts]`, `egress deny
    /// private`: the data policy and the egress policy, in the `policy` or
    /// in a `policy for <agent>`.
    fn data_or_egress(&mut self, f: &mut File, agent: Option<&str>) -> PResult<()> {
        let line = self.line();
        let who = agent.map(String::from);
        if self.eat_kw("egress") {
            if self.eat_kw("deny") {
                if !self.eat_kw("private") {
                    return Err(format!(
                        "line {line}: `egress deny` says what: `egress deny private` (loopback, link-local and private addresses)"
                    ));
                }
                f.egress.push(EgressLine {
                    deny_private: true,
                    agent: who,
                    line,
                    ..Default::default()
                });
                return Ok(());
            }
            if !self.eat_kw("allow") {
                return Err(format!(
                    "line {line}: `egress` is followed by `allow [hosts]` or `deny private`"
                ));
            }
            let mut hosts = vec![];
            let host = |p: &mut Self| -> PResult<String> {
                match p.peek().clone() {
                    Tok::Str(h) => {
                        p.bump();
                        Ok(plain(&h))
                    }
                    _ => p.dotted(),
                }
            };
            if self.eat_sym("[") {
                while !self.is_sym("]") {
                    hosts.push(host(self)?);
                    self.eat_sym(",");
                }
                self.expect_sym("]")?;
            } else {
                hosts.push(host(self)?);
                while self.eat_sym(",") {
                    hosts.push(host(self)?);
                }
            }
            if hosts.is_empty() {
                return Err(format!(
                    "line {line}: name the hosts: `egress allow [api.crm.example, \"*.shop.example\"]`"
                ));
            }
            f.egress.push(EgressLine {
                allow: hosts,
                deny_private: false,
                agent: who,
                line,
            });
            return Ok(());
        }
        let verb = if self.eat_kw("mask") {
            DataVerb::Mask
        } else if self.eat_kw("deny") {
            DataVerb::Deny
        } else {
            self.expect_kw("allow")?;
            DataVerb::Allow
        };
        let kinds = self.data_kinds(line)?;
        let to = if verb == DataVerb::Mask {
            self.expect_kw("before")?;
            self.expect_kw("model")?;
            if self.eat_kw("as") {
                self.expect_kw("tokens")?;
            }
            DataTo::Model(Door::All)
        } else {
            self.expect_kw("to")?;
            if self.eat_kw("model") {
                let door = if self.eat_sym("*") {
                    Door::All
                } else if self.eat_kw("local") {
                    Door::Local
                } else if matches!(self.peek(), Tok::Ident(_)) {
                    Door::Agent(self.ident()?)
                } else if agent.is_some() {
                    // In a `policy for care`, the model is care's.
                    Door::All
                } else {
                    return Err(format!(
                        "line {line}: say whose model: `to model *` (every agent's), `to model local` (those that run on this machine) or `to model <agent>`"
                    ));
                };
                DataTo::Model(door)
            } else if self.eat_kw("tool") {
                DataTo::Tool(self.dotted()?)
            } else {
                return Err(format!(
                    "line {line}: data goes `to model ...` or `to tool ...`"
                ));
            }
        };
        f.data_lines.push(DataLine {
            verb,
            kinds,
            to,
            agent: who,
            line,
        });
        Ok(())
    }

    /// `policy for support { ... }`: what holds for one agent.
    fn agent_policy(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        self.expect_kw("policy")?;
        self.expect_kw("for")?;
        let agent = self.ident()?;
        self.expect_sym("{")?;
        let mut ap = AgentPolicy {
            agent: agent.clone(),
            line,
            ..Default::default()
        };
        while !self.is_sym("}") {
            let l = self.line();
            if self.is_kw("mask")
                || self.is_kw("egress")
                || ((self.is_kw("deny") || self.is_kw("allow"))
                    && !matches!(self.peek_n(1), Tok::Ident(w) if w == "tools"))
            {
                self.data_or_egress(f, Some(&agent))?;
            } else if self.is_kw("allow") || self.is_kw("deny") {
                let allow = self.is_kw("allow");
                self.bump();
                self.expect_kw("tools")?;
                let mut patterns = vec![];
                if self.eat_sym("[") {
                    while !self.is_sym("]") {
                        patterns.push(self.dotted()?);
                        self.eat_sym(",");
                    }
                    self.expect_sym("]")?;
                } else {
                    patterns.push(self.dotted()?);
                    while self.is_sym(",")
                        && matches!(self.peek_n(1), Tok::Ident(_))
                        && matches!(self.peek_n(2), Tok::Sym("."))
                    {
                        self.bump();
                        patterns.push(self.dotted()?);
                    }
                }
                if patterns.is_empty() {
                    return Err(format!(
                        "line {l}: name the tools: `allow tools [crm.find, mail.draft]`"
                    ));
                }
                if allow {
                    ap.allow.push((patterns, l));
                } else {
                    ap.deny.push((patterns, l));
                }
            } else if self.eat_kw("approve") {
                ap.lines.extend(self.approve_line(l)?);
            } else if self.eat_kw("limit") {
                ap.lines.push(self.limit_line(l, Some(&agent))?);
            } else if self.eat_kw("gate") {
                self.expect_kw("tool_call")?;
                let pattern = self.dotted()?;
                self.expect_sym("{")?;
                self.expect_kw("require")?;
                let (e, src) = self.expr_src()?;
                self.expect_sym("}")?;
                ap.gates.push((Hook::Gate(pattern, e, src), l));
            } else if self.is_kw("rule") {
                let mut r = self.autonomy_rule()?;
                r.agent = Some(agent.clone());
                f.autonomy_rules.push(r);
            } else {
                return Err(format!(
                    "line {l}: a `policy for {agent}` holds `allow tools [...]`, `deny tools ...`, `mask ...`, `deny ... to model/tool`, `egress ...`, `approve tool_call ...`, `gate tool_call ... {{ require ... }}`, `limit ...` and `rule name for tool {{ ... }}`"
                ));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        f.agent_policies.push(ap);
        Ok(())
    }

    /// A person's name: a word, or text in quotes.
    fn person(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Str(s) => {
                self.bump();
                Ok(plain(&s))
            }
            _ => self.ident(),
        }
    }

    fn dotted(&mut self) -> PResult<String> {
        let mut s = if self.eat_sym("*") {
            "*".to_string()
        } else {
            self.ident()?
        };
        while self.eat_sym(".") {
            s.push('.');
            if self.eat_sym("*") {
                s.push('*');
            } else {
                s.push_str(&self.ident()?);
            }
        }
        Ok(s)
    }

    /// After the list of a `worked(team, `: `of: "claim.paid"`, one step, and
    /// `within: 90d`, no longer ago; each `null` where it is not said.
    fn worked_of(&mut self) -> PResult<[Expr; 2]> {
        let mut both = [Expr::Lit(Value::Null), Expr::Lit(Value::Null)];
        while !self.is_sym(")") {
            let line = self.line();
            let said = ["of", "within"].iter().position(|w| self.is_kw(w));
            let Some(nth) = said.filter(|_| matches!(self.peek_n(1), Tok::Sym(":"))) else {
                return Err(format!(
                    "line {line}: after the list, `worked` takes `of: \"claim.paid\"`, one step, and `within: 90d`, how far back"
                ));
            };
            self.bump();
            self.bump();
            both[nth] = match nth {
                0 => self.expr()?,
                _ => {
                    let day = 86_400_000;
                    let days = |d: &str| crate::expr::duration_ms(d).filter(|ms| ms % day == 0);
                    let most = crate::staff::WITHIN_DAYS as i64;
                    match self.bump() {
                        Tok::Dur(d) if days(&d).is_some_and(|n| (1..=most).contains(&(n / day))) => {
                            Expr::Lit(Value::from(days(&d).unwrap_or(day) / day))
                        }
                        _ => {
                            return Err(format!(
                                "line {line}: `within` is a number of whole days, of 1d to {most}d: what each did is kept by the day"
                            ))
                        }
                    }
                }
            };
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(both)
    }

    /// A duration of a second or more: `2s`, `10m`, `1h`.
    fn duration(&mut self, what: &str) -> PResult<String> {
        let line = self.line();
        match self.bump() {
            Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 1000) => Ok(d),
            _ => Err(format!(
                "line {line}: {what} takes a duration of a second or more: 2s, 10m, 1h"
            )),
        }
    }

    /// What follows `on fail`: nothing (the plain block), or the kinds it is
    /// for, `auth` or `quota, transient`, and a condition, `when ...`. Then
    /// the block.
    fn fail_block(&mut self) -> PResult<FailSection> {
        let line = self.line();
        if self.is_kw("as") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
            let name = self.ident()?;
            return Ok(FailSection::As(self.failures_named(&name, line)?));
        }
        let mut kinds = vec![];
        while matches!(self.peek(), Tok::Ident(_)) && !self.is_kw("when") {
            let name = self.ident()?;
            match crate::failure::FailKind::parse(&name) {
                Some(k) if !kinds.contains(&k) => kinds.push(k),
                Some(_) => return Err(format!("line {line}: `on fail` names `{name}` twice")),
                None if ["skip", "retry", "abort", "notify", "escalate"]
                    .contains(&name.as_str()) =>
                {
                    return Err(format!(
                        "line {line}: what is done when it fails stands in brackets: `on fail {{ {name} ... }}`; before them, the kinds of failure it is for ({})",
                        crate::failure::FailKind::names()
                    ));
                }
                None => return Err(crate::failure::no_kind(&name, line)),
            }
            if !self.eat_sym(",") {
                break;
            }
        }
        let when = match self.eat_kw("when") {
            false => None,
            true => {
                let (cond, src) = self.expr_src()?;
                Some(Only { cond, src })
            }
        };
        let acts = self.actions_block()?;
        let head = (!kinds.is_empty() || when.is_some()).then_some((kinds, line, when));
        Ok(FailSection::One(head, acts))
    }

    /// `failures patient { on fail transient { ... }  on fail { ... } }`.
    #[inline(never)]
    /// Whether an `around call { ... }` begins at the n-th token from here.
    fn arounds(&self, n: usize) -> bool {
        self.is_kw_at(n, "around") && matches!(self.peek_n(n + 1), Tok::Ident(_) | Tok::Sym("{"))
    }

    /// `around call, run when step.name != "clock.now" { ... proceed ... }`
    fn around(&mut self) -> PResult<Around> {
        let line = self.line();
        self.bump();
        let known = crate::around::KINDS;
        let mut kinds: Vec<String> = vec![];
        loop {
            let Tok::Ident(kind) = self.peek().clone() else {
                return self.stop(&format!(
                    "`around` says which steps, by their kind, or `step` for all of them: `{AROUND}`"
                ));
            };
            if kind != "step" && !known.contains(&kind.as_str()) {
                let near = crate::check::near(&kind, known.iter().copied());
                return self.stop(&format!(
                    "`around {kind}`: no kind of step is called so{near}. There are `step`, for all of them, and `{}`",
                    known.join("`, `")
                ));
            }
            self.bump();
            kinds.push(kind);
            if !self.eat_sym(",") {
                break;
            }
        }
        let when = match self.eat_kw("when") {
            true => Some(self.expr_src()?),
            false => None,
        };
        self.expect_sym("{")?;
        let (mut before, mut after) = (vec![], None::<Vec<Step>>);
        // They are numbered where they are written in.
        let mut n = 0;
        while !self.is_sym("}") {
            if self.is_kw("proceed") && !matches!(self.peek_n(1), Tok::Sym("(" | "=" | ".")) {
                if after.is_some() {
                    return self.stop("`proceed` stands once in an `around`: it is the step itself, which is played there");
                }
                self.bump();
                after = Some(vec![]);
                continue;
            }
            let at = self.pos;
            let mut its = vec![self.step(&mut n)?];
            puts_back(&mut its)?;
            its.append(&mut self.queued);
            for s in &its {
                if let Err(what) = crate::around::stands(s) {
                    self.pos = at;
                    return self.stop(&format!(
                        "`{what}` does not stand in an `around`, whose steps are written once for each step it is around: write it in a workflow of its own, and `run` that. A `call`, a `let`, a `say`, an `emit`, an `if` and a `try` stand here too"
                    ));
                }
            }
            after.as_mut().unwrap_or(&mut before).append(&mut its);
        }
        let Some(after) = after else {
            return self.stop(&format!(
                "an `around` says where the step itself is played, with `proceed`: `{AROUND}`"
            ));
        };
        self.expect_sym("}")?;
        if before.is_empty() && after.is_empty() {
            return Err(format!(
                "line {line}: nothing stands before `proceed`, nor after it: `{AROUND}`"
            ));
        }
        Ok(Around {
            kinds,
            when,
            before,
            after,
            line,
        })
    }

    fn failures(&mut self) -> PResult<NamedFailures> {
        let line = self.line();
        self.expect_kw("failures")?;
        let name = self.ident()?;
        self.expect_sym("{")?;
        let mut acts = None;
        while !self.eat_sym("}") {
            if !(self.is_kw("on") && self.is_kw_at(1, "fail")) {
                return self.err(&format!(
                    "`failures {name} {{ ... }}` holds what is done when something fails, as it is written after a step: `failures {name} {{ on fail transient {{ retry 3 backoff 2s }} }}`"
                ));
            }
            self.bump();
            self.bump();
            if self.is_kw("as") {
                return self.err(&format!(
                    "`failures {name}` says itself what is done: it does not go on with another by name"
                ));
            }
            self.fail_into(&mut acts, &format!("`failures {name}`"), line)?;
        }
        let Some(acts) = acts else {
            return Err(format!(
                "line {line}: `failures {name}` is empty: say what is done when something fails, `failures {name} {{ on fail transient {{ retry 3 backoff 2s }} }}`"
            ));
        };
        Ok(NamedFailures { name, acts, line })
    }

    /// What `failures <name> { ... }` says, wherever in the program it stands.
    #[inline(never)]
    fn failures_named(&mut self, name: &str, line: usize) -> PResult<Vec<Action>> {
        let is = |t: &Tok, w: &str| matches!(t, Tok::Ident(k) if k == w);
        let toks = self.all_tokens();
        let here = toks.windows(3).position(|w| {
            is(&w[0].tok, "failures") && is(&w[1].tok, name) && w[2].tok == Tok::Sym("{")
        });
        if let Some(at) = here {
            // Read where it stands, whether that is further up or down.
            let mut its: Vec<Token> = toks[at..].to_vec();
            let mut deep = 0;
            let closed = its.iter().position(|t| {
                deep += i32::from(t.tok == Tok::Sym("{")) - i32::from(t.tok == Tok::Sym("}"));
                deep == 0 && t.tok == Tok::Sym("}")
            });
            let last = closed.unwrap_or(its.len() - 1);
            let end = Token {
                tok: Tok::Eof,
                ..its[last].clone()
            };
            its.truncate(last + 1);
            its.push(end);
            let kept = (self.pos, self.value_end, self.str_at);
            let around = std::mem::replace(&mut self.toks, its);
            self.pos = 0;
            let said = self.failures();
            self.toks = around;
            (self.pos, self.value_end, self.str_at) = kept;
            self.used_failures.insert(name.to_string());
            return Ok(said?.acts);
        }
        let known = ELSEWHERE.with(|e| {
            let e = e.borrow();
            let acts = e.failures.get(name).cloned().flatten();
            let own = name.rsplit("::").next().unwrap_or(name);
            let named = e.failures.contains_key(own);
            // Read for what it declares alone: its names are looked up later.
            (acts, named && self.resolve.is_none())
        });
        match known {
            (Some(acts), _) => {
                self.used_failures.insert(name.to_string());
                Ok(acts)
            }
            (None, true) => Ok(vec![Action::Skip]),
            (None, false) => {
                let all: Vec<String> = ELSEWHERE.with(|e| {
                    let here = toks_named(self.all_tokens(), "failures");
                    here.into_iter()
                        .chain(e.borrow().failures.keys().cloned())
                        .collect()
                });
                let deeper = all.iter().find(|n| n.ends_with(&format!("::{name}")));
                let hint = match deeper {
                    Some(n) => format!(" (there is `{n}`)"),
                    None => crate::check::near(name, all.iter().map(String::as_str)),
                };
                Err(format!(
                    "line {line}: `on fail as {name}`: the program has no `failures {name}`{hint}: declare it at the top of a file, `failures {name} {{ on fail transient {{ retry 3 backoff 2s }}  on fail {{ abort }} }}`"
                ))
            }
        }
    }

    /// One `on fail` block of a task or an agent, joined to the others.
    fn fail_into(&mut self, into: &mut Option<Vec<Action>>, who: &str, line: usize) -> PResult<()> {
        let said = self.fail_block()?;
        let list = into.get_or_insert_with(Vec::new);
        crate::failure::join(list, said).map_err(|m| format!("line {line}: {who} has {m}"))
    }

    /// `call pay(id: id) -> r: Text { within: 10s  on fail transient { retry 3 } }`:
    /// how long a try of the call may take, and what it does when its tool
    /// fails. `calls { ... }` holds the same, for every call of a workflow.
    /// `what` is what the braces belong to, and `rest` what stands before them.
    #[allow(clippy::type_complexity)]
    fn call_policy(
        &mut self,
        what: &str,
        rest: &str,
        line: usize,
        facts: Option<&mut crate::ast::Facts>,
    ) -> PResult<(Option<Vec<Action>>, Option<Within>, Option<Within>)> {
        let (mut held, mut within, mut quiet) = (None, None, None);
        let (open, mut own) = (self.pos - 1, None);
        while !self.eat_sym("}") {
            if self.eat_sym(",") {
                continue;
            }
            if facts.is_some() && self.step_facts(&mut own, what)? {
                continue;
            }
            let silence = self.setting("quiet")?;
            if silence || self.setting("within")? {
                let (word, limit) = match silence {
                    true => ("quiet", &mut quiet),
                    false => ("within", &mut within),
                };
                if limit.is_some() {
                    return self.err(&format!("`{what}` says `{word}:` once"));
                }
                *limit = Some(self.within(word)?);
                continue;
            }
            if !(self.is_kw("on") && self.is_kw_at(1, "fail")) {
                return self.err(&format!(
                    "between the braces of `{what}` stands how long a call may take, and what it does when the tool fails: `{what}{rest} {{ within: 20s  on fail transient {{ retry 3 backoff 2s }} }}`"
                ));
            }
            self.bump();
            self.bump();
            self.fail_into(&mut held, &format!("`{what}`"), line)?;
        }
        let bare = held.is_none() && within.is_none() && quiet.is_none();
        if let (Some(facts), Some(_)) = (facts, &own) {
            // Braces that hold nothing else are no more than it is.
            if bare {
                self.aside.push(open..self.pos);
            }
            *facts = own;
        } else if bare {
            return Err(format!(
                "line {line}: `{what}`: nothing stands between its braces: leave them out, or say how long a call may take (`within: 20s`) and what it does when the tool fails (`on fail transient {{ retry 3 backoff 2s }}`)"
            ));
        }
        Ok((held, within, quiet))
    }

    fn actions_block(&mut self) -> PResult<Vec<Action>> {
        self.expect_sym("{")?;
        let v = self.actions()?;
        self.expect_sym("}")?;
        Ok(v)
    }

    /// Whether a time stands next, in a policy: a duration, or one worked
    /// out, and not the word of what the policy does then.
    fn time_ahead(&self) -> bool {
        const THEN: &[&str] = &[
            "then", "notify", "ask", "skip", "abort", "escalate", "log", "call", "emit", "retry",
            "backoff", "wait", "on", "to", "up", "by", "plus", "jitter",
        ];
        match self.peek() {
            Tok::Dur(_) | Tok::Int(_) | Tok::Sym("(") => true,
            Tok::Ident(w) => {
                !THEN.contains(&w.as_str()) && !matches!(self.peek_n(1), Tok::Sym(":"))
            }
            _ => false,
        }
    }

    /// A time of a policy: `2s`, `n * 1s`, `patience`.
    fn pause(&mut self, word: &str, least: i64, takes: &str) -> PResult<Pause> {
        let line = self.line();
        if !self.time_ahead() {
            return Err(format!("line {line}: `{word}` takes {takes}"));
        }
        let from = self.toks[self.pos].start;
        let how = self.lasts(word, line, least..=PARKED_MS, takes)?;
        let said = self.src[from..self.toks[self.pos - 1].end].to_string();
        Ok(Pause { said, how })
    }

    /// `2s`, `2s up to 30s`, `n * 1s jitter`: what follows `backoff`.
    fn backoff(&mut self) -> PResult<Action> {
        let line = self.line();
        // Of two written out, which is the longer; of others, a run says.
        let less = |a: &Pause, b: &Pause| {
            let ms = |p: &Pause| match p.how {
                Lasts::Fixed => crate::expr::fine_ms(&p.said),
                _ => None,
            };
            ms(a).zip(ms(b)).is_some_and(|(a, b)| a < b)
        };
        let first = self.pause("backoff", 10, "a duration of 10ms or more: `backoff 2s`, `backoff 200ms by 3 up to 1m`, `backoff n * 1s`, `backoff 1s plus 2s jitter`")?;
        // `plus 5s`: each five seconds longer than the one before it.
        let plus = match self.eat_kw("plus") {
            false => None,
            true => {
                let word = format!("backoff {first} plus");
                let takes =
                    format!("how much longer each wait is than the one before it: `{word} 5s`");
                Some(self.pause(&word, 10, &takes)?)
            }
        };
        let both = "a backoff grows by a factor (`backoff 2s by 3`) or by a time (`backoff 2s plus 5s`), not by both";
        if plus.is_some() && self.is_kw("by") {
            return self.err(both);
        }
        // `by 3`: each three times the one before it.
        let by = match self.eat_kw("by") {
            false => None,
            true => {
                let said = match self.bump() {
                    Tok::Int(n) => n.to_string(),
                    Tok::Dec(d) => d,
                    _ => String::new(),
                };
                let part = said.split_once('.').map_or("", |(_, p)| p);
                let hundredths = said.parse::<f64>().map(|n| (n * 100.0).round());
                match hundredths {
                    Ok(n) if (100.0..=1000.0).contains(&n) && part.len() <= 2 => Some(n as u32),
                    _ => {
                        return Err(format!(
                            "line {line}: `backoff {first} by` takes how many times longer each wait is than the one before it, from 1 (always the same) to 10: `backoff {first} by 3`, `backoff {first} by 1.5`"
                        ))
                    }
                }
            }
        };
        if by.is_some() && self.is_kw("plus") {
            return self.err(both);
        }
        let most = match self.is_kw("up") && self.is_kw_at(1, "to") {
            false => None,
            true => {
                self.bump();
                self.bump();
                let word = format!("backoff {first} up to");
                let takes =
                    format!("the longest wait, a duration no shorter than the first: `{word} 1m`");
                let most = self.pause(&word, 0, &takes)?;
                if less(&most, &first) {
                    return Err(format!("line {line}: `{word}` takes {takes}"));
                }
                Some(most)
            }
        };
        // `jitter full`, and not a time that has this name: `jitter full to x`.
        let how = |p: &Self| match (p.peek(), p.peek_n(1)) {
            (_, Tok::Sym("." | "*" | "+" | "-" | "/" | "(")) => None,
            (_, Tok::Ident(w)) if w == "to" => None,
            (Tok::Ident(w), _) if w == "full" => Some(Jitter::Full),
            (Tok::Ident(w), _) if w == "decorrelated" => Some(Jitter::Loose),
            (Tok::Ident(w), _) if w == "equal" => Some(Jitter::Half),
            _ => None,
        };
        let jitter = match self.eat_kw("jitter") {
            false => Jitter::None,
            true if how(self).is_some() => {
                let how = how(self).unwrap_or_default();
                if matches!(how, Jitter::Loose) && plus.is_some() {
                    return self.err("`jitter decorrelated` is reckoned from the wait before, `by` times as long at the most: it has no `plus`");
                }
                self.bump();
                how
            }
            // `jitter 1s to 5s`: so much more, from one to the other.
            true if self.time_ahead() => {
                let least = self.pause(
                    "jitter",
                    0,
                    "the least it adds, and the most: `jitter 1s to 5s`",
                )?;
                let takes = format!(
                    "line {line}: `jitter {least}` goes on with the most it adds, a duration no shorter than the least: `jitter {least} to 5s`; `jitter` alone takes up to half off each wait, `jitter full` up to the whole of it"
                );
                if !self.eat_kw("to") || !self.time_ahead() {
                    return Err(takes);
                }
                let most = self.pause(
                    "jitter",
                    0,
                    "the least it adds, and the most: `jitter 1s to 5s`",
                )?;
                if less(&most, &least) {
                    return Err(takes);
                }
                Jitter::Between(Box::new(least), Box::new(most))
            }
            true => Jitter::Half,
        };
        Ok(Action::Backoff(Box::new(Backoff {
            first,
            by,
            plus,
            most,
            jitter,
        })))
    }

    /// Actions up to the closing brace, which is left for the caller.
    fn actions(&mut self) -> PResult<Vec<Action>> {
        self.actions_up_to(&[])
    }

    /// The same, where the settings of what they stand in may follow.
    fn actions_up_to(&mut self, settings: &[&str]) -> PResult<Vec<Action>> {
        let mut v = vec![];
        while !self.is_sym("}") {
            if !v.is_empty() && settings.iter().any(|w| self.is_kw(w)) {
                break;
            }
            if self.eat_kw("then") {
                continue;
            }
            let line = self.line();
            if self.eat_kw("log") {
                if matches!(self.peek(), Tok::Str(_)) {
                    return self.stop(habits::A_LOG);
                }
                let word = self.ident()?;
                // `log warn "x"`, as a logger of another language has it.
                if matches!(self.peek(), Tok::Str(_)) {
                    return self.stop(habits::A_LOG);
                }
                v.push(Action::Log(word));
            } else if self.eat_kw("notify") {
                let role = self.ident()?;
                let msg = if matches!(self.peek(), Tok::Str(_)) {
                    let s = self.raw_string()?;
                    self.parts(&s, line)?
                } else {
                    vec![]
                };
                v.push(Action::Notify(role, msg));
            } else if self.eat_kw("retry") {
                // `retry 3`, or `retry` alone for one; `retry 3 backoff 2s`
                // waits 2s before the first retry, 4s before the second...
                let n = match self.peek().clone() {
                    // A count, up to a million; more is no count any more.
                    Tok::Int(n) if (0..i64::from(UNLIMITED)).contains(&n) => self.int()? as u32,
                    Tok::Int(_) => {
                        return self.stop("so many tries are no count any more: `retry unlimited backoff 2s up to 5m` goes on until it works")
                    }
                    _ if self.eat_kw("unlimited") => UNLIMITED,
                    // `retry for 10m backoff 5s`: as often as that takes.
                    _ if self.is_kw("for") => UNLIMITED,
                    _ => 1,
                };
                v.push(Action::Retry(n));
                if self.is_kw("in") && self.is_kw_at(1, "place") {
                    self.bump();
                    self.bump();
                    v.push(Action::InPlace);
                }
                if self.eat_kw("for") {
                    let takes =
                        "how long it is tried again, a second or more: `retry for 10m backoff 5s`";
                    v.push(Action::For(self.pause("retry for", 1_000, takes)?));
                }
                if self.eat_kw("backoff") {
                    v.push(self.backoff()?);
                }
            } else if self.eat_kw("backoff") {
                v.push(self.backoff()?);
            } else if self.eat_kw("wait") {
                // `wait 1h`; alone, as long as the service said to wait.
                if self.time_ahead() {
                    let takes = "a duration of a second or more: 2s, 10m, 1h, `n * 1s`";
                    v.push(Action::Wait(Some(self.pause("wait", 1_000, takes)?)));
                } else {
                    v.push(Action::Wait(None));
                }
            } else if self.eat_kw("escalate") {
                self.expect_kw("to")?;
                v.push(Action::Escalate(self.agent_ref()?));
            } else if self.eat_kw("ask") {
                let role = self.ident()?;
                let s = self.raw_string()?;
                let msg = self.parts(&s, line)?;
                self.expect_sym("{")?;
                let mut choices = vec![];
                while !self.is_sym("}") {
                    if self.eat_sym("|") {
                        continue;
                    }
                    match self.ident()?.as_str() {
                        "retry" => choices.push(Choice::Retry),
                        "abort" => choices.push(Choice::Abort),
                        "provide" => {
                            // `provide fact: Fact` may restate the task's output.
                            if matches!(self.peek(), Tok::Ident(_))
                                && matches!(self.peek_n(1), Tok::Sym(":"))
                            {
                                self.bump();
                                self.bump();
                                self.ty()?;
                            }
                            choices.push(Choice::Provide);
                        }
                        _ => return self.err("a choice is `retry`, `provide` or `abort`"),
                    }
                }
                self.expect_sym("}")?;
                v.push(Action::Ask(role, msg, choices));
            } else if self.is_kw("emit") {
                let line = self.line();
                match self.step_emit(&mut 0, line)? {
                    Step::Emit(e) if e.sent.is_some() => return Err(format!(
                        "line {line}: what is done when something fails does not wait until a signal is sent: `emit {}(...)` alone, or a step of the workflow",
                        e.signal
                    )),
                    Step::Emit(e) => v.push(Action::Emit(e)),
                    _ => unreachable!(),
                }
            } else if self.eat_kw("abort") {
                v.push(Action::Abort);
            } else if self.eat_kw("skip") {
                v.push(Action::Skip);
            } else if self.eat_kw("call") {
                let tool = self.ident()?;
                if self.is_sym("(") {
                    return self.stop(&format!(
                        "a hook's `call` names a handler, with nothing after it: `handlers app {{ url: APP_URL  use: [{tool}] }}` sends your application the hook, the step, the reason and the values the run holds. To undo with a tool what this run did, write after the step that did it: `undo {{ call {tool}(...) -> done: Text }}`, which is played when the run fails or is cancelled; and write the same `call` where the run ends well. What each step of a kind has before it or after it is written once in an `around`: `{AROUND}`"
                    ));
                }
                v.push(Action::Call(tool));
            } else if matches!(self.peek(), Tok::Ident(w) if habits::STEPS.contains(&w.as_str())) {
                let w = self.written().to_string();
                if w == "say" {
                    return self.stop(
                        "`say` is a step, and here stand actions: a person is told with `notify owner \"...\"`, and why something failed is on record by itself. To say it, let the policy go on and look at what came of it: `done = try { ...  yield \"done\" } on fail { skip }`, then `if done == none { say \"...\" }`",
                    );
                }
                return self.stop(&format!(
                    "`{w}` is a step, and here stand actions: `log`, `notify`, `emit`, `call`, `retry`, `backoff`, `wait`, `escalate to`, `ask`, `skip` or `abort`. What is to be done step by step is written in the workflow, before or after the task; before or after each step of a kind, once, in an `around`: `{AROUND}`. For steps when others fail, let the policy go on and look at what came of it: `done = try {{ ...  yield \"done\" }} on fail {{ skip }}`, then `if done == none {{ {w} ... }}`"
                ));
            } else if matches!(v.last(), Some(Action::Retry(1)))
                && matches!(self.peek(), Tok::Ident(_))
                && matches!(&self.toks[self.pos - 1].tok, Tok::Ident(w) if w == "retry")
            {
                let w = self.written().to_string();
                return self.stop(&format!(
                    "how many tries is written out (`retry 3`), and is not worked out in the run: `{w}` cannot say it. How long it is tried can be: `retry for (minutes * 1m) backoff 5s`"
                ));
            } else {
                return self.err(
                    "expected `log`, `notify`, `emit`, `call`, `retry`, `backoff`, `wait`, `escalate to`, `ask`, `skip` or `abort`",
                );
            }
        }
        Ok(v)
    }

    // ---- steps ----

    fn step(&mut self, n: &mut usize) -> PResult<Step> {
        let blocks = self.in_blocks.get();
        self.in_blocks.set(blocks + STEP);
        let step = self.inside(STEP, STEP_TOO_DEEP, |p| p.step_whole(n));
        self.in_blocks.set(blocks);
        step
    }

    fn step_whole(&mut self, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        if self.is_kw("with") && matches!(self.peek_n(1), Tok::Ident(w) if w == "metadata") {
            return self.step_noted(n, line);
        }
        self.short_task();
        // `note: Text = task draft { ... }`: the result first, as for any
        // name that is given a value.
        if matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_n(1), Tok::Sym(":")) {
            let mut k = 2;
            while matches!(
                self.peek_n(k),
                Tok::Ident(_)
                    | Tok::Sym("<")
                    | Tok::Sym(">")
                    | Tok::Sym(",")
                    | Tok::Sym("(")
                    | Tok::Sym(")")
                    | Tok::Sym("?")
            ) {
                k += 1;
            }
            if matches!(self.peek_n(k), Tok::Sym("=")) && self.task_written(k + 1) {
                self.named_at = Some(self.pos);
                let name = self.ident()?;
                self.expect_sym(":")?;
                let ty = self.ty()?;
                self.expect_sym("=")?;
                self.named = Some((name, ty));
            }
        }
        if self.is_kw("task") {
            self.step_task(n, line)
        } else if self.is_kw("workflow") {
            self.step_workflow(n)
        } else if self.is_kw("run")
            || (self.is_kw("spawn") && matches!(self.peek_n(1), Tok::Ident(_)))
        {
            self.step_run(n, line)
        } else if self.is_kw("begin") && matches!(self.peek_n(1), Tok::Ident(w) if w == "again") {
            self.begin_again(n, line)
        } else if self.is_kw("call")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Sym("("))
        {
            self.step_call(n, line)
        } else if self.is_kw("let") && matches!(self.peek_n(1), Tok::Sym("(")) {
            self.step_parts(line)
        } else if self.is_kw("let")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Sym("=") | Tok::Sym(":"))
        {
            self.step_let(n, line)
        } else if (self.is_kw("say")
            && (!matches!(self.peek_n(1), Tok::Sym("=" | ":" | "." | "(" | "->"))
                || self.said_of_brackets()))
            || (self.is_kw("notify")
                && matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Str(_)))
        {
            self.step_say(n, line)
        } else if self.is_kw("wait")
            && matches!(self.peek_n(1), Tok::Ident(k) if k == "for")
            && matches!(self.peek_n(2), Tok::Ident(k) if k == "signal")
        {
            self.step_wait(n, line)
        } else if self.is_kw("follow")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Sym("("))
        {
            self.step_follow(n, line)
        } else if self.is_kw("connect")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Ident(k) if k == "for")
        {
            self.step_connect(n, line)
        } else if self.is_kw("connect")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Ident(k) if k == "with")
        {
            self.step_connect_with(line)
        } else if self.is_kw("wait") && self.waits() {
            self.step_nap(n, line)
        } else if self.is_kw("fail") && matches!(self.peek_n(1), Tok::Str(_) | Tok::Ident(_)) {
            self.step_fail(line)
        } else if self.is_kw("emit") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.step_emit(n, line)
        } else if self.is_kw("post") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.step_post(n, line)
        } else if self.is_kw("hold") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.step_hold(None, n, line)
        } else if self.is_kw("together") && matches!(self.peek_n(1), Tok::Sym("{")) {
            self.step_together(n, line)
        } else if self.is_kw("stop") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.step_stop(n, line)
        } else if self.is_kw("undo")
            && (!matches!(self.peek_n(1), Tok::Sym(s) if !matches!(*s, "{" | "}"))
                || self.toks[self.pos + 1].line != line)
        {
            self.step_undo(n, line)
        } else if self.is_kw("propose") && matches!(self.peek_n(1), Tok::Ident(w) if w == "rule") {
            self.step_propose(n, line)
        } else if self.is_kw("note")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && (self.is_written(2)
                || (matches!(self.peek_n(2), Tok::Sym("."))
                    && matches!(self.peek_n(3), Tok::Ident(_))
                    && self.is_written(4)))
        {
            self.step_note(n, line)
        } else if self.is_kw("show")
            && !matches!(
                self.peek_n(1),
                Tok::Sym("=" | ":" | "." | "->" | "," | "+=") | Tok::Eof
            )
        {
            self.step_show(n, line)
        } else if self.is_memory_step() {
            self.step_memory(n, line)
        } else if (self.is_kw("cancel") || self.is_kw("tell"))
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Sym("("))
            || self.is_kw("cancel")
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "every")
                && matches!(self.peek_n(2), Tok::Ident(_))
        {
            self.step_reach(n, line)
        } else if let Some(how) = self.moving() {
            self.step_move(n, line, how)
        } else if matches!(self.peek(), Tok::Ident(k) if matches!(k.as_str(), "mark" | "refuse"))
            && matches!(self.peek_n(1), Tok::Ident(q) if self.is_queue(q))
        {
            self.step_mark(n, line)
        } else if self.is_kw("hand")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && !matches!(self.peek_n(2), Tok::Sym("=" | "(" | ":"))
        {
            self.step_hand(n, line)
        } else if matches!(self.peek(), Tok::Ident(k) if matches!(k.as_str(), "add" | "defer" | "close"))
            && matches!(self.peek_n(1), Tok::Ident(q) if self.is_queue(q))
        {
            self.step_add(n, line)
        } else if self.is_kw("start") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.step_start(n, line)
        } else if self.is_kw("await") && matches!(self.peek_n(1), Tok::Ident(_)) {
            Err(format!(
                "line {line}: {AWAITS_NONE}: `start name(...) -> job` comes first, in the same block"
            ))
        } else if self.is_kw("ask") {
            self.step_ask(n)
        } else if self.is_kw("for") {
            self.for_loop(None, n)
        } else if self.is_kw("if") {
            self.step_if(None, n)
        } else if self.is_kw("match")
            && matches!(
                self.peek_n(1),
                Tok::Ident(_) | Tok::Int(_) | Tok::Str(_) | Tok::Sym("(" | "[" | "-" | "!")
            )
        {
            self.match_step(None, n)
        } else if self.is_kw("repeat") {
            self.step_repeat(None, n)
        } else if self.races(self.pos) {
            self.race(None, n)
        } else if self.listens(self.pos) {
            self.listen(None, n)
        } else if self.staged(self.pos) {
            self.stages(None, n)
        } else if self.is_kw("go") && matches!(self.peek_n(1), Tok::Ident(k) if k == "to") {
            self.step_go(line)
        } else if self.tries(self.pos) {
            self.step_try(None, n)
        } else if self.is_kw("parallel") && self.a_branch_follows() {
            self.step_parallel(n, line)
        } else if matches!(self.peek(), Tok::Ident(_))
            && matches!(self.peek_n(1), Tok::Sym("="))
            && (matches!(self.peek_n(2), Tok::Ident(k) if k == "for" || k == "if" || k == "repeat" || k == "match")
                || matches!((self.peek_n(2), self.peek_n(3)), (Tok::Ident(k), Tok::Ident(_)) if k == "hold")
                || self.races(self.pos + 2)
                || self.listens(self.pos + 2)
                || self.staged(self.pos + 2)
                || self.tries(self.pos + 2))
        {
            self.step_bound(n, line)
        } else if self.is_kw("ensure") {
            self.step_ensure(line)
        } else if self.is_kw("return") || self.is_kw("yield") {
            self.step_gives(line)
        } else if self.eat_kw("break") {
            Ok(Step::Break(line))
        } else if self.eat_kw("continue") {
            Ok(Step::Continue(line))
        } else {
            self.no_step()
        }
    }

    // The arms of `step_whole` that make a step, each out of line: a step is
    // large, and a frame with room for one of each overflows a small stack in
    // a debug build.

    /// `with metadata { desk: "refunds" } STEP`: what the step says of itself,
    /// and what stands inside it. No part of the plan, as any `metadata` is.
    #[inline(never)]
    fn step_noted(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        self.bump();
        if !self.is_sym("{") {
            return self.stop("`with metadata` is followed by what the step says of itself, and then by the step: `with metadata { desk: \"refunds\" } wait 2d`");
        }
        let facts: serde_json::Map<_, _> = self.facts("metadata")?.into_iter().collect();
        self.aside.push(start..self.pos);
        if matches!(self.peek(), Tok::Eof | Tok::Sym("}")) {
            return self.stop(
                "`with metadata { … }` stands before the step it is said of, and none follows",
            );
        }
        if self.is_sym("{") {
            return self.stop("`with metadata { … }` is said of one step: write it before each, or before a step that holds others (a `for`, an `if`, a `try`, a workflow)");
        }
        let mut step = self.step(n)?;
        for s in &mut self.queued {
            crate::noted::give(s, &facts);
        }
        if crate::noted::give(&mut step, &facts) {
            return Ok(step);
        }
        self.noted += 1;
        let note = crate::noted::Noted {
            metadata: facts,
            step: step.label(),
            of: step.num(),
            num: self.noted,
            line,
        };
        self.queued.insert(0, step);
        Ok(Step::Noted(Box::new(note)))
    }

    #[inline(never)]
    fn step_workflow(&mut self, n: &mut usize) -> PResult<Step> {
        let mut w = self.workflow(false)?;
        w.num = next_num(n);
        Ok(Step::Workflow(w))
    }

    #[inline(never)]
    fn step_fail(&mut self, line: usize) -> PResult<Step> {
        self.bump();
        if !matches!(self.peek(), Tok::Str(_)) {
            if matches!(self.peek(), Tok::Eof | Tok::Sym("}")) {
                return self.stop("`fail` says why: `fail \"no stock of {sku}\"`");
            }
            let why = Why::Failure(self.expr()?);
            return Ok(Step::Fail(Fail { why, line }));
        }
        let raw = self.raw_string()?;
        let words = self.parts(&raw, line)?;
        // `as validation`: the kind of failure it is, for whoever deals
        // with it; `code "out-of-stock"`: which one, in a word of its own.
        let kind = match self.eat_kw("as") {
            false => None,
            true => {
                let name = self.ident()?;
                match crate::failure::FailKind::parse(&name) {
                    Some(k) => Some(k),
                    None => return Err(crate::failure::no_kind(&name, line)),
                }
            }
        };
        let mut named = crate::ast::Named::default();
        for (word, said) in [("code", &mut named.code), ("title", &mut named.title)] {
            if self.is_kw(word) && matches!(self.peek_n(1), Tok::Str(_)) {
                self.bump();
                let raw = self.raw_string()?;
                *said = Some(self.parts(&raw, line)?);
            }
        }
        let why = Why::Words(words, kind, named);
        Ok(Step::Fail(Fail { why, line }))
    }

    #[inline(never)]
    fn step_show(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let value = self.expr()?;
        Ok(Step::Keep(Keep {
            was: false,
            op: KeepOp::Show { value },
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    #[inline(never)]
    fn step_ask(&mut self, n: &mut usize) -> PResult<Step> {
        let mut a = self.ask_step()?;
        a.num = next_num(n);
        Ok(Step::Ask(a))
    }

    #[inline(never)]
    fn step_if(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        Ok(Step::If(self.if_step(bind, n)?))
    }

    #[inline(never)]
    fn step_repeat(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        Ok(Step::Repeat(self.repeat(bind, n)?))
    }

    #[inline(never)]
    fn step_ensure(&mut self, line: usize) -> PResult<Step> {
        let (seq, at) = (self.next_block(), self.pos);
        let en = self.ensure()?;
        Ok(Step::Ensure(en, line, seq, self.fingerprint(at)))
    }

    /// `return x`, `yield x`.
    #[inline(never)]
    fn step_gives(&mut self, line: usize) -> PResult<Step> {
        if self.eat_kw("return") {
            self.a_name_first("return", "returned")?;
            return Ok(Step::Return(self.expr()?, line));
        }
        self.bump();
        self.a_name_first("yield", "yielded")?;
        Ok(Step::Yield(self.expr()?, line))
    }

    /// `left = hold ...`, `x = for ...`: a name for what a block hands out.
    #[inline(never)]
    fn step_bound(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let bind = self.ident()?;
        self.bump();
        if self.is_kw("race") {
            return self.race(Some(bind), n);
        }
        if self.is_kw("listen") {
            return self.listen(Some(bind), n);
        }
        if self.is_kw("stages") {
            return self.stages(Some(bind), n);
        }
        if self.is_kw("try") {
            return self.step_try(Some(bind), n);
        }
        if self.is_kw("hold") {
            return self.step_hold(Some(bind), n, line);
        }
        if (self.is_kw("if") || self.is_kw("match")) && !self.holds_steps(self.pos) {
            return Ok(Step::Let(bind, self.expr()?, line, None));
        }
        if self.is_kw("match") {
            return self.match_step(Some(bind), n);
        }
        if self.is_kw("for") {
            self.for_loop(Some(bind), n)
        } else if self.is_kw("if") {
            self.step_if(Some(bind), n)
        } else {
            self.step_repeat(Some(bind), n)
        }
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_run(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        // `spawn wf(args) -> id`: a run of its own, in the background.
        let background = self.is_kw("spawn");
        self.bump();
        let target = self.workflow_name()?;
        let (args, names) = self.given(&target)?;
        let num = next_num(n);
        // Nobody asks for what it gives: it has a name no program can write.
        let out_name = match self.eat_sym("->") {
            true => self.ident()?,
            false => format!("\u{b7}given{num}"),
        };
        if matches!(self.peek(), Tok::Sym(":")) {
            return self.err(&format!(
                "`{target}` says what type it gives: here its result has a name and no type, `-> {}`",
                if out_name.starts_with('\u{b7}') { "result" } else { &out_name }
            ));
        }
        let run = Run {
            target,
            args,
            names,
            agents: vec![],
            out_name,
            line,
            num,
            background,
            again: false,
            deeper: false,
            undone: false,
            whom: self.whom(),
            metadata: None,
        };
        match self.is_sym("{") && !background {
            true => self.run_held(run, n),
            false => Ok(Step::Run(run)),
        }
    }

    /// `run review(x) -> r { on fail { ... } }`: what is done here when the
    /// workflow it runs fails. All of it is played again, or this one goes on
    /// with `r` none, or ends as it would have.
    fn run_held(&mut self, mut run: Run, n: &mut usize) -> PResult<Step> {
        let (line, start) = (run.line, self.pos);
        let what = format!("run {}", run.target);
        self.bump();
        let (mut acts, mut limit) = (None, None);
        while !self.eat_sym("}") {
            if self.step_facts(&mut run.metadata, &what)? {
                continue;
            }
            if self.is_kw("within") {
                if limit.is_some() {
                    return self.err(&format!("`{what}`: `within` is said twice"));
                }
                self.bump();
                self.expect_sym(":")?;
                limit = Some(self.limit("within", line)?);
                self.eat_sym(",");
                continue;
            }
            if !(self.is_kw("on") && self.is_kw_at(1, "fail")) {
                return self.err(&format!(
                    "between the braces of `{what}` stands how long it may take, and what is done when it fails: `{what}(...){} {{ within: 20m  on fail {{ retry 2  skip }} }}`",
                    match run.out_name.starts_with('\u{b7}') {
                        true => String::new(),
                        false => format!(" -> {}", run.out_name),
                    }
                ));
            }
            self.bump();
            self.bump();
            self.fail_into(&mut acts, &format!("`{what}`"), line)?;
        }
        // Braces that hold nothing but what it says of itself.
        if acts.is_none() && limit.is_none() && run.metadata.is_some() {
            self.aside.push(start..self.pos);
            return Ok(Step::Run(run));
        }
        let Some(acts) = acts else {
            return Err(format!(
                "line {line}: `{what}`: {} say what is done when it fails: `on fail {{ retry 2  skip }}`, or `on fail {{ abort }}` for this workflow to fail with it",
                match limit {
                    Some(_) => "beside how long it may take,",
                    None => "nothing stands between its braces: leave them out, or",
                }
            ));
        };
        let out = run.out_name.clone();
        let one = format!("_{out}_here");
        run.out_name = one.clone();
        let mut steps = vec![Step::Run(run), Step::Yield(Expr::Var(one), line)];
        if let Some(limit) = limit {
            steps = self.timed(steps, limit, n, line);
        }
        let def = self.fingerprint(start);
        Ok(self.piece(steps, acts, Some(out), line, def))
    }

    /// `try { ... } on fail transient { retry 3 } on fail { skip }`: steps
    /// that are one piece of work, and what is done when it fails.
    #[inline(never)]
    fn step_try(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        self.bump();
        let limit = match self.eat_kw("within") {
            true => Some(self.limit("within", line)?),
            false => None,
        };
        let mut steps = self.block(n)?;
        if let Some(limit) = limit {
            steps = self.timed(steps, limit, n, line);
        }
        let mut acts = None;
        while self.is_kw("on") && self.is_kw_at(1, "fail") {
            self.bump();
            self.bump();
            self.fail_into(&mut acts, "this `try`", line)?;
        }
        let Some(acts) = acts else {
            for w in ["catch", "except", "rescue", "finally"] {
                if self.is_kw(w) {
                    return self.stop(&format!("there is no `{w}`: a `try` is followed by `on fail {{ skip }}`, and the steps after it look at how it went: `paid = try {{ ... yield receipt }} on fail {{ skip }}`, then `if paid == none {{ ... }}`, where `work(paid).failure` is what failed. What is done whether it fails or not is a step after it"));
                }
            }
            return Err(format!(
                "line {line}: a `try` is followed by what is done when one of its steps fails: `try {{ ... }} on fail transient {{ retry 3 backoff 2s }} on fail {{ skip }}`"
            ));
        };
        let def = self.fingerprint(start);
        Ok(self.piece(steps, acts, bind, line, def))
    }

    /// How long several steps may take together, with where it is written.
    fn limit(&mut self, word: &str, line: usize) -> PResult<(Within, u32)> {
        let (at, from) = (self.pos, self.toks[self.pos].start);
        if self.is_sym("{") {
            return self.stop("`within` says how long the steps may take together: `try within 20m { ... } on fail { ... }`");
        }
        let how = self.lasts(word, line, 10..=PARKED_MS, "10ms to 10 years, how long its steps may take together (`within 20m`, `within n * 1m`)")?;
        let time = self.src[from..self.toks[self.pos - 1].end].to_string();
        Ok((Within { time, how }, self.fingerprint(at)))
    }

    /// Steps held to a time: they are played against a wait, which ends in a
    /// failure if it comes in first.
    fn timed(
        &mut self,
        steps: Vec<Step>,
        (limit, def): (Within, u32),
        n: &mut usize,
        line: usize,
    ) -> Vec<Step> {
        let mut why = vec![Part::Lit(crate::ast::NOT_WITHIN.into())];
        match &limit.how {
            // A duration says itself how long it is.
            Lasts::Times(Expr::Call(e, ms, _), _) if ms == crate::span::MS => {
                why.push(Part::Expr((**e).clone()));
            }
            Lasts::Times(e, unit) => {
                why.push(Part::Expr(e.clone()));
                why.push(Part::Lit(format!(" * {unit}")));
            }
            _ => why.push(Part::Lit(limit.time.clone())),
        }
        let late = Why::Words(
            why,
            Some(crate::failure::FailKind::Transient),
            crate::ast::Named {
                code: Some(vec![Part::Lit(crate::failure::TIMED_OUT.into())]),
                title: None,
            },
        );
        let wait = Step::Wait(Wait {
            time: limit.time.clone(),
            how: limit.how,
            limit: true,
            line,
            num: next_num(n),
            def,
        });
        vec![Step::Race(Race {
            bind: None,
            ways: vec![steps, vec![wait, Step::Fail(Fail { why: late, line })]],
            lines: vec![line, line],
            isolated: None,
            isolated_with: Lost::Why,
            limit: Some(limit.time),
            deep: false,
            line,
            seq: self.next_block(),
            def,
        })]
    }

    fn piece(
        &mut self,
        steps: Vec<Step>,
        acts: Vec<Action>,
        bind: Option<String>,
        line: usize,
        def: u32,
    ) -> Step {
        let named = bind.clone().filter(|b| !b.starts_with('\u{b7}'));
        if let Some(b) = &named {
            self.gone.insert(b.clone());
        }
        Step::For(For {
            bind,
            var: "_".to_string(),
            iter: Expr::List(vec![Expr::Lit(Value::from(1))]),
            parallel: None,
            isolated: None,
            isolated_with: Lost::Why,
            again: Some(Again {
                acts,
                work: named.as_deref().map(crate::ast::work_name),
            }),
            trip: vec![],
            first: None,
            first_src: String::new(),
            coming: false,
            more: None,
            counted: false,
            deep: false,
            steps,
            line,
            seq: self.next_block(),
            def,
        })
    }

    /// Whether a `try { ... }` begins here.
    fn tries(&self, at: usize) -> bool {
        matches!((self.toks.get(at), self.toks.get(at + 1)), (Some(t), Some(b))
            if matches!(&t.tok, Tok::Ident(k) if k == "try")
                && (matches!(b.tok, Tok::Sym("{")) || matches!(&b.tok, Tok::Ident(k) if k == "within")))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_call(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let tool = self.ident()?;
        let args = self.named_args()?;
        let num = next_num(n);
        // Nobody reads what it answers: a name no program can write.
        let (out_name, out_type) = match self.eat_sym("->") {
            true => {
                let name = self.ident()?;
                if !self.is_sym(":") {
                    return Err(match name.as_str() {
                        "_" => format!("line {line}: nobody reads what comes back: write `call {tool}(...)` alone, with no `->`"),
                        _ => format!("line {line}: a `call` says what comes back: `call {tool}(...) -> {name}: Text` (or, where nobody reads it, `call {tool}(...)` alone)"),
                    });
                }
                self.bump();
                (name, self.ty()?)
            }
            false => {
                let last = tool.rsplit(['.', ':']).next().unwrap_or(&tool);
                (format!("{last}\u{b7}{num}"), Type::Json)
            }
        };
        // What is done when it fails is no part of what it is: a run
        // under way keeps a call it made under another policy.
        let def = self.fingerprint(start);
        let mut metadata = None;
        let (on_fail, within, quiet) = match self.eat_sym("{") {
            true => self.call_policy(
                &format!("call {tool}"),
                "(...) -> x: Text",
                line,
                Some(&mut metadata),
            )?,
            false => (None, None, None),
        };
        Ok(Step::Call(CallStep {
            tool,
            args,
            out_name,
            out_type,
            on_fail,
            within,
            quiet,
            shared: None,
            metadata,
            line,
            num,
            def,
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_parts(&mut self, line: usize) -> PResult<Step> {
        // `let (lead, score) = best(leads)`: each part under its name.
        self.bump();
        let (whole, names) = self.tuple_names()?;
        self.expect_sym("=")?;
        let value = self.expr()?;
        for (i, name) in names.into_iter().enumerate() {
            if let Some(name) = name {
                self.queued.push(Step::Let(
                    name,
                    Expr::Field(Box::new(Expr::Var(whole.clone())), i.to_string()),
                    line,
                    None,
                ));
            }
        }
        Ok(Step::Let(whole, value, line, None))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_say(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        let to = match self.is_kw("notify") {
            true => {
                self.bump();
                Some(self.ident()?)
            }
            false => {
                self.bump();
                None
            }
        };
        // `say plan: value`: a value under a name, for a program.
        let name = match (self.peek(), self.peek_n(1)) {
            (Tok::Ident(n), Tok::Sym(":")) if to.is_none() => Some(n.clone()),
            _ => None,
        };
        if let Some(name) = &name {
            if crate::aloud::EVENTS.contains(&name.as_str()) {
                return Err(format!(
                    "line {line}: `say {name}: …`: `{name}` is what a caller is told of every run. Give the value another name"
                ));
            }
            self.pos += 2;
        }
        // A text with values written into it, or any value. A text
        // followed on its line by a method or an operator (`say
        // "x".upper`, `say "a" + b`) is the start of a value.
        let goes_on = self.pos + 1 < self.toks.len()
            && self.toks[self.pos + 1].line == self.toks[self.pos].line
            && matches!(self.peek_n(1), Tok::Sym(s) if matches!(*s,
                "." | "?." | "+" | "-" | "*" | "/" | "%" | "??" | "==" | "!="
                | "<" | ">" | "<=" | ">=" | "&&" | "||"));
        let text = if matches!(self.peek(), Tok::Str(_)) && !goes_on && name.is_none() {
            let raw = self.raw_string()?;
            self.parts(&raw, line)?
        } else {
            vec![Part::Expr(self.expr()?)]
        };
        Ok(Step::Say(Say {
            to,
            name,
            text,
            talks: false,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_emit(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let signal = self.ident()?;
        let value = self.one_value(&format!("emit {signal}"))?;
        let said = self.said_of_it(&signal)?;
        let mut sent = None;
        if self.is_kw("sent") && self.is_kw_at(1, "within") {
            self.bump();
            self.bump();
            sent = Some(Box::new(self.within("sent within")?));
        }
        Ok(Step::Emit(Emit {
            signal,
            value,
            said,
            sent,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// `{ id: order.id  subject: order.customer  expires: 30m }` after an
    /// `emit`: what the signal says beside its value.
    fn said_of_it(&mut self, signal: &str) -> PResult<Option<Box<crate::attributes::Said>>> {
        use crate::attributes::{Said, NAMES};
        if !self.is_sym("{") {
            return Ok(None);
        }
        self.bump();
        let mut said = Said::default();
        while !self.eat_sym("}") {
            let (line, name) = (self.line(), self.ident()?);
            let known = format!("`{}`", NAMES.join("`, `"));
            if !NAMES.contains(&name.as_str()) {
                let hint = crate::check::near(&name, NAMES.into_iter());
                return Err(format!(
                    "line {line}: a signal says of itself {known}, and no `{name}`{hint}: what else is to be known of it is in its value, of the type `signal {signal}` is declared with"
                ));
            }
            self.expect_sym(":")?;
            let twice =
                said.exprs().any(|(n, _)| n == name) || name == "expires" && said.expires.is_some();
            if twice {
                return Err(format!(
                    "line {line}: `{name}` stands twice in `emit {signal}`"
                ));
            }
            if name == "expires" {
                said.expires = Some(match self.time_from_now("expires")? {
                    Some(d) => d,
                    None => Due::At(self.moment_said()?),
                });
            } else {
                let e = match name.as_str() {
                    "time" => self.moment_said()?,
                    _ => self.expr()?,
                };
                *match name.as_str() {
                    "id" => &mut said.id,
                    "type" => &mut said.kind,
                    "subject" => &mut said.subject,
                    "source" => &mut said.source,
                    "attributes" => &mut said.attributes,
                    _ => &mut said.time,
                } = Some(e);
            }
            self.eat_sym(",");
        }
        Ok(Some(Box::new(said)))
    }

    /// A date as it is written, or a text that is one or a moment.
    fn moment_said(&mut self) -> PResult<Expr> {
        match self.date_lit() {
            Some(d) => Ok(Expr::Lit(serde_json::json!(d))),
            None => self.expr(),
        }
    }

    /// Whether `+=` or `-=` stands at the token `n` from here, or `=`.
    fn is_written(&self, n: usize) -> bool {
        matches!(self.peek_n(n), Tok::Sym("=" | "+="))
            || (matches!(self.peek_n(n), Tok::Sym("-"))
                && matches!(self.peek_n(n + 1), Tok::Sym("=")))
    }

    /// What a note or a figure becomes: `= 3`, or `+= 1` and `-= 1` on what is
    /// there when it is written. Answers whether it is added.
    fn new_value(&mut self) -> PResult<(bool, Expr)> {
        if self.eat_sym("+=") {
            return Ok((true, self.expr()?));
        }
        if self.eat_sym("-") {
            self.expect_sym("=")?;
            return Ok((true, Expr::Neg(Box::new(self.expr()?))));
        }
        self.expect_sym("=")?;
        Ok((false, self.expr()?))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_post(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let metric = self.ident()?;
        let (add, value) = self.new_value()?;
        Ok(Step::Post(Post {
            metric,
            add,
            value,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_task(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        self.explore = (None, None);
        self.explore_least = None;
        let mut t = self.task()?;
        t.num = next_num(n);
        t.number_needs(n);
        if self.explore != (None, None) && !(t.needs.is_empty() && t.unless.is_empty()) {
            return Err(format!(
                "line {line}: task `{}` is open (`explore`) and has a `require`: each candidate would ask it. Ask it above the task: `ensure ... else \"...\"`, `if ... {{ }}` or `wait until ... timeout 3d`",
                t.name
            ));
        }
        match std::mem::take(&mut self.explore) {
            (None, None) => Ok(Step::Task(t)),
            (Some(_), _) | (_, Some(_)) if t.best.is_some() => Err(format!(
                "line {line}: task `{}` has `best of` and `explore`: they both make several candidates; keep one",
                t.name
            )),
            // Each candidate would have to call the tool: a tool that
            // writes would write once a candidate.
            (Some(_), Some(_)) if !t.requires.is_empty() => Err(format!(
                "line {line}: task `{}` is open (`explore`) and `requires` a tool: each candidate would call it. Do the tool's work in a task of its own",
                t.name
            )),
            // Each candidate would write what it remembers, side by side.
            (Some(_), Some(_)) if !t.kept.remembers.is_empty() => Err(format!(
                "line {line}: task `{}` is open (`explore`) and `remembers`: each candidate would write. Remember what the picked one says in a task after it",
                t.name
            )),
            (Some(count), Some(criterion)) if (2..=8).contains(&count) => {
                let least = self.explore_least.take();
                if let Some(m) = least.filter(|m| !(1..=count).contains(m)) {
                    return Err(format!(
                        "line {line}: `explore: {count} at least {m}`: how many of the {count} candidates have to pass is a number from 1 to {count}"
                    ));
                }
                let acts = t.on_fail.as_deref().unwrap_or_default();
                if least.is_none() && crate::failure::skips(acts) {
                    return Err(format!(
                        "line {line}: task `{}` is open (`explore: {count}`), and every candidate has to pass: what is gone on without is said with how many are enough: `explore: {count} at least 1`",
                        t.name
                    ));
                }
                if least.is_some() && acts.iter().any(|a| matches!(a, Action::Ask(..))) {
                    return Err(format!(
                        "line {line}: task `{}` goes on with the candidates that pass (`at least`), and its `on fail` asks: there is no candidate left to try again. Write `skip`, make its type `{}?`, and ask in a step after it: `if {} == none {{ ask ... }}`",
                        t.name,
                        crate::expr::type_name(&t.out_type).trim_end_matches('?'),
                        t.out_name
                    ));
                }
                Ok(self.explored(t, (count, least), criterion, n))
            }
            (Some(_), Some(_)) => Err(format!(
                "line {line}: `explore` takes 2 to 8 candidates"
            )),
            _ => Err(format!(
                "line {line}: `explore: N` and `pick: \"what makes one better\"` go together: several candidates, and how the best is told"
            )),
        }
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_let(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        self.bump();
        // `let x = if …`, `let xs = for …`, `let x = repeat …`: the same
        // as without `let`, which is how anyone would first write it.
        // An `if` or a `match` whose branches hold steps hands its
        // value out with `yield`; with none, it is a value worked out
        // on the spot, like any other.
        if matches!(self.peek_n(1), Tok::Sym("="))
            && (matches!(self.peek_n(2), Tok::Ident(k) if k == "for" || k == "repeat")
                || (matches!(self.peek_n(2), Tok::Ident(k) if k == "if" || k == "match")
                    && self.holds_steps(self.pos + 2))
                || self.holds_a_lock(self.pos + 2)
                || self.listens(self.pos + 2)
                || self.staged(self.pos + 2)
                || self.tries(self.pos + 2)
                || self.races(self.pos + 2))
        {
            return self.step(n);
        }
        let start = self.pos;
        let name = self.binder("a value")?;
        let ty = if self.eat_sym(":") {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect_sym("=")?;
        if self.is_kw("parallel") && matches!(self.peek_n(1), Tok::Ident(w) if w == "for") {
            return self.stop(habits::PARALLEL);
        }
        if ty.is_some() && self.races(self.pos) {
            return self.stop(&habits::untyped(&name, "race"));
        }
        if ty.is_some() && self.tries(self.pos) {
            return self.stop(&habits::untyped(&name, "try"));
        }
        if let Some(made) = self.let_made(&name, &ty, start, n, line)? {
            return Ok(*made);
        }
        Ok(Step::Let(name, self.expr()?, line, ty))
    }

    /// `let name = ...` where what is named is made by a step of its own: a
    /// file of the hub, a `uuid()`, what a queue says. Out of line, and handed
    /// back in a box: `step_let` is on the stack while any value is read.
    #[inline(never)]
    fn let_made(
        &mut self,
        name: &str,
        ty: &Option<Type>,
        start: usize,
        n: &mut usize,
        line: usize,
    ) -> PResult<Option<Box<Step>>> {
        let name = name.to_string();
        let some = |s: Step| Ok(Some(Box::new(s)));
        // `let model = await huggingface::download("owner/name", "q4")`:
        // a call to the hub, made once and kept in the journal.
        let hub = |t: &Tok| matches!(t, Tok::Ident(h) if h.starts_with("huggingface::") || h.starts_with("hub::"));
        let awaited = self.is_kw("await") && hub(self.peek_n(1));
        if awaited {
            self.bump();
        }
        if matches!(self.peek(), Tok::Ident(h) if h.starts_with("hub::")) {
            // `let model = await hub::text::qwen_0_5b`: the same call,
            // with what the catalogue says of the model.
            let m = self.hub_model()?;
            self.uses_hub = true;
            return some(Step::Call(CallStep {
                tool: "download".into(),
                args: vec![
                    ("repo".into(), Expr::Lit(Value::from(m.repo))),
                    ("file".into(), Expr::Lit(Value::from(m.file))),
                ],
                out_name: name,
                out_type: ty.clone().unwrap_or(Type::Text),
                on_fail: None,
                within: None,
                quiet: None,
                shared: None,
                metadata: None,
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        if matches!(self.peek(), Tok::Ident(h) if h.starts_with("huggingface::")) {
            let what = self.ident()?;
            if what != "huggingface::download" {
                return self
                    .err("the hub offers `huggingface::download(\"owner/name\", \"file\")`");
            }
            self.expect_sym("(")?;
            let repo = self.expr()?;
            self.eat_sym(",");
            let file = if self.is_sym(")") {
                Expr::Lit(Value::from("gguf"))
            } else {
                self.expr()?
            };
            self.expect_sym(")")?;
            self.uses_hub = true;
            return some(Step::Call(CallStep {
                tool: "download".into(),
                args: vec![("repo".into(), repo), ("file".into(), file)],
                out_name: name,
                out_type: ty.clone().unwrap_or(Type::Text),
                on_fail: None,
                within: None,
                quiet: None,
                shared: None,
                metadata: None,
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let id = uuid(4)`: of a version that is asked for by its number.
        if self.is_kw("uuid")
            && matches!(self.peek_n(1), Tok::Sym("("))
            && !matches!(self.peek_n(2), Tok::Sym(")"))
            && !self.has_fn("uuid")
        {
            let of = match self.peek_n(2) {
                Tok::Int(n @ (4 | 7)) => *n,
                _ => {
                    return Err(format!(
                        "line {line}: `uuid()` gives an id of version 7, which begins with the time; `uuid(4)` one that is chance alone.. It takes nothing else"
                    ))
                }
            };
            if !matches!(self.peek_n(3), Tok::Sym(")"))
                || self.goes_on(4)
                || ty.as_ref().is_some_and(|t| *t != Type::Text)
            {
                return Err(format!(
                    "line {line}: `uuid({of})` is a step of its own, and what it gives is a Text kept with the run: `let {name} = uuid({of})`; what is made of it is on the next line"
                ));
            }
            for _ in 0..4 {
                self.bump();
            }
            return some(Step::Made(Made {
                name,
                what: Making::Id,
                args: match of {
                    4 => vec![Expr::Lit(Value::from(4))],
                    _ => vec![],
                },
                keys: vec![],
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let at = now("ms")`: the moment, to the millisecond.
        let fine = |t: &Tok| matches!(t, Tok::Str(s) if s == "ms");
        if self.is_kw("now")
            && matches!(self.peek_n(1), Tok::Sym("("))
            && matches!(self.peek_n(2), Tok::Str(_))
            && !self.has_fn("now")
        {
            if !fine(self.peek_n(2))
                || !matches!(self.peek_n(3), Tok::Sym(")"))
                || self.goes_on(4)
                || ty.as_ref().is_some_and(|t| *t != Type::Text)
            {
                return Err(format!(
                    "line {line}: the moment to the millisecond is a step of its own: `let {name} = now(\"ms\")`; what is made of it is on the next line"
                ));
            }
            for _ in 0..4 {
                self.bump();
            }
            return some(Step::Made(Made {
                name,
                what: Making::Moment,
                args: vec![Expr::Lit(Value::from("ms"))],
                keys: vec![],
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let id = uuid()`, `let at = now()`: made once, and read back like
        // any other step; unless the program has a function of that name.
        let drawn = [
            Making::Chance,
            Making::Turn,
            Making::Least,
            Making::Worked,
            Making::Present,
        ];
        let drawn = drawn.into_iter().find(|w| {
            self.is_kw(w.word())
                && matches!(self.peek_n(1), Tok::Sym("("))
                && !self.has_fn(w.word())
        });
        if let Some(what) = drawn {
            self.bump();
            self.bump();
            let mut args = vec![];
            let mut seed = None;
            while !self.is_sym(")") {
                let sown = seed.is_none()
                    && what == Making::Chance
                    && self.is_kw("seed")
                    && matches!(self.peek_n(1), Tok::Sym(":"));
                if sown {
                    self.bump();
                    self.bump();
                    seed = Some(self.expr()?);
                    if !self.eat_sym(",") {
                        break;
                    }
                    continue;
                }
                if what == Making::Worked && args.len() == 1 {
                    args.extend(self.worked_of()?);
                    break;
                }
                args.push(self.expr()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
            self.expect_sym(")")?;
            let whole =
                (args.len() == 1 || what == Making::Worked && args.len() == 3) && ty.is_none();
            let number = what == Making::Chance
                && args.len() == 2
                && ty.as_ref().is_none_or(|t| *t == Type::Int);
            if self.goes_on(0) || !(whole || number) {
                return Err(match what {
                    Making::Least => format!(
                        "line {line}: `least_busy` gives one of a list of people, the one who has the least open now, and is a step of its own: `let {name} = least_busy(team)`; what is made of it is on the next line"
                    ),
                    Making::Worked => format!(
                        "line {line}: `worked` gives how much each of a list of people has open and has done, and is a step of its own: `let {name} = worked(team)`; what is made of it is on the next line, `{name}.sort_by(p => p.open)`"
                    ),
                    Making::Present => format!(
                        "line {line}: `present` gives those of a list of people who are not away, and is a step of its own: `let {name} = present(team)`; what is made of it is on the next line, `if {name}.len == 0 {{ ... }}`"
                    ),
                    Making::Turn => format!(
                        "line {line}: `in_turn` gives one of a list, the one it gave longest ago, and is a step of its own: `let {name} = in_turn(team)`; what is made of it is on the next line"
                    ),
                    _ => format!(
                        "line {line}: `random` draws one whole number between two, both included, or one of a list, and is a step of its own: `let {name} = random(1, 6)`, `let {name} = random(team)`; what is made of it is on the next line"
                    ),
                });
            }
            if matches!(what, Making::Least | Making::Worked) {
                let its = crate::staff::WORKED.to_string();
                self.asked.borrow_mut().insert(its);
            }
            if what == Making::Worked {
                let its = crate::staff::AGENTS_TOO.to_string();
                self.asked.borrow_mut().insert(its);
            }
            let what = match seed {
                Some(seed) => {
                    args.insert(0, seed);
                    Making::Seeded
                }
                None => what,
            };
            return some(Step::Made(Made {
                name,
                what,
                args,
                keys: vec![],
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let s = seal(text, key: BOX_KEY)`: made with a key.
        let with_a_key = crate::ast::WITH_A_KEY.into_iter().find(|w| {
            self.is_kw(w.word())
                && matches!(self.peek_n(1), Tok::Sym("("))
                && !self.has_fn(w.word())
        });
        if let Some(what) = with_a_key {
            let word = what.word();
            self.bump();
            self.bump();
            let named = |p: &Self| p.is_kw("key") && matches!(p.peek_n(1), Tok::Sym(":"));
            let mut args = vec![];
            while !self.is_sym(")") && !named(self) {
                args.push(self.expr()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
            let mut keys = vec![];
            if named(self) {
                self.bump();
                self.bump();
                match self.eat_sym("[") {
                    false => keys.push(self.key_var()?),
                    true => {
                        while !self.eat_sym("]") {
                            keys.push(self.key_var()?);
                            if !self.eat_sym(",") {
                                self.expect_sym("]")?;
                                break;
                            }
                        }
                    }
                }
                self.eat_sym(",");
            }
            let closed = self.eat_sym(")");
            let (wants, form) = match what {
                Making::Seal => (1, format!("let {name} = seal(text, key: BOX_KEY)")),
                Making::Unseal => (1, format!("let {name} = unseal(sealed, key: BOX_KEY)")),
                Making::Sign => (1, format!("let {name} = sign(text, key: BOX_KEY)")),
                _ => (2, format!("let {name} = signed(text, mark, key: BOX_KEY)")),
            };
            if !closed
                || args.len() != wants
                || keys.is_empty()
                || self.goes_on(0)
                || ty.as_ref().is_some_and(|t| *t != what.ty())
            {
                return Err(format!(
                    "line {line}: `{word}` is a step of its own, and names the variable of the machine that holds the key: `{form}`; what is made of it is on the next line"
                ));
            }
            if let Some(k) = keys.iter().find(|k| !crate::ast::is_variable(&k.var)) {
                return Err(format!(
                    "line {line}: `key: {}`: a variable of the machine is written in capitals, digits and `_` (BOX_KEY). The key itself is never in a program",
                    k.var
                ));
            }
            if keys.len() > 1 && matches!(what, Making::Seal | Making::Sign) {
                return Err(format!(
                    "line {line}: `{word}` makes one, with one key: `{form}`. Several keys are for reading, while one is changed for another: `unseal(sealed, key: [NEW_KEY, OLD_KEY])`"
                ));
            }
            return some(Step::Made(Made {
                name,
                what,
                args,
                keys,
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let b = env("BUCKET", "claims")`: a setting of the machine.
        if self.is_kw("env") && matches!(self.peek_n(1), Tok::Sym("(")) && !self.has_fn("env") {
            self.bump();
            self.bump();
            let var = match self.peek() {
                Tok::Str(v) => v.clone(),
                _ => String::new(),
            };
            let mut args = vec![];
            while !self.is_sym(")") {
                args.push(self.expr()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
            self.expect_sym(")")?;
            if let Some(first) = args.first_mut() {
                *first = Expr::Lit(Value::from(var.clone()));
            }
            if var.is_empty()
                || args.len() > 2
                || self.goes_on(0)
                || ty.as_ref().is_some_and(|t| *t != Type::Text)
            {
                return Err(format!(
                    "line {line}: `env` reads a variable of the machine, named in the program, as a Text, and is a step of its own: `let {name} = env(\"CLAIMS_BUCKET\")`, or `env(\"CLAIMS_BUCKET\", \"claims\")` with what stands for it where it is not set; what is made of it is on the next line"
                ));
            }
            if !crate::ast::is_variable(&var) {
                return Err(format!(
                    "line {line}: `env(\"{var}\")`: a variable of the machine is written in capitals, digits and `_` (\"CLAIMS_BUCKET\")"
                ));
            }
            let secret = [
                "KEY",
                "TOKEN",
                "SECRET",
                "PASSWORD",
                "PASSWD",
                "CREDENTIALS",
            ];
            if secret.iter().any(|w| var.ends_with(w)) {
                return Err(format!(
                    "line {line}: `env(\"{var}\")`: what a workflow reads stands on its record, where a key must not be. A key is named where it is used and read by nobody else: `key: {var}` in an `api`, an `agent` or a `tools` set, or in `seal(text, key: {var})` and `sign(text, key: {var})`"
                ));
            }
            return some(Step::Made(Made {
                name,
                what: Making::Setting,
                args,
                keys: vec![],
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        let what = [
            Making::Id,
            Making::Moment,
            Making::Length,
            Making::Run,
            Making::Version,
            Making::This,
        ]
        .into_iter()
        .find(|w| self.is_kw(w.word()) && !self.has_fn(w.word()));
        if let Some(what) = what.filter(|w| {
            ty.as_ref().is_none_or(|t| *t == w.ty())
                && matches!(self.peek_n(1), Tok::Sym("("))
                && matches!(self.peek_n(2), Tok::Sym(")"))
                && !self.goes_on(3)
        }) {
            for _ in 0..3 {
                self.bump();
            }
            if what == Making::This {
                let its = crate::marks::THIS.to_string();
                self.asked.borrow_mut().insert(its);
            }
            return some(Step::Made(Made {
                name,
                what,
                args: vec![],
                keys: vec![],
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let w = fixes.figures()`: the work figures of a queue.
        if ty.is_none()
            && matches!(self.peek(), Tok::Ident(q) if self.is_queue(q))
            && matches!(self.peek_n(1), Tok::Sym("."))
            && matches!(self.peek_n(2), Tok::Ident(m) if m == "figures")
            && matches!(self.peek_n(3), Tok::Sym("("))
            && matches!(self.peek_n(4), Tok::Sym(")"))
        {
            let queue = self.ident()?;
            for _ in 0..4 {
                self.bump();
            }
            return some(Step::Keep(Keep {
                was: false,
                op: KeepOp::Count { queue, bind: name },
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let s = reviews.status(key)`: the state of an item, on record.
        if ty.is_none()
            && matches!(self.peek(), Tok::Ident(q) if self.is_queue(q))
            && matches!(self.peek_n(1), Tok::Sym("."))
            && matches!(self.peek_n(2), Tok::Ident(m) if m == "status")
            && matches!(self.peek_n(3), Tok::Sym("("))
        {
            let queue = self.ident()?;
            self.bump();
            self.bump();
            self.bump();
            let key = self.expr()?;
            self.expect_sym(")")?;
            return some(Step::Keep(Keep {
                was: false,
                op: KeepOp::Look {
                    queue,
                    key,
                    bind: name,
                },
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        // `let a = account.status(user)`: how a run of that workflow stands.
        if ty.is_none()
            && matches!(self.peek(), Tok::Ident(_))
            && matches!(self.peek_n(1), Tok::Sym("."))
            && self.is_kw_at(2, "status")
            && matches!(self.peek_n(3), Tok::Sym("("))
            && !self.has_fn("status")
        {
            let workflow = self.ident()?;
            self.bump();
            self.bump();
            let which = self.which_run(&format!("{workflow}.status"))?;
            return some(Step::Keep(Keep {
                was: false,
                op: KeepOp::Stand {
                    workflow,
                    which,
                    bind: name,
                },
                line,
                num: next_num(n),
                def: self.fingerprint(start),
            }));
        }
        Ok(None)
    }

    /// `recall users...`, `remember users(...)`, `forget users(...)`.
    fn is_memory_step(&self) -> bool {
        let verb = matches!(self.peek(), Tok::Ident(k) if matches!(k.as_str(), "recall" | "remember" | "forget"));
        let kept = matches!(self.peek_n(1), Tok::Ident(_));
        verb && kept
            && match self.peek_n(2) {
                Tok::Sym("(" | "->") => true,
                Tok::Ident(w) => matches!(w.as_str(), "similar" | "top" | "where"),
                _ => false,
            }
    }

    /// `(Order { id: "o-1" })`: what a signal carries, which is one value and
    /// not inputs by name.
    fn one_value(&mut self, what: &str) -> PResult<Expr> {
        self.expect_sym("(")?;
        if matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_n(1), Tok::Sym(":")) {
            let (line, field) = (self.line(), self.ident()?);
            return Err(format!(
                "line {line}: a signal carries one value, of the type it is declared with, and not inputs by name: `{what}(Order {{ {field}: ... }})`, where `Order` is that type"
            ));
        }
        let value = self.expr()?;
        self.expect_sym(")")?;
        Ok(value)
    }

    /// `(user)`: which run of a workflow is meant, by its id, or by what the
    /// workflow is `one per` of.
    fn which_run(&mut self, what: &str) -> PResult<Expr> {
        let line = self.line();
        self.expect_sym("(")?;
        if self.is_sym(")") {
            return Err(format!(
                "line {line}: `{what}(...)` says which run: the id `spawn` gave, or, for a workflow that is `one per` something, that"
            ));
        }
        let which = self.expr()?;
        self.eat_sym(",");
        self.expect_sym(")")?;
        Ok(which)
    }

    /// `cancel account(user) "why" -> stopped`, `tell account(user) "..." ->
    /// heard`: what a run says to another.
    #[inline(never)]
    fn step_reach(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        let verb = self.ident()?;
        let every = !matches!(self.peek_n(1), Tok::Sym("(")) && self.eat_kw("every");
        let workflow = self.ident()?;
        let which = match every {
            true => Expr::Lit(Value::Null),
            false => self.which_run(&format!("{verb} {workflow}"))?,
        };
        // What is said is on the same line: the next one may begin with a text.
        let said = matches!(self.peek(), Tok::Str(_)) || {
            let here = self.toks[self.pos - 1].line;
            self.line() == here && matches!(self.peek(), Tok::Ident(_))
        };
        let words = if said { Some(self.expr()?) } else { None };
        let bind = if self.eat_sym("->") {
            Some(self.ident()?)
        } else {
            None
        };
        let op = if every {
            KeepOp::StopEvery {
                workflow,
                reason: words,
                bind,
            }
        } else if verb == "cancel" {
            KeepOp::Stop {
                workflow,
                which,
                reason: words,
                bind,
            }
        } else {
            let Some(text) = words else {
                return Err(format!(
                    "line {line}: `tell {workflow}(...)` says something to the agents at work in that run: `tell {workflow}(...) \"Look in France only\"`"
                ));
            };
            KeepOp::Tell {
                workflow,
                which,
                text,
                bind,
            }
        };
        Ok(Step::Keep(Keep {
            was: false,
            op,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_wait(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        self.bump();
        self.bump();
        let signal = self.ident()?;
        let mut more = vec![];
        while self.is_kw("and") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
            more.push(self.ident()?);
        }
        if let (true, Tok::Ident(other)) = (self.is_kw("or"), self.peek_n(1).clone()) {
            return self.stop(&format!(
                "the first of several signals is a `race`: `race {{ wait for signal {signal} -> a ... }} or {{ wait for signal {other} -> b ... }}`; each of them as it comes, a `listen`: `listen timeout 3d {{ on {signal} -> a {{ ... }} on {other} -> b {{ ... }} }}`"
            ));
        }
        let (cond, cond_src) = if self.eat_kw("where") {
            let (e, src) = self.expr_src()?;
            (Some(e), src)
        } else {
            (None, String::new())
        };
        let fresh = self.is_kw("from") && matches!(self.peek_n(1), Tok::Ident(k) if k == "now");
        if fresh {
            self.bump();
            self.bump();
        }
        let Some((long, timeout, open)) = self.waits_at_most(line)? else {
            return Err(format!(
                "line {line}: a wait for a signal has an end, so that the run is never left waiting for ever: `wait for signal {signal} timeout 3d -> reply`"
            ));
        };
        self.expect_sym("->")?;
        let out_name = self.ident()?;
        let mut and = vec![];
        for other in more {
            if !self.eat_sym(",") {
                return self.stop(&format!(
                    "each signal it waits for has a name, in the order they are named: `wait for signal {signal} and {other} ... -> a, b`"
                ));
            }
            and.push((other, self.ident()?));
        }
        Ok(Step::WaitSignal(WaitSignal {
            signal,
            cond,
            cond_src,
            timeout,
            long,
            open,
            fresh,
            out_name,
            and,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// `timeout 3d` of a wait: how long, and as written. In a way of a
    /// `race` it may be left out, and the others end it (`true`), or in a
    /// branch of a `parallel`, where another may stop it; nowhere else (none).
    fn waits_at_most(&mut self, line: usize) -> PResult<Option<(Lasts, String, bool)>> {
        if !self.eat_kw("timeout") {
            let open = self.racing > 0;
            return Ok(open.then(|| (Lasts::Fixed, crate::inbox::NO_END.to_string(), true)));
        }
        let from = self.toks[self.pos].start;
        let takes = "from 1s to 10 years (30s, 5m, 1h, 3d)";
        let long = self.lasts("timeout", line, 1_000..=PARKED_MS, takes)?;
        let said = self.src[from..self.toks[self.pos - 1].end].to_string();
        Ok(Some((long, said, false)))
    }

    /// Takes `fixes.status(id)`, `fixes.figures()` and `loans(id)` out of a
    /// condition, and puts a name in the place of each. `each`: the names a
    /// lambda gives.
    fn queue_reads(
        &self,
        e: &mut Expr,
        each: &[String],
        out: &mut Vec<QueueRead>,
    ) -> Result<(), String> {
        let of = match &*e {
            Expr::Call(o, how, args) => match (&**o, how.as_str(), args.as_slice()) {
                (Expr::Var(q), "status", [Arg::Expr(key)]) if self.is_queue(q) => {
                    Some((q.clone(), Some(key.clone())))
                }
                (Expr::Var(q), "figures", []) if self.is_queue(q) => Some((q.clone(), None)),
                (Expr::Var(w), "status", [Arg::Expr(which)])
                    if self.is_workflow(w) && !self.has_fn("status") =>
                {
                    Some((w.clone(), Some(which.clone())))
                }
                _ => None,
            },
            Expr::Rule(m, args) => match args.as_slice() {
                [key] if self.is_memory(m) => Some((m.clone(), Some(key.clone()))),
                _ => None,
            },
            _ => None,
        };
        if let Some((queue, key)) = of {
            let mut read = vec![];
            if let Some(k) = &key {
                crate::expr::reads(k, &mut vec![], &mut read);
            }
            let one = read.iter().find(|n| each.contains(n));
            if let Some(x) = one.filter(|_| self.is_memory(&queue)) {
                return Err(format!(
                    "`{queue}(...)` is read once each time this is asked, so its key cannot be `{x}`, one of a list: wait for each, `for {x} in ... parallel 10 {{ wait until {queue}({x}) != none timeout 3d }}`"
                ));
            }
            if let Some(x) = one.filter(|_| self.is_workflow(&queue)) {
                return Err(format!(
                    "`{queue}.status(...)` is read once each time this is asked, so the run it names cannot be `{x}`, one of a list: wait for each, `for {x} in ... parallel 10 {{ wait until !{queue}.status({x}).alive timeout 3d }}`"
                ));
            }
            if let Some(x) = one {
                return Err(format!(
                    "`{queue}.status(...)` is read once each time this is asked, so its key cannot be `{x}`, one of a list: wait for each, `for {x} in ... parallel 10 {{ wait until {queue}.status({x}).state == \"done\" timeout 3d }}`, or for all of the queue, `{queue}.figures().open == 0`"
                ));
            }
            let same =
                |l: &&QueueRead| l.queue == queue && format!("{:?}", l.key) == format!("{key:?}");
            let bind = match out.iter().find(same) {
                Some(l) => l.bind.clone(),
                None => {
                    let bind = format!("{queue}\u{b7}{}", out.len());
                    out.push(QueueRead {
                        queue,
                        key,
                        bind: bind.clone(),
                    });
                    bind
                }
            };
            *e = Expr::Var(bind);
            return Ok(());
        }
        for (inner, named) in e.inner_mut() {
            let each: Vec<String> = each.iter().cloned().chain(named).collect();
            self.queue_reads(inner, &each, out)?;
        }
        Ok(())
    }

    /// What follows `when` or `on change`, in a workflow.
    #[inline(never)]
    fn when_listen(&mut self, holds: bool, line: usize) -> PResult<WhenListen> {
        let word = if holds { "when" } else { "on change" };
        let (mut on, src) = self.expr_src()?;
        let mut looks = vec![];
        self.queue_reads(&mut on, &[], &mut looks)
            .map_err(|m| format!("line {line}: `{word} {src}`: {m}"))?;
        if !self.is_kw("as") {
            return self.stop(&format!(
                "`{word} {src}` says as whom the run is begun: `{word} {src} as owner`"
            ));
        }
        self.bump();
        Ok(WhenListen {
            holds,
            on,
            src,
            looks,
            role: self.ident()?,
            line,
        })
    }

    /// `connect shop with token`: from here on, to the end of the block, the
    /// calls of `shop` carry this secret. Held as a value of the block, under
    /// a name that no program can write.
    #[inline(never)]
    fn step_connect_with(&mut self, line: usize) -> PResult<Step> {
        self.bump();
        let set = self.ident()?;
        self.bump();
        let (with, _) = self.expr_src()?;
        let name = crate::accounts::key(&set);
        Ok(Step::Let(name, with, line, Some(Type::Secret)))
    }

    /// `connect calendar for user "To put the meeting in your calendar."
    /// timeout 2d -> connected`: until that person is signed in there.
    #[inline(never)]
    fn step_connect(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let set = self.ident()?;
        self.bump();
        let (who, src) = self.expr_src()?;
        let said = format!("connect {set} for {src}");
        let why = match matches!(self.peek(), Tok::Str(_)) {
            true => {
                let raw = self.raw_string()?;
                Some(self.parts(&raw, line)?)
            }
            false => None,
        };
        let Some((long, timeout, open)) = self.waits_at_most(line)? else {
            return Err(format!(
                "line {line}: a person signs in when they get to it, or never: `{said}` says how long the run waits for them, `{said} \"What it is for.\" timeout 2d -> connected`"
            ));
        };
        let out_name = match self.eat_sym("->") {
            true => Some(self.ident()?),
            false => None,
        };
        let bind = format!("{set}\u{b7}0");
        Ok(Step::WaitHeld(Box::new(WaitHeld {
            cond: Expr::Var(bind.clone()),
            cond_src: said,
            connect: Some(Connect {
                set: set.clone(),
                why,
            }),
            looks: vec![QueueRead {
                queue: set,
                key: Some(who),
                bind,
            }],
            timeout,
            long,
            open,
            out_name,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        })))
    }

    /// `wait until desk.free > 0 timeout 3d -> held`, its condition read.
    #[inline(never)]
    fn step_wait_held(
        &mut self,
        n: &mut usize,
        line: usize,
        start: usize,
        (mut cond, cond_src): (Expr, String),
    ) -> PResult<Step> {
        let mut looks = vec![];
        self.queue_reads(&mut cond, &[], &mut looks)
            .map_err(|m| format!("line {line}: `wait until {cond_src}`: {m}"))?;
        let Some((long, timeout, open)) = self.waits_at_most(line)? else {
            return Err(format!(
                "line {line}: a wait until something holds has an end, so that the run is never left waiting for ever: `wait until {cond_src} timeout 3d -> held`"
            ));
        };
        let out_name = match self.eat_sym("->") {
            true => Some(self.ident()?),
            false => None,
        };
        Ok(Step::WaitHeld(Box::new(WaitHeld {
            cond,
            cond_src,
            connect: None,
            looks,
            timeout,
            long,
            open,
            out_name,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        })))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_follow(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let tool = self.ident()?;
        let args = self.named_args()?;
        self.expect_sym("->")?;
        let out_name = self.ident()?;
        self.expect_sym(":")?;
        let out_type = self.ty()?;
        let look = vec![Step::Call(CallStep {
            tool,
            args,
            out_name,
            out_type,
            on_fail: None,
            within: None,
            quiet: None,
            shared: None,
            metadata: None,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        })];
        let (mut every, mut within, mut until) = (None, None, None);
        let mut wake = None;
        loop {
            if self.is_kw("every") && every.is_none() {
                self.bump();
                let Tok::Dur(d) = self.bump() else {
                    return Err(format!(
                        "line {line}: `every` takes a duration: `every 30m`"
                    ));
                };
                every = Some(d);
            } else if self.is_kw("for") && within.is_none() {
                self.bump();
                let Tok::Dur(d) = self.bump() else {
                    return Err(format!("line {line}: `for` takes a duration: `for 2d`"));
                };
                within = Some(d);
            } else if self.is_kw("until") && until.is_none() {
                self.bump();
                until = Some(self.expr_src()?);
            } else if self.is_kw("wake")
                && matches!(self.peek_n(1), Tok::Ident(k) if k == "on")
                && wake.is_none()
            {
                self.bump();
                self.bump();
                let signal = self.ident()?;
                self.expect_kw("as")?;
                let bind = self.ident()?;
                let (cond, cond_src) = if self.eat_kw("where") {
                    let (e, src) = self.expr_src()?;
                    (Some(e), src)
                } else {
                    (None, String::new())
                };
                wake = Some(FollowWake {
                    signal,
                    bind,
                    cond,
                    cond_src,
                });
            } else {
                break;
            }
        }
        let (Some(every), Some(within), Some((until, until_src))) = (every, within, until) else {
            return Err(format!(
                "line {line}: a `follow` says how often, for how long and until what: `follow get_pr(id: id) -> pr: Pr every 30m for 2d until pr.checks == \"green\"`"
            ));
        };
        for (what, d) in [("every", &every), ("for", &within)] {
            if !crate::expr::duration_ms(d).is_some_and(|ms| (1_000..=PARKED_MS).contains(&ms)) {
                return Err(format!(
                    "line {line}: `{what}` takes from 1s to 10 years (30m, 6h, 2d)"
                ));
            }
        }
        let steps = if self.is_sym("{") {
            self.block(n)?
        } else {
            vec![]
        };
        Ok(Step::Follow(Follow {
            look,
            every,
            within,
            until,
            until_src,
            wake,
            steps,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// `lock account(id: Text)`, `lock deploy`, `lock gpu at most 2`.
    fn lock_decl(&mut self, f: &mut File) -> PResult<()> {
        let line = self.line();
        self.bump();
        let name = self.ident()?;
        let mut params = vec![];
        if self.eat_sym("(") {
            while !self.is_sym(")") {
                let p = self.ident()?;
                self.expect_sym(":")?;
                params.push((p, self.ty()?));
                if !self.eat_sym(",") {
                    break;
                }
            }
            self.expect_sym(")")?;
        }
        let mut most = None;
        if self.is_kw("at") && matches!(self.peek_n(1), Tok::Ident(w) if w == "most") {
            self.bump();
            self.bump();
            let n = self.int()?;
            if n < 1 {
                return Err(format!(
                    "line {line}: `at most {n}`: nobody could ever hold `{name}`; say how many runs may at once, 1 or more"
                ));
            }
            most = Some(n);
        }
        let mut guards = vec![];
        if self.is_kw("guards") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
            loop {
                guards.push(self.ident()?);
                if !self.eat_sym(",") {
                    break;
                }
            }
        }
        f.locks.push(LockDecl {
            name,
            params,
            most,
            guards,
            public: false,
            of: None,
            line,
        });
        Ok(())
    }

    /// `together { close jobs j done  add bills b  emit billed(b) }`.
    #[inline(never)]
    fn step_together(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let num = next_num(n);
        let steps = self.block(n)?;
        if steps.is_empty() {
            return Err(format!("line {line}: `together {{ }}` has no step"));
        }
        if let Some(Step::Emit(e)) =
            (steps.iter()).find(|s| matches!(s, Step::Emit(e) if e.sent.is_some()))
        {
            return Err(format!(
                "line {}: a signal of a `together` is said once all of it is kept, and nothing of it fails after that: `emit {}(...) sent within ...` stands after the block",
                e.line, e.signal
            ));
        }
        let beside = self.pos > 0 && self.toks[self.pos - 1].line == self.line();
        if beside && self.is_kw("on") && self.is_kw_at(1, "fail") {
            return self.err("what is done when a `together` fails is said of a `try` around it: `try { together { ... } } on fail { retry 2 backoff 5s }`");
        }
        Ok(Step::Hold(Hold {
            bind: None,
            whole: true,
            on: vec![],
            within: None,
            who: None,
            steps,
            els: None,
            line,
            else_line: 0,
            num,
            def: self.fingerprint(start),
        }))
    }

    /// Whether a `hold` begins here, and not a value named `hold` with the next
    /// step below it.
    fn holds_a_lock(&self, at: usize) -> bool {
        matches!((self.toks.get(at), self.toks.get(at + 1)), (Some(h), Some(l))
            if matches!(&h.tok, Tok::Ident(k) if k == "hold")
                && matches!(l.tok, Tok::Ident(_))
                && h.line == l.line)
    }

    /// `undo { call cancel(id: booking.id) }`.
    #[inline(never)]
    fn step_undo(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let num = next_num(n);
        // Alone, it is of the step above it (`puts_back`).
        let steps = match self.is_sym("{") {
            true => self.block(n)?,
            false => vec![],
        };
        let alone = self.pos == start + 1;
        let mut words = std::collections::BTreeSet::new();
        for t in &self.toks[start..self.pos] {
            match &t.tok {
                Tok::Ident(w) => {
                    words.insert(w.clone());
                }
                // What is read between the braces of a text.
                Tok::Str(s) if s.contains('{') => words.extend(
                    s.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .filter(|w| !w.is_empty())
                        .map(String::from),
                ),
                _ => {}
            }
        }
        Ok(Step::Undo(Undo {
            steps,
            back: if alone { vec![num] } else { vec![] },
            words: words.into_iter().collect(),
            line,
            num,
            def: self.fingerprint(start),
        }))
    }

    /// What a `hold` asks for, and how long it waits: `account(id) shared,
    /// till within 10m`, `desk(one of team) -> who`.
    #[inline(never)]
    #[allow(clippy::type_complexity)]
    fn locks_asked(
        &mut self,
        line: usize,
    ) -> PResult<(Vec<HoldOn>, Option<Within>, Option<String>)> {
        let mut on = vec![];
        loop {
            let lock = self.ident()?;
            let (mut args, mut one) = (vec![], None);
            if self.eat_sym("(") {
                while !self.is_sym(")") {
                    // `desk(one of team)`: whichever has the least to do.
                    if self.is_kw("one") && matches!(self.peek_n(1), Tok::Ident(w) if w == "of") {
                        if one.replace(args.len()).is_some() {
                            return Err(format!("line {line}: `{lock}` is held for one of one list: `one of` stands once"));
                        }
                        self.bump();
                        self.bump();
                    }
                    args.push(self.expr()?);
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(")")?;
            }
            let shared = self.eat_kw("shared");
            on.push(HoldOn {
                lock,
                args,
                one,
                shared,
            });
            if !self.eat_sym(",") {
                break;
            }
        }
        let within = if self.eat_kw("within") {
            if self.is_sym("{") {
                return Err(format!(
                    "line {line}: `within` says how long to wait for the lock: `within 30s`, `within n * 1s`, or `within 0s` to go on at once"
                ));
            }
            let from = self.toks[self.pos].start;
            let how = self.lasts("within", line, 0..=PARKED_MS, "up to 10 years, how long to wait for the lock (`within 30s`, `within n * 1s`, or `within 0s` to go on at once)")?;
            let end = self.toks[self.pos - 1].end;
            Some(Within {
                time: self.src[from..end].to_string(),
                how,
            })
        } else {
            None
        };
        let any = on.iter().any(|o| o.one.is_some());
        if any && on.len() > 1 {
            return Err(format!(
                "line {line}: `hold {}` with a `one of`: it asks for one lock. Another is held around it, or inside it: `hold {} {{ hold {}(one of ...) -> who {{ ... }} }}`",
                on.iter().map(|o| o.lock.as_str()).collect::<Vec<_>>().join(", "),
                on.iter().find(|o| o.one.is_none()).map_or("other", |o| o.lock.as_str()),
                on.iter().find(|o| o.one.is_some()).map_or("desk", |o| o.lock.as_str()),
            ));
        }
        let who = match self.eat_sym("->") {
            true => Some(self.ident()?),
            false => None,
        };
        match (any, &who) {
            (true, None) => {
                return self.stop("which of them it was is said by name: `hold desk(one of team) -> who { ... }`")
            }
            (false, Some(who)) => {
                return Err(format!(
                    "line {line}: `-> {who}` names which one of several was had: `hold desk(one of team) -> {who} {{ ... }}`. What the steps of a `hold` hand out is named before it: `{who} = hold {} {{ ... yield x }}`",
                    on[0].lock
                ))
            }
            _ => {}
        }
        Ok((on, within, who))
    }

    /// `hold account(id), prices shared within 10m { ... } else { ... }`.
    #[inline(never)]
    fn step_hold(&mut self, bind: Option<String>, n: &mut usize, line: usize) -> PResult<Step> {
        // `name = hold`: the name is part of what the step is.
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        self.bump();
        let num = next_num(n);
        let (on, within, who) = self.locks_asked(line)?;
        if !self.is_sym("{") {
            return self.expected("expected `{` and the steps played while the lock is held (`hold account(id) { ... }`, `hold prices shared { ... }`, `hold deploy within 10m { ... }`)");
        }
        let steps = self.block(n)?;
        let else_line = if self.is_kw("else") { self.line() } else { 0 };
        let els = if self.eat_kw("else") {
            Some(self.block(n)?)
        } else {
            None
        };
        Ok(Step::Hold(Hold {
            bind,
            whole: false,
            on,
            within,
            who,
            steps,
            els,
            line,
            else_line,
            num,
            // The whole of it: played again with other steps in it, it holds
            // its locks again.
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_propose(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        // `propose rule refunds auto when cents <= 5000 because "..."`
        let start = self.pos;
        self.bump();
        self.bump();
        let rule = self.ident()?;
        let level = self.level()?;
        let when = if self.eat_kw("when") {
            Some(self.expr_src()?.1)
        } else {
            None
        };
        if !self.eat_kw("because") {
            return Err(format!(
                "line {line}: a proposal says why: `propose rule {rule} {} because \"...\"`",
                level.word()
            ));
        }
        let because = self.expr()?;
        Ok(Step::Keep(Keep {
            was: false,
            op: KeepOp::Propose {
                name: format!("propose_{rule}"),
                rule,
                level,
                when,
                because,
            },
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_note(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let first = self.ident()?;
        // `note care.last_run = today`: a note of the shared notes `care`.
        let (set, name) = if self.eat_sym(".") {
            (Some(first), self.ident()?)
        } else {
            (None, first)
        };
        let (add, value) = self.new_value()?;
        let anyway = self.eat_kw("anyway");
        Ok(Step::Keep(Keep {
            was: false,
            op: KeepOp::Note {
                set,
                name,
                add,
                anyway,
                value,
            },
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// Whether the step moves work that people have: `release fine`, `pass
    /// fixes f to "ben"`, all of it on one line.
    fn moving(&self) -> Option<Moving> {
        let Tok::Ident(word) = self.peek() else {
            return None;
        };
        let (_, how) = Moving::ALL.into_iter().find(|(w, _)| w == word)?;
        let named = matches!(self.peek_n(1), Tok::Ident(_));
        let here = self.toks.get(self.pos + 1).map(|t| t.line);
        (named && here == Some(self.line())).then_some(how)
    }

    /// `release fine "the case has changed" -> moved`, `pass fine to "ben"
    /// fresh`, `restart fixes f`.
    #[inline(never)]
    fn step_move(&mut self, n: &mut usize, line: usize, how: Moving) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let word = how.word();
        let name = self.ident()?;
        let of = match self.is_queue(&name) {
            true => Moved::Item {
                queue: name.clone(),
                item: self.expr()?,
            },
            false => Moved::Ask(name.clone()),
        };
        let what = match &of {
            Moved::Item { .. } => format!("{word} {name} item"),
            Moved::Ask(_) => format!("{word} {name}"),
        };
        let to = match (how, self.eat_kw("to")) {
            (Moving::Pass, true) => Some(self.move_to()?),
            (Moving::Pass, false) => {
                return self.err(&format!(
                    "`{word}` says to whom: `{what} to \"ben\"`, or `{what} to manager` for a role"
                ))
            }
            (_, true) => {
                return self.stop(&format!(
                "`{word}` goes to nobody in particular: `pass {} to ...` names whoever is to do it",
                &what[word.len() + 1..]
            ))
            }
            _ => None,
        };
        if how == Moving::Restart && self.is_kw("fresh") {
            return self.stop(&format!(
                "what is begun again is always `fresh`: `{what} \"why\"`"
            ));
        }
        let fresh = self.eat_kw("fresh");
        let reason = match self.peek() {
            Tok::Str(_) => Some(self.expr()?),
            _ => None,
        };
        let bind = match self.eat_sym("->") {
            true => Some(self.ident()?),
            false => None,
        };
        Ok(Step::Keep(Keep {
            was: false,
            op: KeepOp::Move(Box::new(Moves {
                how,
                of,
                to,
                fresh,
                reason,
                bind,
                aims: vec![],
            })),
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// Whom work is passed on to: a person, or a role and perhaps who of it.
    fn move_to(&mut self) -> PResult<MoveTo> {
        if let (Tok::Ident(w), Tok::Sym("(")) = (self.peek().clone(), self.peek_n(1)) {
            if crate::math::function(&w).is_none() {
                self.bump();
                let people = self.asked_of(&w)?;
                return Ok(MoveTo::Role(w, people));
            }
        }
        Ok(MoveTo::One(self.expr()?))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_mark(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        // `mark fixes f stage "..." next "..."`, `refuse pricing p "why"`.
        let start = self.pos;
        let Tok::Ident(verb) = self.bump() else {
            unreachable!()
        };
        let queue = self.ident()?;
        let item = self.expr()?;
        let op = if verb == "mark" {
            let (_, work) = self.work(line, false)?;
            if work.is_empty() {
                return Err(format!(
                    "line {line}: `mark {queue} ...` says what changes: `priority high`, `due in 2d`, `assign \"ana\"`, `stage \"waiting for approval\"`, `next \"...\"`, `evidence ...` or `comment \"...\"`"
                ));
            }
            KeepOp::Mark {
                queue,
                item,
                work: Box::new(work),
            }
        } else {
            if !matches!(self.peek(), Tok::Str(_)) {
                return Err(format!(
                    "line {line}: an item refused says why, for whoever handed it: `refuse {queue} item \"not a price question\"`"
                ));
            }
            KeepOp::Refuse {
                queue,
                item,
                reason: self.expr()?,
            }
        };
        Ok(Step::Keep(Keep {
            was: false,
            op,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_hand(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        // `hand fixes f to pricing within 1d done within 3d else notify
        // owner "..."`, or `hand f to pricing ...` for an item that is in
        // no queue of the sender's.
        let start = self.pos;
        self.bump();
        let from = match (self.peek().clone(), self.peek_n(1).clone()) {
            (Tok::Ident(q), Tok::Ident(t)) if self.is_queue(&q) && t != "to" => {
                self.bump();
                Some(q)
            }
            _ => None,
        };
        let item = self.expr()?;
        if !self.eat_kw("to") {
            return Err(format!(
                "line {line}: `hand` says to which queue: `hand fixes f to pricing within 1d`"
            ));
        }
        let queue = self.ident()?;
        let dur = |p: &mut Self, what: &str| -> PResult<String> {
            match p.bump() {
                Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms > 0) => Ok(d),
                _ => Err(format!(
                    "line {line}: `{what}` takes a duration: `hand fixes f to {queue} within 1d done within 3d`"
                )),
            }
        };
        let (mut accept, mut finish, mut late) = (None, None, None);
        loop {
            if self.is_kw("within") && accept.is_none() {
                self.bump();
                accept = Some(dur(self, "within")?);
            } else if self.is_kw("done")
                && finish.is_none()
                && matches!(self.peek_n(1), Tok::Ident(w) if w == "within")
            {
                self.bump();
                self.bump();
                finish = Some(dur(self, "done within")?);
            } else if self.is_kw("else") && late.is_none() {
                late = Some(self.late(line)?);
            } else {
                break;
            }
        }
        if accept.is_none() && finish.is_none() && late.is_some() {
            return Err(format!(
                "line {line}: `else ...` is for a time that passes: say it, `within 1d` (to take it) or `done within 3d`"
            ));
        }
        let (reason, work) = self.work(line, true)?;
        Ok(Step::Keep(Keep {
            was: false,
            op: KeepOp::Hand {
                from,
                queue,
                item,
                accept,
                finish,
                late,
                reason,
                work: Box::new(work),
            },
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_add(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let step = self.step_added(n, line)?;
        if let Step::Keep(Keep { op, .. }) = &step {
            let said = match op {
                KeepOp::Put { reason, .. } | KeepOp::Close { reason, .. } => reason.is_some(),
                _ => true,
            };
            self.why_is_a_text(said)?;
        }
        Ok(step)
    }

    /// `return race { ... }`: what a block of steps gives has a name first,
    /// and what a step gives.
    fn a_name_first(&self, gives: &str, given: &str) -> PResult<()> {
        let beside = self.pos > 0 && self.line() == self.toks[self.pos - 1].line;
        match (self.peek(), self.peek_n(1)) {
            (Tok::Ident(w), Tok::Sym("{") | Tok::Ident(_)) if beside && w == "try" => {
                self.stop(&format!("what a `try` gives has a name first, and the name is {given}: `done = try {{ ... }} on fail {{ ... }}`, then `{gives} done`"))
            }
            (Tok::Ident(w), Tok::Ident(_)) if beside && w == "for" => {
                self.stop(&format!("what a loop gives has a name first, and the name is {given}: `done = for x in xs {{ ... yield x }}`, then `{gives} done`"))
            }
            (Tok::Ident(w), Tok::Ident(_)) if beside && matches!(w.as_str(), "ask" | "task" | "call" | "run") => {
                let how = match w.as_str() {
                    "ask" => "ask owner -> said: Text { label: \"...\" }",
                    "task" => "task write -> said: Text { ... }",
                    "call" => "call look(id: 1) -> said: Text",
                    _ => "run part(id: 1) -> said",
                };
                self.stop(&format!(
                    "`{w}` is a step of its own, and what it gives has a name: `{how}`, then `{gives} said`"
                ))
            }
            (Tok::Ident(w), Tok::Sym("{")) if matches!(w.as_str(), "race" | "parallel" | "repeat" | "listen" | "stages") => {
                self.stop(&format!(
                    "what a `{w}` gives has a name first, and the name is {given}: `done = {w} {{ ... }}`, then `{gives} done`"
                ))
            }
            _ => Ok(()),
        }
    }

    /// `close fixes f done how`: a word left on the line of a step that
    /// takes a reason, where none was read.
    fn why_is_a_text(&self, said: bool) -> PResult<()> {
        let here = self.pos.checked_sub(1).map(|i| self.toks[i].line);
        match self.peek() {
            Tok::Ident(w)
                if !said
                    && here == Some(self.line())
                    && !habits::STEPS.contains(&w.as_str())
                    && !matches!(self.peek_n(1), Tok::Sym("="))
                    && !habits::KEPT.contains(&w.as_str()) =>
            {
                if matches!(self.peek_n(1), Tok::Sym("(")) {
                    let takes = match w.as_str() {
                        "expires" | "due" => "a time that is worked out has a name first",
                        _ => "what is worked out has a name first",
                    };
                    return self.stop(&format!(
                        "{takes}: `let when = ...` on the line above, and `{w} when` here"
                    ));
                }
                self.stop(&format!(
                    "the reason is a text, in quotes: `\"{{{w}}}\"` for the one that `{w}` holds"
                ))
            }
            _ => Ok(()),
        }
    }

    #[inline(never)]
    fn step_added(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        let Tok::Ident(verb) = self.bump() else {
            unreachable!()
        };
        let queue = self.ident()?;
        let item = self.expr()?;
        let mut replacing = verb != "close" && self.eat_kw("replacing");
        let op = match verb.as_str() {
            "add" => {
                let (reason, work) = self.work(line, true)?;
                replacing |= self.eat_kw("replacing");
                KeepOp::Put {
                    queue,
                    item,
                    until: None,
                    reason,
                    work: Box::new(work),
                    replacing,
                }
            }
            "defer" => {
                let until = self.until(line)?;
                let (reason, work) = self.work(line, true)?;
                replacing |= self.eat_kw("replacing");
                KeepOp::Put {
                    queue,
                    item,
                    until: Some(until),
                    reason,
                    work: Box::new(work),
                    replacing,
                }
            }
            _ => {
                let done = if self.eat_kw("done") {
                    true
                } else if self.eat_kw("blocked") {
                    false
                } else {
                    return Err(format!(
                        "line {line}: `close {queue} ...` says how: `done` or `blocked \"why\"`"
                    ));
                };
                let (reason, work) = self.work(line, true)?;
                if !done && reason.is_none() {
                    return Err(format!(
                        "line {line}: an item closed `blocked` says why, for whoever looks at it: `close {queue} item blocked \"the store never connected\"`"
                    ));
                }
                let anyway = self.eat_kw("anyway");
                KeepOp::Close {
                    queue,
                    item,
                    done,
                    reason,
                    work: Box::new(work),
                    anyway,
                }
            }
        };
        Ok(Step::Keep(Keep {
            was: false,
            op,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// `parallel { a  b  c }`: each step begins at once. `parallel { ... } and
    /// { ... }`: so does each block, whose own steps follow one another.
    #[inline(never)]
    fn step_parallel(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        if self.is_sym("{") && matches!(self.peek_n(1), Tok::Sym("{")) {
            self.bump();
            return self.stop("steps that follow one another beside others are a block of their own: `parallel { a  b } and { c }`; `parallel { a  c }` begins each step at once");
        }
        let (mut list, headed) = self.branches(n, line)?;
        // (One with a name is a stretch of steps that a `stop` elsewhere may
        // end: that one does is seen once the program is whole.)
        let named = list.len() == 1 && list[0].name.is_some() && list[0].cond.is_none();
        if headed && list.len() < 2 && !named {
            return Err(format!(
                "line {line}: this `parallel` has one branch, and nothing goes on beside it: `parallel {} {{ ... }} and {{ ... }}`",
                list[0].head(&list)
            ));
        }
        if headed {
            let whole = self.branched(list, line, start);
            return self.ends(whole);
        }
        if list.len() > 1 {
            let list = list.into_iter().map(|b| Step::Seq(b.steps)).collect();
            let whole = self.side_by_side(list, line, start);
            return self.ends(whole);
        }
        let first = std::mem::take(&mut list[0].steps);
        if self.is_kw("or") && matches!(self.peek_n(1), Tok::Sym("{")) {
            return Err(format!(
                "line {}: the branches of a `parallel` are joined by `and`, for all of them are waited for: `parallel {{ ... }} and {{ ... }}`; `race {{ ... }} or {{ ... }}` goes on with the first to end",
                self.line()
            ));
        }
        for s in &first {
            let word = match s {
                Step::Let(..) => "let",
                Step::Ensure(..) => "ensure",
                Step::Fail(..) => "fail",
                Step::Return(..) => "return",
                Step::Yield(..) => "yield",
                Step::Break(_) => "break",
                Step::Continue(_) => "continue",
                _ => continue,
            };
            return Err(format!(
                "line {}: each step of a `parallel` block begins at once, so {} `{word}` there follows nothing: steps that follow one another are a branch, `parallel {{ ... }} and {{ ... }}`",
                s.line(),
                if word == "ensure" { "an" } else { "a" }
            ));
        }
        let whole = self.side_by_side(first, line, start);
        self.ends(whole)
    }

    /// The outermost of what goes on side by side answers for every wait in it.
    fn ends(&self, whole: Step) -> PResult<Step> {
        if self.racing == 0 {
            branches::end_some_day(&whole)?;
        }
        Ok(whole)
    }

    /// A branch of `step`, out of line: each arm inlined there made the
    /// one frame of `step` large enough to overflow a small stack in a debug build.
    #[inline(never)]
    fn step_start(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        // `start wf(args) -> job` … `await job -> out`: the workflow
        // begins now and what is written up to its `await` goes on beside
        // it. It is a `parallel` of the two, so nothing new can be lost:
        // a start with no await does not compile.
        let start = self.pos;
        self.bump();
        if let (Tok::Ident(run), Tok::Ident(wf)) = (self.peek(), self.peek_n(1)) {
            if run == "run" {
                return self.stop(&format!(
                    "`start` begins a workflow by its name: `start {wf}(...) -> job`, and `await job -> name` takes what it gives"
                ));
            }
        }
        let target = self.ident()?;
        let (args, names) = self.given(&target)?;
        self.expect_sym("->")?;
        let job = self.ident()?;
        let num = next_num(n);
        let mut between = vec![];
        loop {
            if self.is_sym("}") || matches!(self.peek(), Tok::Eof) {
                return Err(format!(
                    "line {line}: `start {target}(...) -> {job}` is not awaited: write `await {job} -> name` in the same block, so that nothing started is left behind"
                ));
            }
            if self.is_kw("await") && matches!(self.peek_n(1), Tok::Ident(_)) {
                let at = self.line();
                self.awaited_first(&job);
                self.bump();
                let name = self.ident()?;
                if name != job {
                    return Err(format!(
                        "line {at}: `await {name}`: `{job}` was started after it and is still open: awaits that follow each other are in any order, and before anything else is done, what is started last is awaited first"
                    ));
                }
                break;
            }
            let step = self.step(n)?;
            if matches!(step, Step::Return(..) | Step::Yield(..))
                || matches!(&step, Step::Run(r) if r.again)
            {
                return Err(format!(
                    "line {line}: `start {target}(...) -> {job}` is never awaited before the block hands something out: write `await {job} -> name` first"
                ));
            }
            between.push(step);
            puts_back(&mut between)?;
            between.append(&mut self.queued);
        }
        self.expect_sym("->")?;
        let out_name = self.ident()?;
        let run = Step::Run(Run {
            target,
            args,
            names,
            agents: vec![],
            out_name,
            line,
            num,
            background: false,
            again: false,
            deeper: false,
            undone: false,
            whom: self.whom(),
            metadata: None,
        });
        Ok(self.side_by_side(vec![run, Step::Seq(between)], line, start))
    }

    /// `await first -> a  await second -> b`: awaits that follow each other
    /// all wait for the same thing, that all of it is done. The one for `job`
    /// is read first, wherever it stands among them.
    fn awaited_first(&mut self, job: &str) {
        let word = |i: usize| match self.toks.get(i).map(|t| &t.tok) {
            Some(Tok::Ident(w)) => Some(w.as_str()),
            _ => None,
        };
        let mut at = self.pos;
        while word(at) == Some("await")
            && word(at + 1).is_some()
            && matches!(self.toks.get(at + 2), Some(t) if t.tok == Tok::Sym("->"))
            && word(at + 3).is_some()
        {
            if word(at + 1) == Some(job) {
                self.toks[self.pos..at + 4].rotate_right(4);
                return;
            }
            at += 4;
        }
    }

    /// `begin again(state: next)`: the run ends, and another of the same
    /// workflow goes on in its place. An input that is not named goes on
    /// with the value this run has.
    fn begin_again(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        self.bump();
        self.bump();
        let Some((target, inputs, top)) = self.inside.last().cloned() else {
            return Err(format!(
                "line {line}: `begin again` stands in a workflow: it ends the run, and begins another of the same workflow"
            ));
        };
        if !top {
            return Err(format!(
                "line {line}: `{target}` is written inside another workflow, and is a step of its run: `begin again` ends a whole run, and stands in the workflow the run is of"
            ));
        }
        let given = if self.is_sym("(") {
            self.named_args()?
        } else if inputs.is_empty() {
            vec![]
        } else {
            return Err(format!(
                "line {line}: `begin again` says what the next run is given: `begin again({}: ...)`; an input left out goes on with the value it has",
                inputs[0]
            ));
        };
        if matches!(self.peek(), Tok::Sym("->")) {
            return Err(format!(
                "line {line}: `begin again(...)` gives nothing back: this run has ended where it stands"
            ));
        }
        let mut names: Vec<Option<String>> = vec![];
        let mut args = vec![];
        for (name, value) in given {
            names.push(Some(name));
            args.push(value);
        }
        for i in inputs {
            if !names.iter().any(|n| n.as_deref() == Some(i.as_str())) {
                names.push(Some(i.clone()));
                args.push(Expr::Var(i));
            }
        }
        let num = next_num(n);
        Ok(Step::Run(Run {
            target,
            args,
            names,
            agents: vec![],
            out_name: format!("\u{b7}again{num}"),
            line,
            num,
            background: true,
            again: true,
            deeper: false,
            undone: false,
            whom: vec![],
            metadata: None,
        }))
    }

    /// A task written as a call, read as the task it stands for:
    ///
    ///   let numbers = task "The figures of {report}"
    ///   let kind: Kind = task "Which team answers? {ticket}" { ensure ... }
    ///   return task "A table of {sorted}"
    ///
    /// `let name = task` is `name: Text = task`, and `return task "..."` is
    /// a task named `answer`, of the type the workflow hands back, then
    /// `return answer`.
    fn short_task(&mut self) {
        let at = self.pos;
        let is_task = |t: &Tok| matches!(t, Tok::Ident(w) if w == "task");
        if self.is_kw("return") && is_task(self.peek_n(1)) && matches!(self.peek_n(2), Tok::Str(_))
        {
            let here = self.toks[at].clone();
            self.returned += 1;
            let name = match self.returned {
                1 => "answer".to_string(),
                n => format!("answer_{n}"),
            };
            let ty = self.out_types.last().cloned().unwrap_or(Type::Text);
            // `return` gives way to `answer: Type =`, and the `return` is
            // played once the task is read.
            self.toks[at] = Token {
                tok: Tok::Ident(name.clone()),
                ..here.clone()
            };
            self.named_at = Some(at);
            self.pos += 1;
            self.named = Some((name.clone(), ty));
            self.queued.push(Step::Return(Expr::Var(name), here.line));
            return;
        }
        if !(self.is_kw("let") && matches!(self.peek_n(1), Tok::Ident(_))) {
            return;
        }
        if matches!(self.peek_n(2), Tok::Sym("=")) && self.task_written(3) {
            let here = self.toks[at + 1].clone();
            self.toks.remove(at);
            for (k, tok) in [Tok::Sym(":"), Tok::Ident("Text".into())]
                .into_iter()
                .enumerate()
            {
                self.toks.insert(
                    at + 1 + k,
                    Token {
                        tok,
                        ..here.clone()
                    },
                );
            }
        } else if matches!(self.peek_n(2), Tok::Sym(":")) {
            let mut k = 3;
            while matches!(
                self.peek_n(k),
                Tok::Ident(_)
                    | Tok::Sym("<")
                    | Tok::Sym(">")
                    | Tok::Sym(",")
                    | Tok::Sym("(")
                    | Tok::Sym(")")
                    | Tok::Sym("?")
            ) && !is_task(self.peek_n(k))
            {
                k += 1;
            }
            if matches!(self.peek_n(k), Tok::Sym("=")) && self.task_written(k + 1) {
                self.toks.remove(at);
            }
        }
    }

    /// Whether a task is written `n` tokens on, and not a value named `task`
    /// (`let first = task`): what a task is comes after the word, on its line
    /// or between quotes or braces. (`task say { ... }` is one named `say`,
    /// and in `let first = task say "..."` the next step begins.)
    fn task_written(&self, n: usize) -> bool {
        let of = self.pos + n;
        self.is_kw_at(n, "task")
            && match self.peek_n(n + 1) {
                Tok::Str(_) | Tok::Sym("{") => true,
                Tok::Ident(w) => {
                    self.toks[of].line == self.toks[of + 1].line
                        && (!habits::STEPS.contains(&w.as_str())
                            || matches!(self.peek_n(n + 2), Tok::Sym("{" | "->")))
                }
                _ => false,
            }
    }

    /// The words from token `start` to the one just read, as a number. Words,
    /// not characters: a comment or a new layout changes nothing.
    fn fingerprint(&self, start: usize) -> u32 {
        self.fingerprint_range(start, self.pos)
    }

    fn fingerprint_range(&self, start: usize, end: usize) -> u32 {
        let words: Vec<String> = (self.toks[start..end].iter().enumerate())
            .filter(|(i, _)| !self.aside.iter().any(|r| r.contains(&(start + i))))
            .map(|(_, t)| match &t.tok {
                Tok::Ident(s) | Tok::Dur(s) | Tok::Dec(s) => s.clone(),
                Tok::Str(s) => format!("{s:?}"),
                Tok::Int(n) => n.to_string(),
                Tok::Sym(s) => s.to_string(),
                Tok::Eof => String::new(),
            })
            .collect();
        crate::journal::key_of(&[&words.join(" ")])
    }

    fn next_block(&mut self) -> usize {
        self.blocks += 1;
        self.blocks
    }

    fn block(&mut self, n: &mut usize) -> PResult<Vec<Step>> {
        self.expect_sym("{")?;
        let mut steps = vec![];
        while !self.is_sym("}") {
            steps.push(self.step(n)?);
            puts_back(&mut steps)?;
            steps.append(&mut self.queued);
        }
        self.expect_sym("}")?;
        Ok(steps)
    }

    fn if_step(&mut self, bind: Option<String>, n: &mut usize) -> PResult<IfStep> {
        let line = self.line();
        // A link of a named chain hands on what the chain is named for.
        let chained = self.chained.take();
        // `name = if`: the name is part of what the block is.
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        let seq = self.next_block();
        self.expect_kw("if")?;
        let (cond, src) = self.head(Self::expr_src)?;
        let head = self.fingerprint(start);
        let then_at = self.pos;
        let then = self.block(n)?;
        let else_at = self.pos;
        let else_line = if self.is_kw("else") { self.line() } else { 0 };
        let els = if self.eat_kw("else") {
            if self.is_kw("if") {
                // `else if`: another choice, made only when this one said no.
                // With a name on the left, what it hands out is handed on.
                match bind.as_ref().or(chained.as_ref()) {
                    Some(name) => {
                        let inner = format!("{name}\u{b7}else");
                        let l = self.line();
                        self.chained = Some(inner.clone());
                        let mut nested =
                            self.inside(VALUE, STEP_TOO_DEEP, |p| p.if_step(None, n))?;
                        nested.bind = Some(inner.clone());
                        vec![Step::If(nested), Step::Yield(Expr::Var(inner), l)]
                    }
                    None => vec![Step::If(
                        self.inside(VALUE, STEP_TOO_DEEP, |p| p.if_step(None, n))?,
                    )],
                }
            } else {
                self.block(n)?
            }
        } else {
            vec![]
        };
        let side = |p: &Self, a: usize, b: usize| {
            crate::journal::key_of(&[&head.to_string(), &p.fingerprint_range(a, b).to_string()])
        };
        let (def_then, def_else) = (side(self, then_at, else_at), side(self, else_at, self.pos));
        Ok(IfStep {
            bind,
            cond,
            src,
            then,
            els,
            line,
            seq,
            def: head,
            def_then,
            def_else,
            else_line,
            arm: false,
            last_arm: None,
        })
    }

    /// `steps`, `depth` or `rounds`, as a policy names what it limits.
    fn run_limit_word(&mut self) -> Option<RunLimit> {
        let which = match self.peek() {
            Tok::Ident(w) if w == "steps" => RunLimit::Steps,
            Tok::Ident(w) if w == "depth" => RunLimit::Depth,
            Tok::Ident(w) if w == "rounds" => RunLimit::Rounds,
            _ => return None,
        };
        self.bump();
        Some(which)
    }

    fn repeat(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Repeat> {
        let line = self.line();
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        let seq = self.next_block();
        self.expect_kw("repeat")?;
        // `repeat until cond { … }` says no ceiling: the loop ends when the
        // condition holds, and the policy's `limit rounds` stands over it.
        let unbounded = !self.is_kw("up");
        let max = if unbounded {
            Width::Fixed(0)
        } else {
            self.expect_kw("up")?;
            self.expect_kw("to")?;
            match (self.peek().clone(), self.peek_n(1)) {
                (Tok::Int(n), next) if !matches!(next, Tok::Sym(s) if *s != "{") => {
                    self.bump();
                    Width::Fixed(n)
                }
                // Worked out as the loop begins: `repeat up to rounds until ...`.
                _ if self.is_kw("until") || self.is_sym("{") => {
                    return self.err("`up to` is followed by the most rounds the loop takes: `repeat up to 3 until ...`")
                }
                _ => {
                    let (e, src) = self.head(Self::expr_src)?;
                    Width::Of(e, src)
                }
            }
        };
        self.most_rounds()?;
        if !self.eat_kw("until") {
            return self.no_end();
        }
        let (until, src) = self.head(Self::expr_src)?;
        self.most_rounds()?;
        let untold = self.eat_kw("untold");
        if self.is_sym("->") {
            return self.name_first();
        }
        let steps = self.block(n)?;
        // The whole of it: once a round has been played, its body is history.
        let def = self.fingerprint(start);
        Ok(Repeat {
            bind,
            max,
            unbounded,
            until,
            src,
            untold,
            steps,
            line,
            seq,
            def,
        })
    }

    /// The most rounds of a loop, said in another way or in another place.
    fn most_rounds(&mut self) -> PResult<()> {
        let another = ["max", "limit", "most", "times", "at", "up"];
        if !another.iter().any(|k| self.is_kw(k)) {
            return Ok(());
        }
        self.stop("the most rounds a loop makes are said first: `repeat up to 3 until <condition> { ... }`")
    }

    /// Whether a `race` begins here, and not a value of that name.
    fn races(&self, at: usize) -> bool {
        matches!((self.toks.get(at), self.toks.get(at + 1)), (Some(r), Some(next))
            if matches!(&r.tok, Tok::Ident(k) if k == "race")
                && (matches!(next.tok, Tok::Sym("{"))
                    || (matches!(&next.tok, Tok::Ident(k) if k == "isolated") && r.line == next.line)))
    }

    /// `race { ... } or { ... }`, `race isolated as lost { ... } or { ... }`.
    #[inline(never)]
    fn race(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        // `name = race`: the name is part of what the block is.
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        let seq = self.next_block();
        self.expect_kw("race")?;
        let (isolated, isolated_with) = self.isolated(line, "the ways that fail")?;
        let (mut ways, mut lines) = (vec![], vec![]);
        loop {
            lines.push(self.line());
            self.racing += 1;
            let way = self.block(n);
            self.racing -= 1;
            ways.push(way?);
            if self.is_kw("and") && matches!(self.peek_n(1), Tok::Sym("{")) {
                return Err(format!(
                    "line {}: the ways of a `race` are joined by `or`, for the first of them counts: `race {{ ... }} or {{ ... }}`; `parallel {{ ... }} and {{ ... }}` waits for both",
                    self.line()
                ));
            }
            if !self.eat_kw("or") {
                break;
            }
        }
        if ways.len() < 2 {
            return Err(format!(
                "line {line}: a `race` is run by two ways or more: `race {{ ... }} or {{ ... }}`"
            ));
        }
        let open: Vec<_> = ways
            .iter()
            .filter_map(|w| w.iter().find_map(Step::waits_open))
            .collect();
        if open.len() == ways.len() {
            return Err(format!(
                "line {}: every way of this `race` waits for what may never come: give one of them an end, `{}`",
                open[0].0, open[0].1
            ));
        }
        let deep = self.reach(&mut ways.iter_mut().collect::<Vec<_>>(), seq, false);
        Ok(Step::Race(Race {
            bind,
            ways,
            lines,
            isolated,
            isolated_with,
            limit: None,
            deep,
            line,
            seq,
            // The whole of it: once a way has won, the race is history.
            def: self.fingerprint(start),
        }))
    }

    /// Whether a `listen` begins here, and not a value of that name.
    fn listens(&self, at: usize) -> bool {
        matches!((self.toks.get(at), self.toks.get(at + 1)), (Some(l), Some(next))
            if matches!(&l.tok, Tok::Ident(k) if k == "listen")
                && (matches!(next.tok, Tok::Sym("{"))
                    || (matches!(&next.tok, Tok::Ident(k) if matches!(k.as_str(), "from" | "timeout" | "quiet")) && l.line == next.line)))
    }

    /// `listen timeout 7d quiet 1h { on order where ... -> o { ... }  until
    /// signal closed -> c  until heard.len >= 3 }`.
    #[inline(never)]
    fn listen(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        let seq = self.next_block();
        self.expect_kw("listen")?;
        let (mut timeout, mut quiet) = (None, None);
        let fresh = self.is_kw("from") && matches!(self.peek_n(1), Tok::Ident(k) if k == "now");
        if fresh {
            self.bump();
            self.bump();
        }
        while self.is_kw("timeout") || self.is_kw("quiet") {
            let word = self.ident()?;
            let said = match word.as_str() {
                "timeout" => &mut timeout,
                _ => &mut quiet,
            };
            if said.is_some() {
                return self.err(&format!("`listen`: `{word}` is said twice"));
            }
            let from = self.toks[self.pos].start;
            let takes = "from 1s to 10 years (30s, 5m, 1h, 3d)";
            let long = self.head(|p| p.lasts(&word, line, 1_000..=PARKED_MS, takes))?;
            *said = Some((
                long,
                self.src[from..self.toks[self.pos - 1].end].to_string(),
            ));
        }
        let def = self.fingerprint(start);
        if !self.is_sym("{") {
            return self.stop(&format!(
                "what a `listen` hears stands between braces: `{LISTEN}`"
            ));
        }
        self.bump();
        let (mut ears, mut until) = (vec![], None);
        while !self.eat_sym("}") {
            let here = self.line();
            if self.eat_kw("on") {
                ears.push(self.ear(false, n)?);
            } else if self.is_kw("until")
                && matches!(self.peek_n(1), Tok::Ident(k) if k == "signal")
                && matches!(self.peek_n(2), Tok::Ident(_))
            {
                self.bump();
                ears.push(self.ear(true, n)?);
            } else if self.eat_kw("until") {
                if until.is_some() {
                    return Err(format!(
                        "line {here}: a `listen` has one condition: join the two with `||`"
                    ));
                }
                until = Some(self.head(Self::expr_src)?);
            } else {
                return self.stop(&format!(
                    "between the braces of a `listen` stands what it hears, and what ends it: `{LISTEN}`"
                ));
            }
            self.eat_sym(",");
        }
        if !ears.iter().any(|e: &Ear| !e.ends) {
            return Err(format!(
                "line {line}: a `listen` hears something: `{LISTEN}`; for one signal and no more, `wait for signal closed timeout 3d -> c`"
            ));
        }
        if timeout.is_none() && quiet.is_none() && self.racing == 0 {
            return Err(format!(
                "line {line}: a `listen` has an end, so that the run is never left waiting for ever, whatever does not come: `listen timeout 7d {{ ... }}`, or `listen quiet 1h {{ ... }}`, over once nothing has come for so long"
            ));
        }
        Ok(Step::Listen(Box::new(Hearing {
            bind,
            ears,
            until,
            timeout,
            quiet,
            fresh,
            line,
            seq,
            def,
        })))
    }

    /// `order where o.shop == shop -> o { ... }`: one kind of signal, and
    /// what is done with each; or (`ends`) one that is the last.
    fn ear(&mut self, ends: bool, n: &mut usize) -> PResult<Ear> {
        let (line, start) = (self.line(), self.pos);
        if self.is_kw("signal") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
        }
        let signal = self.ident()?;
        let mut more = vec![];
        while self.is_kw("and") && matches!(self.peek_n(1), Tok::Ident(_)) {
            self.bump();
            more.push(self.ident()?);
        }
        let word = if ends { "until signal" } else { "on" };
        if let (true, Tok::Ident(other)) = (self.is_kw("or"), self.peek_n(1).clone()) {
            let does = if ends { "" } else { " { ... }" };
            return self.stop(&format!(
                "each has a line of its own: `{word} {signal}{does}` and `{word} {other}{does}`"
            ));
        }
        let (cond, cond_src) = match self.eat_kw("where") {
            true => {
                let (e, src) = self.head(Self::expr_src)?;
                (Some(e), src)
            }
            false => (None, String::new()),
        };
        if self.is_kw("as") {
            return self.stop(&format!(
                "the name of what came stands after `->`, as in a wait: `{word} {signal} -> it`"
            ));
        }
        let num = next_num(n);
        let named = self.eat_sym("->");
        let out_name = match named {
            true => self.binder("what came")?,
            false => format!("\u{b7}came{num}"),
        };
        let mut and = vec![];
        for (k, other) in more.into_iter().enumerate() {
            let name = match named {
                false => format!("\u{b7}came{num}.{}", k + 1),
                true if self.eat_sym(",") => self.binder("what came")?,
                true => {
                    return self.stop(&format!(
                        "each signal has a name, in the order they are named, or none has: `{word} {signal} and {other} ... -> a, b`"
                    ))
                }
            };
            and.push((other, name));
        }
        let def = self.fingerprint(start);
        let mut steps = vec![Step::WaitSignal(WaitSignal {
            signal: signal.clone(),
            cond,
            cond_src,
            timeout: crate::inbox::NO_END.to_string(),
            long: Lasts::Fixed,
            open: true,
            fresh: false,
            out_name,
            and,
            line,
            num,
            def,
        })];
        if self.is_sym("{") {
            steps.extend(self.block(n)?);
        } else if !ends {
            return self.stop(&format!(
                "what is done with each `{signal}` stands between braces: `on {signal} -> it {{ ... }}`"
            ));
        }
        Ok(Ear { steps, ends })
    }

    /// Whether `stages` begin here, and not a value of that name.
    fn staged(&self, at: usize) -> bool {
        matches!((self.toks.get(at), self.toks.get(at + 1)), (Some(s), Some(next))
            if matches!(&s.tok, Tok::Ident(k) if k == "stages")
                && (matches!(next.tok, Tok::Sym("{"))
                    || (matches!(&next.tok, Tok::Ident(k) if matches!(k.as_str(), "from" | "at")) && s.line == next.line)))
    }

    /// `stages from review(text: given) at most 12 { draft(notes: Text = "")
    /// { ... }  review(text: Text) { ... } }`.
    #[inline(never)]
    fn stages(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        let seq = self.next_block();
        self.expect_kw("stages")?;
        let (mut from, mut args, mut most) = (None, vec![], None);
        loop {
            if from.is_none() && self.eat_kw("from") {
                from = Some(self.ident()?);
                if self.is_sym("(") {
                    args = self.named_args()?;
                }
            } else if most.is_none()
                && self.is_kw("at")
                && matches!(self.peek_n(1), Tok::Ident(k) if k == "most")
            {
                self.bump();
                self.bump();
                most = Some(self.head(Self::expr_src)?);
            } else {
                break;
            }
        }
        let def = self.fingerprint(start);
        if !self.is_sym("{") {
            return self.stop(&format!(
                "`stages` are written between braces, each under its name: `{STAGES}`; before the braces may stand where it begins, `from review(text: given)`, and how many are played in all, `at most 12`"
            ));
        }
        self.bump();
        let mut list = vec![];
        while !self.eat_sym("}") {
            list.push(self.stage(n)?);
            self.eat_sym(",");
        }
        if list.is_empty() {
            return Err(format!("line {line}: `stages` with none in it: `{STAGES}`"));
        }
        Ok(Step::Stages(Box::new(Stages {
            bind,
            list,
            from,
            args,
            most,
            line,
            seq,
            def,
        })))
    }

    /// `review(text: Text, tries: Int = 0) { ... }`.
    fn stage(&mut self, n: &mut usize) -> PResult<Stage> {
        let line = self.line();
        let named =
            matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_n(1), Tok::Sym("(" | "{"));
        if !named {
            return self.stop(&format!(
                "a stage is its name, what it is given, and its steps: `{STAGES}`"
            ));
        }
        let name = self.ident()?;
        let mut params = vec![];
        if self.eat_sym("(") {
            while !self.is_sym(")") {
                let p = self.input()?;
                if p.untrusted || !p.labels.is_empty() {
                    return Err(format!(
                        "line {line}: stage `{name}`: `{}` is as trusted as what `go to {name}(...)` gives it: a mark stands where a text comes in, on an input of the workflow or on a tool",
                        p.name
                    ));
                }
                params.push(p);
            }
            self.expect_sym(")")?;
        }
        if !self.is_sym("{") {
            return self.stop(&format!(
                "the steps of stage `{name}` stand between braces: `{name} {{ ... }}`"
            ));
        }
        let steps = self.block(n)?;
        Ok(Stage {
            name,
            params,
            steps,
            line,
        })
    }

    /// `go to review(text: text)`.
    fn step_go(&mut self, line: usize) -> PResult<Step> {
        self.bump();
        self.bump();
        let to = self.ident()?;
        let args = match self.is_sym("(") {
            true => self.named_args()?,
            false => vec![],
        };
        Ok(Step::Go(Go { to, args, line }))
    }

    /// `isolated as lost`, `isolated as lost with kind`: what fails is set
    /// aside, under the name written here.
    fn isolated(&mut self, line: usize, what: &str) -> PResult<(Option<String>, Lost)> {
        if !self.eat_kw("isolated") {
            return Ok((None, Lost::Why));
        }
        if !self.eat_kw("as") {
            return Err(format!(
                "line {line}: `isolated` says where {what} go: `isolated as skipped`"
            ));
        }
        let name = self.ident()?;
        // `with kind`: and the kind of each failure; `with failure`: all
        // that is known of it.
        let with = match self.eat_kw("with") {
            false => Lost::Why,
            true if self.eat_kw("failure") => {
                self.asked
                    .borrow_mut()
                    .insert(crate::failure::ASKED.to_string());
                Lost::Failure
            }
            true => {
                self.expect_kw("kind")?;
                Lost::Kind
            }
        };
        Ok((Some(name), with))
    }

    fn for_loop(&mut self, bind: Option<String>, n: &mut usize) -> PResult<Step> {
        let line = self.line();
        let start = self.pos - if bind.is_some() { 2 } else { 0 };
        let seq = self.next_block();
        if let Some(meant) = self.a_step_as_a_value() {
            return self.stop(&meant);
        }
        self.expect_kw("for")?;
        // `for (lead, score) in ranked`: each part of an item under its name.
        let (var, parts) = if self.is_sym("(") {
            self.tuple_names()?
        } else {
            (self.binder("the item of a loop")?, vec![])
        };
        self.expect_kw("in")?;
        let mut iter = self.head(Self::expr)?;
        // `for f in fixes.ready`: what is ready is taken (and so is no
        // longer ready for another run) before the loop begins.
        let mut take = None;
        let ready_of = match &iter {
            Expr::Field(o, field) if field == "ready" => match &**o {
                Expr::Var(q) => Some(q.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(q) = &ready_of {
            {
                if self.is_queue(q) {
                    // `where j.kind == "letter"`, `limit 20`, in any order.
                    let (mut limit, mut fit) = (None, None);
                    loop {
                        if limit.is_none() && self.eat_kw("limit") {
                            limit = Some(match (self.peek().clone(), self.peek_n(1)) {
                                (Tok::Int(n), next) if !matches!(next, Tok::Sym(s) if *s != "{") => {
                                    self.bump();
                                    Width::Fixed(n)
                                }
                                (Tok::Sym("{"), _) => return self.err(
                                    "`limit` is followed by how many items are taken: `limit 20`",
                                ),
                                _ => {
                                    let (e, src) = self.head(Self::expr_src)?;
                                    Width::Of(e, src)
                                }
                            });
                        } else if fit.is_none() && self.eat_kw("where") {
                            let (cond, src) = self.head(Self::expr_src)?;
                            fit = Some(Fit {
                                name: var.clone(),
                                cond,
                                src,
                            });
                        } else if self.is_kw("where") {
                            return self.stop("one `where` says which items are taken: join its conditions with `&&`");
                        } else {
                            break;
                        }
                    }
                    let name = format!("{}\u{b7}ready{}", q, n);
                    take = Some(Step::Keep(Keep {
                        was: false,
                        op: KeepOp::Take {
                            queue: q.clone(),
                            bind: name.clone(),
                            limit,
                            fit,
                        },
                        line,
                        num: next_num(n),
                        def: self.fingerprint(start),
                    }));
                    iter = Expr::Var(name);
                }
            }
        }
        if self.is_kw("limit") {
            return self.stop(&format!(
                "`limit` says how many items are taken from a queue (`for {var} in fixes.ready limit 20`); of a list, the first are a list of their own: `for {var} in items.take(20)`"
            ));
        }
        let more = self.more_items(&var, n)?;
        let coming = self.as_it_comes()?;
        let parallel =
            if self.eat_kw("parallel") {
                // A number alone is what it always was; anything else is worked
                // out as the loop begins.
                Some(match (self.peek().clone(), self.peek_n(1)) {
                    (Tok::Int(n), next) if !matches!(next, Tok::Sym(s) if *s != "{") => {
                        self.bump();
                        Width::Fixed(n)
                    }
                    (Tok::Sym("{"), _) => return self.err(
                        "`parallel` is followed by how many items are played at once: `parallel 5`",
                    ),
                    _ => {
                        let (e, src) = self.expr_src()?;
                        Width::Of(e, src)
                    }
                })
            } else {
                None
            };
        // `first 3`: it ends once so many have yielded something.
        let (first, first_src) = if self.eat_kw("first") {
            let (e, src) = self.expr_src()?;
            (Some(e), src)
        } else {
            (None, String::new())
        };
        let (isolated, isolated_with) = self.isolated(line, "the failed items")?;
        // `trip 5`, `trip 50%`, `trip never`: when the failures are taken for
        // the loop's and not an item's.
        let trip = if isolated.is_some() && self.eat_kw("trip") {
            self.trips(line)?
        } else {
            vec![]
        };
        if self.is_sym("->") {
            return self.name_first();
        }
        let mut steps = self.block(n)?;
        let apart: Vec<Step> = parts
            .into_iter()
            .enumerate()
            .filter_map(|(i, name)| {
                Some(Step::Let(
                    name?,
                    Expr::Field(Box::new(Expr::Var(var.clone())), i.to_string()),
                    line,
                    None,
                ))
            })
            .collect();
        steps.splice(0..0, apart);
        let def = self.fingerprint(start);
        let deep = parallel.is_some() && self.reach(&mut [&mut steps], seq, true);
        let lp = Step::For(For {
            bind,
            var,
            iter,
            parallel,
            isolated,
            isolated_with,
            again: None,
            trip,
            first,
            first_src,
            coming,
            more,
            counted: false,
            deep,
            steps,
            line,
            seq,
            def,
        });
        let lp = match take {
            Some(t) => Step::Seq(vec![t, lp]),
            None => lp,
        };
        self.once(lp, n, start)
    }

    /// `as it comes`, after what a loop goes through: it begins while the
    /// answer is still being written.
    fn as_it_comes(&mut self) -> PResult<bool> {
        let word = |k, w: &str| matches!(self.peek_n(k), Tok::Ident(x) if x == w);
        if !self.is_kw("as") {
            return Ok(false);
        }
        let known = ["comes", "arrives", "streams", "goes"];
        if !(word(1, "it") && known.iter().any(|w| word(2, w))) {
            return self.err("a loop over an answer that is still being written says `as it comes`: `for s in answer.sentences as it comes { ... }`");
        }
        if !word(2, "comes") {
            return self.err(
                "this is written `as it comes`: `for s in answer.sentences as it comes { ... }`",
            );
        }
        for _ in 0..3 {
            self.bump();
        }
        if let Some(w) = ["parallel", "first", "isolated"]
            .iter()
            .find(|w| self.is_kw(w))
        {
            return self.err(&format!(
                "the pieces of `as it comes` are played one after the other, in the order they come: it takes no `{w}`"
            ));
        }
        Ok(true)
    }

    /// Whether `name` is declared a queue anywhere in the file being read.
    fn is_queue(&self, name: &str) -> bool {
        ELSEWHERE.with(|e| e.borrow().queues.contains(name)) || self.declares("queue", name)
    }

    /// Whether `name` is what the program remembers.
    fn is_memory(&self, name: &str) -> bool {
        ELSEWHERE.with(|e| e.borrow().memories.contains(name)) || self.declares("memory", name)
    }

    /// Whether `name` is a workflow, of this file or another.
    fn is_workflow(&self, name: &str) -> bool {
        ELSEWHERE.with(|e| e.borrow().workflows.contains(name))
            || self.begins_with("workflow", name, "(")
    }

    fn declares(&self, word: &str, name: &str) -> bool {
        self.begins_with(word, name, ":")
    }

    fn begins_with(&self, word: &str, name: &str, then: &'static str) -> bool {
        self.all_tokens().windows(3).any(|w| {
            matches!(&w[0].tok, Tok::Ident(k) if k == word)
                && matches!(&w[1].tok, Tok::Ident(q) if q == name)
                && w[2].tok == Tok::Sym(then)
        })
    }

    /// Whether the token `k` further on, on the line of the one before it,
    /// goes on with a value: `uuid().upper`, `uuid() + "x"`.
    fn goes_on(&self, k: usize) -> bool {
        self.toks.get(self.pos + k).map(|t| t.line)
            == self.toks.get(self.pos + k - 1).map(|t| t.line)
            && matches!(self.peek_n(k), Tok::Sym(s) if matches!(*s,
                "." | "?." | "+" | "-" | "*" | "/" | "%" | "??" | "==" | "!="
                | "<" | ">" | "<=" | ">=" | "&&" | "||" | "["))
    }

    /// Whether the file being read has a function `name`: one it writes, or
    /// one it takes from another (`use ids { uuid }`).
    fn has_fn(&self, name: &str) -> bool {
        let is = |t: &Tok, w: &str| matches!(t, Tok::Ident(k) if k == w);
        let toks = self.all_tokens();
        toks.windows(2)
            .any(|w| is(&w[0].tok, "fn") && is(&w[1].tok, name))
            || toks.iter().enumerate().any(|(i, t)| {
                is(&t.tok, "use")
                    && matches!(toks.get(i + 2), Some(b) if b.tok == Tok::Sym("{"))
                    && toks[i + 2..]
                        .iter()
                        .take_while(|t| t.tok != Tok::Sym("}"))
                        .any(|t| is(&t.tok, name))
            })
    }

    /// Whether the program has a `work(...)` of its own.
    fn has_own_work(&self) -> bool {
        *self.own_work.get_or_init(|| self.has_own("work"))
    }

    /// Whether the program has a `received(...)` of its own.
    fn has_own_received(&self) -> bool {
        *self
            .own_received
            .get_or_init(|| self.has_own(crate::attributes::RECEIVED))
    }

    /// Whether something the program has is called as a function of this name.
    fn has_own(&self, name: &str) -> bool {
        let agent = |w: &[Token]| matches!((&w[0].tok, &w[1].tok), (Tok::Ident(k), Tok::Ident(n)) if k == "agent" && n == name);
        self.has_fn(name)
            || self.is_rule(name)
            || self.resolve.is_some_and(|r| r(name, 0).is_some())
            || self.all_tokens().windows(2).any(agent)
    }

    /// Whether `name` is declared a rule anywhere in the file being read.
    fn is_rule(&self, name: &str) -> bool {
        ELSEWHERE.with(|e| e.borrow().rules.contains(name))
            || self.all_tokens().windows(3).any(|w| {
                matches!(&w[0].tok, Tok::Ident(k) if k == "rule")
                    && matches!(&w[1].tok, Tok::Ident(q) if q == name)
                    && w[2].tok == Tok::Sym("(")
            })
    }

    /// `late(f)`, after `emit`: a signal said later, with its value.
    fn said_later(&mut self) -> PResult<(String, Expr)> {
        let signal = self.ident()?;
        self.expect_sym("(")?;
        let value = self.expr()?;
        self.expect_sym(")")?;
        Ok((signal, value))
    }

    /// `else notify owner "..." emit late(f)`: what happens when a time that
    /// stands on an item passes.
    fn late(&mut self, line: usize) -> PResult<Late> {
        self.bump();
        let mut late = Late::default();
        loop {
            if late.notify.is_none() && self.eat_kw("notify") {
                late.notify = Some((self.ident()?, self.expr()?));
            } else if late.emit.is_none() && self.eat_kw("emit") {
                late.emit = Some(self.said_later()?);
            } else {
                break;
            }
        }
        if late.notify.is_none() && late.emit.is_none() {
            return Err(format!(
                "line {line}: when a time passes, someone is told or a signal is said: `else notify owner \"pricing has not taken it\"`, `else emit late(f)`, or both, one after the other"
            ));
        }
        Ok(late)
    }

    /// `priority high`, `due in 2d`, `due order.day`: whether one of them,
    /// not said yet, stood here.
    fn pressing(&mut self, w: &mut Work) -> PResult<bool> {
        if self.is_kw("priority") && w.priority.is_none() {
            self.bump();
            w.priority = Some(match self.peek().clone() {
                Tok::Ident(p) if crate::ast::PRIORITIES.contains(&p.as_str()) => {
                    self.bump();
                    Expr::Lit(serde_json::json!(p))
                }
                _ => self.expr()?,
            });
            return Ok(true);
        }
        if !self.is_kw("due") || w.due.is_some() {
            return Ok(false);
        }
        w.due = Some(self.a_time("due")?);
        Ok(true)
    }

    /// A duration that begins here, or a number times one; nothing where
    /// something else stands.
    fn time_from_now(&mut self, word: &str) -> PResult<Option<Due>> {
        let line = self.line();
        let fixed = match self.peek().clone() {
            Tok::Dur(d) if crate::expr::duration_ms(&d).is_none_or(|ms| ms <= 0) => {
                return Ok(None)
            }
            Tok::Dur(d) => Some(d),
            _ if self.nap_star(self.pos).is_none() => return Ok(None),
            _ => None,
        };
        let takes = "a duration of up to 10 years, or a number times one (`2d`, `n * 1h`)";
        Ok(Some(
            match (self.lasts(word, line, 0..=PARKED_MS, takes)?, fixed) {
                (Lasts::Times(e, unit), _) => Due::Times(e, unit),
                (_, Some(d)) => Due::In(d),
                _ => return Ok(None),
            },
        ))
    }

    /// `due in 2d`, `due by friday`, `expires 2027-01-04`, the word not read
    /// yet.
    fn a_time(&mut self, word: &str) -> PResult<Due> {
        self.bump();
        Ok(if self.eat_kw("in") {
            match self.time_from_now(&format!("{word} in"))? {
                Some(d) => d,
                None => {
                    let begins = self.pos;
                    match self.a_duration(begins) {
                        Ok(Lasts::Times(e, unit)) if self.pos > begins => Due::Times(e, unit),
                        _ => {
                            self.pos = begins;
                            return self.stop(&format!("`{word} in` takes a duration, or a number times one: `{word} in 2d`, `{word} in n * 1h`"));
                        }
                    }
                }
            }
        } else if self.is_kw("by") && !matches!(self.peek_n(1), Tok::Sym("." | "(" | "?")) {
            self.bump();
            let date = self.date_lit().map(|d| Expr::Lit(serde_json::json!(d)));
            Due::At(match date {
                Some(date) => date,
                None => self.expr()?,
            })
        } else if let Some(date) = self.date_lit() {
            Due::At(Expr::Lit(serde_json::json!(date)))
        } else {
            Due::At(self.expr()?)
        })
    }

    /// A reason written after a step that keeps something: a text.
    /// What follows an item where it is carried, marked or closed, on the
    /// same line, in any order: its reason (a text, where `reason`), and
    /// what it is as work (`priority high`, `due in 2d`, `due 2026-12-20`,
    /// `assign "ana"`, `stage "..."`, `next "..."`, `evidence e`, `comment
    /// "..."`).
    fn work(&mut self, line: usize, reason: bool) -> PResult<(Option<Expr>, Work)> {
        let mut why = None;
        let mut w = Work::default();
        loop {
            // A clause is on the line of the step: the next line is a step
            // of its own, whatever word it begins with.
            let here = self.pos > 0 && self.toks[self.pos].line == self.toks[self.pos - 1].line;
            if !here {
                break;
            }
            let not_clause = matches!(self.peek_n(1), Tok::Sym("=" | "(" | "." | "+="));
            match self.peek().clone() {
                Tok::Str(_) if reason && why.is_none() => why = Some(self.expr()?),
                Tok::Ident(k) if !not_clause => match k.as_str() {
                    "priority" | "due" if self.pressing(&mut w)? => {}
                    "expires" if w.expires.is_none() => {
                        w.expires = Some(self.a_time("expires")?);
                        // Its own `else`, on the line of the step still.
                        let here = self.toks[self.pos].line == self.toks[self.pos - 1].line;
                        if here && self.is_kw("else") {
                            w.gone = Some(self.late(line)?);
                        }
                    }
                    "assign" if w.assign.is_none() => {
                        self.bump();
                        // `assign ops`: an agent's (or a person's) name, as
                        // a word; a text says it otherwise (`assign "{who}"`).
                        let word = !matches!(
                            self.peek_n(1),
                            Tok::Sym("." | "(" | "[" | "?." | "??" | "+")
                        );
                        w.assign = Some(match self.peek().clone() {
                            Tok::Ident(n) if word => {
                                self.bump();
                                w.assign_word = true;
                                Expr::Lit(serde_json::json!(n))
                            }
                            _ => self.expr()?,
                        });
                    }
                    "stage" if w.stage.is_none() => {
                        self.bump();
                        w.stage = Some(self.expr()?);
                    }
                    "next" if w.next.is_none() => {
                        self.bump();
                        w.next = Some(self.expr()?);
                    }
                    "evidence" if w.evidence.is_none() => {
                        self.bump();
                        w.evidence = Some(self.expr()?);
                    }
                    "comment" if w.comment.is_none() => {
                        self.bump();
                        w.comment = Some(self.expr()?);
                    }
                    "else" if w.late.is_none() => {
                        if w.due.is_none() {
                            return Err(format!(
                                "line {line}: `else ...` is for a time that passes: say it before, `due in 2d else notify owner \"...\"`"
                            ));
                        }
                        w.late = Some(self.late(line)?);
                    }
                    "then"
                        if w.then.is_none()
                            && matches!(self.peek_n(1), Tok::Ident(e) if e == "emit") =>
                    {
                        self.bump();
                        self.bump();
                        w.then = Some(self.said_later()?);
                    }
                    _ => break,
                },
                _ => break,
            }
        }
        Ok((why, w))
    }

    /// Whether what follows `wait` is a time: `30s`, `n * 30s`, `until day`,
    /// or a number that lacks its unit, which `step_nap` says.
    fn waits(&self) -> bool {
        let line = self.toks[self.pos].line;
        if self.toks.get(self.pos + 1).is_none_or(|t| t.line != line) {
            return false;
        }
        match self.peek_n(1) {
            Tok::Dur(_) | Tok::Int(_) | Tok::Dec(_) => true,
            Tok::Ident(k) if k == "until" => !matches!(self.peek_n(2), Tok::Sym("=")),
            Tok::Ident(k) if k == "for" => false,
            Tok::Ident(_) => true,
            Tok::Sym("(") => self.nap_star(self.pos + 1).is_some(),
            _ => false,
        }
    }

    /// Where the `*` of `n * 30s` stands, outside any bracket, on the line
    /// of the token at `from`.
    fn nap_star(&self, from: usize) -> Option<usize> {
        let line = self.toks[from].line;
        let mut deep = 0i32;
        for (i, t) in self.toks.iter().enumerate().skip(from) {
            if t.line != line {
                break;
            }
            match t.tok {
                Tok::Sym("(" | "[" | "{") => deep += 1,
                Tok::Sym(")" | "]" | "}") => deep -= 1,
                Tok::Dur(_) if deep == 0 && self.toks[i - 1].tok == Tok::Sym("*") => {
                    return Some(i - 1)
                }
                _ => {}
            }
            if deep < 0 {
                break;
            }
        }
        None
    }

    /// `wait 30s`, `wait n * 30s`, `wait until started.add_hours(2)`.
    ///
    /// Up to an hour a process sleeps through it. Longer, the run is parked
    /// on the journal until the moment comes (`wait 3d`), and whoever plays
    /// runs again (`leash serve`, `leash run`) picks it up.
    fn step_nap(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let from = self.toks[self.pos].start;
        let how = if self.eat_kw("until") {
            Lasts::Until(match self.date_lit() {
                Some(d) => Expr::Lit(Value::from(d)),
                None => {
                    let (e, src) = self.expr_src()?;
                    // A comparison is no date, whatever it says after it.
                    let compares = matches!(&e, Expr::Not(_))
                        || matches!(&e, Expr::Binary(_, op, _) if !matches!(*op, "+" | "-" | "*" | "/" | "%" | "??"));
                    if compares || self.is_kw("timeout") || self.holds_or_not(&e) {
                        return self.step_wait_held(n, line, start, (e, src));
                    }
                    e
                }
            })
        } else {
            self.lasts("wait", line, 0..=PARKED_MS, "up to 10 years (30s, 5m, 1h, 3d, 180d); for something that recurs, give the workflow a `schedule`")?
        };
        let end = self.toks[self.pos - 1].end;
        Ok(Step::Wait(Wait {
            time: self.src[from..end].to_string(),
            how,
            limit: false,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// Whether `name(...)` is a `rule` of this file, or an `fn` of it that
    /// gives a `Bool`.
    fn answers_yes(&self, name: &str) -> bool {
        let all = self.all_tokens();
        let named = |w: &[Token], word: &str| {
            w[0].tok == Tok::Ident(word.into()) && w[1].tok == Tok::Ident(name.into())
        };
        if all.windows(2).any(|w| named(w, "rule")) {
            return true;
        }
        let Some(at) = all.windows(2).position(|w| named(w, "fn")) else {
            return false;
        };
        let mut depth = 0;
        let mut rest = all[at + 2..].iter().skip_while(|t| {
            match t.tok {
                Tok::Sym("(") => depth += 1,
                Tok::Sym(")") => depth -= 1,
                _ => {}
            }
            depth > 0
        });
        let gives = [rest.next(), rest.next(), rest.next()].map(|t| t.map(|t| &t.tok));
        matches!(gives, [Some(Tok::Sym(")")), Some(Tok::Sym("->")), Some(Tok::Ident(b))] if b == "Bool")
    }

    /// Whether what `wait until` names is seen to be true or false, before any
    /// type is known: a rule, a question asked of a list, or a name the file
    /// declares as a `Bool` and nothing else.
    fn holds_or_not(&self, e: &Expr) -> bool {
        const ASKS: [&str; 7] = [
            "any",
            "all",
            "has",
            "contains",
            "starts_with",
            "ends_with",
            "exists",
        ];
        let bools = |name: &str| {
            let of =
                |w: &&[Token]| w[0].tok == Tok::Ident(name.into()) && w[1].tok == Tok::Sym(":");
            let said = self.all_tokens().windows(3).filter(of);
            let mut all = said
                .map(|w| w[2].tok == Tok::Ident("Bool".into()))
                .peekable();
            all.peek().is_some() && all.all(|is| is)
        };
        match e {
            Expr::Rule(name, _) => self.answers_yes(name),
            Expr::Call(_, name, _) => ASKS.contains(&name.as_str()),
            Expr::Field(_, name) => name == "exists" || bools(name),
            Expr::Var(name) => bools(name),
            _ => false,
        }
    }

    /// `within: 2m` or `quiet: 20s` of a task or a call, its word read.
    fn within(&mut self, word: &str) -> PResult<Within> {
        let line = self.line();
        let from = self.toks[self.pos].start;
        let how = self.lasts(
            &format!("{word}:"),
            line,
            10..=86_400_000,
            &format!("10ms to 1 day (`{word}: 2m`, `{word}: n * 1s`)"),
        )?;
        let end = self.toks[self.pos - 1].end;
        Ok(Within {
            time: self.src[from..end].to_string(),
            how,
        })
    }

    /// `30s`, `30s * n`, `n * 30s`, or a value that is a duration, after
    /// `word`. `takes`: which are taken, in words.
    fn lasts(
        &mut self,
        word: &str,
        line: usize,
        allowed: std::ops::RangeInclusive<i64>,
        takes: &str,
    ) -> PResult<Lasts> {
        let (from, begins) = (self.toks[self.pos].start, self.pos);
        // One part of a product may be small: the whole is looked at when it
        // is worked out.
        let unit = |d: String, least: i64| match crate::expr::fine_ms(&d) {
            Some(ms) if (least..=*allowed.end()).contains(&ms) => Ok(d),
            _ => Err(format!("line {line}: `{word}` takes {takes}")),
        };
        let how = if let Tok::Dur(d) = self.peek().clone() {
            self.bump();
            // `wait 30s * n` is `wait n * 30s`.
            if self.eat_sym("*") {
                Lasts::Times(self.mul()?, unit(d, 0)?)
            } else {
                unit(d, *allowed.start())?;
                Lasts::Fixed
            }
        } else {
            self.nap_unit = self.nap_star(self.pos);
            let times = self.mul();
            self.nap_unit = None;
            let times = times?;
            let said = self.src[from..self.toks[self.pos - 1].end].to_string();
            if !self.is_sym("*") || !matches!(self.peek_n(1), Tok::Dur(_)) {
                if said.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(format!(
                        "line {line}: `{word} {said}` lacks a unit: `{word} {said}s`, `{word} {said}m`, `{word} {said}h` or `{word} {said}d`"
                    ));
                }
                // One that has a name, or is worked out: `wait patience`.
                return self.a_duration(begins);
            }
            self.bump();
            match self.bump() {
                Tok::Dur(d) => Lasts::Times(times, unit(d, 0)?),
                _ => unreachable!("`mul` stops only at a `*` before a duration"),
            }
        };
        if matches!(self.peek(), Tok::Sym("+" | "-" | "/" | "%" | "*")) {
            return self.a_duration(begins);
        }
        Ok(how)
    }

    /// A duration as a value, from the token at `begins`: the milliseconds
    /// it is. The types hold it to be one.
    fn a_duration(&mut self, begins: usize) -> PResult<Lasts> {
        self.pos = begins;
        let e = self.expr()?;
        let ms = Expr::Call(Box::new(e), crate::span::MS.into(), vec![]);
        Ok(Lasts::Times(ms, "1ms".into()))
    }

    /// A date written as one, `2027-01-04`, as its text; nothing is read
    /// if what follows is not one.
    fn date_lit(&mut self) -> Option<String> {
        if let (Tok::Int(y), Tok::Sym("-"), Tok::Int(m), Tok::Sym("-"), Tok::Int(d)) = (
            self.peek().clone(),
            self.peek_n(1).clone(),
            self.peek_n(2).clone(),
            self.peek_n(3).clone(),
            self.peek_n(4).clone(),
        ) {
            if (1970..=9999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
                for _ in 0..5 {
                    self.bump();
                }
                return Some(format!("{y:04}-{m:02}-{d:02}"));
            }
        }
        None
    }

    /// `until 2027-01-04`, `until connected(store)`, `until when`, `for 1d`.
    fn until(&mut self, line: usize) -> PResult<Until> {
        if let Tok::Dur(d) = self.peek().clone() {
            return Err(format!(
                "line {line}: a duration is written `for {d}`: `defer items item for {d}`"
            ));
        }
        if self.eat_kw("for") {
            return match self.bump() {
                Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms > 0) => {
                    Ok(Until::After(d))
                }
                _ => Err(format!(
                    "line {line}: `for` takes a duration: `defer fixes fix for 1d`"
                )),
            };
        }
        if !self.eat_kw("until") {
            return Err(format!(
                "line {line}: `defer` says until when: `until 2027-01-04`, `until connected(store)` or `for 1d`"
            ));
        }
        // A date, written as one: 2027-01-04.
        if let (Tok::Int(y), Tok::Sym("-"), Tok::Int(m), Tok::Sym("-"), Tok::Int(d)) = (
            self.peek().clone(),
            self.peek_n(1).clone(),
            self.peek_n(2).clone(),
            self.peek_n(3).clone(),
            self.peek_n(4).clone(),
        ) {
            if (1970..=9999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
                for _ in 0..5 {
                    self.bump();
                }
                return Ok(Until::At(Expr::Lit(Value::from(format!(
                    "{y:04}-{m:02}-{d:02}"
                )))));
            }
        }
        if let (Tok::Ident(name), Tok::Sym("(")) = (self.peek().clone(), self.peek_n(1).clone()) {
            if self.is_rule(&name) {
                self.bump();
                self.bump();
                let mut args = vec![];
                while !self.is_sym(")") {
                    args.push(self.expr()?);
                    self.eat_sym(",");
                }
                self.expect_sym(")")?;
                return Ok(Until::Rule(name, args));
            }
        }
        Ok(Until::At(self.expr()?))
    }

    /// `notes { last_run: Text = "", themes: [Text] = [] }`
    fn notes_block(&mut self) -> PResult<Vec<NoteDecl>> {
        self.bump();
        self.note_fields()
    }

    /// `{ last_run: Text = "", ... }`: the notes of a `notes` block.
    fn note_fields(&mut self) -> PResult<Vec<NoteDecl>> {
        self.expect_sym("{")?;
        let mut out = vec![];
        while !self.is_sym("}") {
            let line = self.line();
            let name = self.ident()?;
            self.expect_sym(":")?;
            let ty = self.ty()?;
            let untrusted = self.eat_untrusted();
            if !self.eat_sym("=") {
                return Err(format!(
                    "line {line}: a note says what it is before any run has written it: `{name}: Text = \"\"`"
                ));
            }
            let default = self.expr()?;
            out.push(NoteDecl {
                name,
                ty,
                default,
                untrusted,
                line,
            });
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(out)
    }

    /// An open task: `explore: N` candidates of the same task, written side
    /// by side, then one more turn that picks the best by the `pick`
    /// criterion. It is built from what the language already has (a loop,
    /// a task, a branch), so every candidate is held to the task's own
    /// `ensure`s, and all of it is on the plan, in the journal and in the
    /// audit like anything else. With `at least 1`, one that does not pass is
    /// set aside as an item of an `isolated` loop is, and the pick is among
    /// those left; too few of them, and it is the pick that fails.
    fn explored(
        &mut self,
        t: Task,
        (count, least): (i64, Option<i64>),
        criterion: String,
        n: &mut usize,
    ) -> Step {
        let line = t.line;
        let out = t.out_name.clone();
        let (list, index, choice) = (
            format!("{out}_candidates"),
            format!("{out}_number"),
            format!("{out}_choice"),
        );
        let dropped = format!("{out}_dropped");
        let skips = crate::failure::skips(t.on_fail.as_deref().unwrap_or_default());
        let mut candidate = t.clone();
        candidate.talks = Talks::Reads;
        candidate.open = least.map(|_| Open::Candidate);
        candidate.goal.push(Part::Lit(
            // In brackets and addressed to the agent: a small model handed
            // this as a plain sentence gave the sentence back as its answer.
            "\n\n(A note to you, not part of the answer: several candidates are being written side by side and the best one is kept; this is number "
                .to_string(),
        ));
        candidate.goal.push(Part::Expr(Expr::Var(index.clone())));
        candidate.goal.push(Part::Lit(format!(
            " of {count}. Take an approach of your own rather than the most obvious one.)"
        )));
        let candidates = Step::For(For {
            bind: Some(list.clone()),
            var: index,
            iter: Expr::List((1..=count).map(|i| Expr::Lit(Value::from(i))).collect()),
            parallel: Some(Width::Fixed(count)),
            isolated: least.map(|_| dropped.clone()),
            isolated_with: Lost::Why,
            again: None,
            trip: vec![],
            first: None,
            first_src: String::new(),
            coming: false,
            more: None,
            counted: false,
            deep: false,
            steps: vec![
                Step::Task(candidate),
                Step::Yield(Expr::Var(out.clone()), line),
            ],
            line,
            seq: self.next_block(),
            def: crate::journal::key_of(&[&t.def.to_string(), "candidates"]),
        });
        let mut goal = vec![Part::Lit(
            "Several candidates were written for this task:\n\n".to_string(),
        )];
        goal.extend(t.goal.iter().cloned());
        goal.push(Part::Lit(format!(
            "\n\nThey are in `{list}`, in order, the first being number 1. Choose the one that best meets this: {criterion}\nHand in its number."
        )));
        // One that passed: of all there are, or of those left.
        let (last, last_src) = match least {
            None => (Expr::Lit(Value::from(count)), count.to_string()),
            Some(_) => (
                Expr::Field(Box::new(Expr::Var(list.clone())), "len".to_string()),
                format!("{list}.len"),
            ),
        };
        let is_one = Expr::Binary(
            Box::new(Expr::Var(choice.clone())),
            "!=",
            Box::new(Expr::Lit(Value::Null)),
        );
        let within = Expr::Binary(
            Box::new(Expr::Binary(
                Box::new(Expr::Var(choice.clone())),
                ">=",
                Box::new(Expr::Lit(Value::from(1))),
            )),
            "&&",
            Box::new(Expr::Binary(
                Box::new(Expr::Var(choice.clone())),
                "<=",
                Box::new(last),
            )),
        );
        let within_src = format!("{choice} >= 1 && {choice} <= {last_src}");
        let (within, within_src) = match skips {
            true => (
                Expr::Binary(Box::new(is_one.clone()), "&&", Box::new(within)),
                format!("{choice} != none && {within_src}"),
            ),
            false => (within, within_src),
        };
        let picker = Step::Task(Task {
            name: format!("{}_pick", t.name),
            out_name: choice.clone(),
            out_type: match skips {
                true => Type::Optional(Box::new(Type::Int)),
                false => Type::Int,
            },
            label: None,
            by: t.by.clone(),
            system: t.system.clone(),
            goal,
            history: t.history.clone(),
            tools_when: vec![],
            without: vec![],
            tools: vec![],
            theirs: vec![],
            both: vec![],
            hands: None,
            reads: vec![list.clone()],
            fixed: vec![],
            requires: vec![],
            needs: vec![],
            unless: vec![],
            answer_from: vec![],
            questions: None,
            conversation: t.conversation.clone().filter(|_| crate::talk::apart(&t)),
            talks: Talks::Picks(list.clone()),
            delegates: vec![],
            makes: None,
            autonomy: t.autonomy,
            fixes: vec![],
            example: None,
            allow_empty: false,
            untraced: false,
            metadata: vec![],
            exact: false,
            unchecked_ok: false,
            reuse: None,
            reuse_most: None,
            ensures: vec![Ensure::Expr(within, within_src, None)],
            best: None,
            on_fail: t.on_fail.clone(),
            within: None,
            quiet: None,
            house: true,
            open: least.map(|least| {
                Open::Pick(Box::new(Enough {
                    kept: Expr::Var(list.clone()),
                    dropped: Expr::Var(dropped.clone()),
                    least,
                    of: count,
                }))
            }),
            kept: Default::default(),
            line,
            num: next_num(n),
            def: crate::journal::key_of(&[&t.def.to_string(), "pick", &criterion]),
        });
        let kept = || {
            vec![Step::Yield(
                Expr::Call(
                    Box::new(Expr::Var(list.clone())),
                    "at".to_string(),
                    vec![Arg::Expr(Expr::Var(choice.clone()))],
                ),
                line,
            )]
        };
        let keep = Step::If(IfStep {
            bind: Some(out),
            cond: match skips {
                true => is_one.clone(),
                false => Expr::Lit(Value::Bool(true)),
            },
            src: match skips {
                true => format!("{choice} != none"),
                false => "true".to_string(),
            },
            then: kept(),
            els: match skips {
                true => vec![Step::Yield(Expr::Lit(Value::Null), line)],
                false => kept(),
            },
            line,
            seq: self.next_block(),
            def: crate::journal::key_of(&[&t.def.to_string(), "keep"]),
            def_then: crate::journal::key_of(&[&t.def.to_string(), "keep", "then"]),
            def_else: crate::journal::key_of(&[&t.def.to_string(), "keep", "else"]),
            else_line: 0,
            arm: false,
            last_arm: None,
        });
        Step::Seq(vec![candidates, picker, keep])
    }

    fn task(&mut self) -> PResult<Task> {
        let line = self.line();
        let start = self.named_at.take().unwrap_or(self.pos);
        self.expect_kw("task")?;
        // `let note = task "A welcome note for {name}"`: the goal where the
        // name would be. The task is named after what it makes.
        let short = matches!(self.peek(), Tok::Str(_));
        let name = match (&self.named, short) {
            (Some((said, _)), true) => said.clone(),
            (None, true) => {
                return self.err(
                    "a task written with its goal alone is given a name by what it makes: `let note = task \"...\"`, or `return task \"...\"`",
                )
            }
            _ => self.ident()?,
        };
        if self.is_sym("(") {
            return self.stop(&format!(
                "a task written among the steps takes no inputs: it reads what stands above it (`let half = length / 2`, then `{{half}}` in its goal). One with inputs is declared at the top of a file, `task {name}(length: Int) -> ...`, and played by `run {name}(8) -> x`"
            ));
        }
        let (out_name, out_type) = match self.named.take() {
            Some(said) => {
                if self.is_sym("->") {
                    return self.err(
                        "this task's result is named before it (`name: Type = task ...`): it is not named again with `->`",
                    );
                }
                said
            }
            None => {
                if self.is_sym("{") || self.is_sym(":") {
                    return self.stop("a task says what it hands in, and its type: `task draft -> reply: Text { goal: \"...\" }`");
                }
                self.expect_sym("->")?;
                let out_name = self.ident()?;
                self.expect_sym(":")?;
                (out_name, self.ty()?)
            }
        };
        let said = if short {
            let l = self.line();
            let s = self.raw_string()?;
            Some(self.parts(&s, l)?)
        } else {
            None
        };
        if self.is_kw("by") && matches!(self.peek_n(1), Tok::Ident(_)) {
            return self.stop(habits::BY_WHOM);
        }
        // Written short, a task may stop at its goal.
        let open = !short || self.is_sym("{");
        if open {
            self.expect_sym("{")?;
        }
        let mut t = Task {
            name,
            out_name,
            out_type,
            label: None,
            goal: vec![],
            history: None,
            tools_when: vec![],
            without: vec![],
            by: None,
            system: None,
            tools: vec![],
            theirs: vec![],
            both: vec![],
            hands: None,
            reads: vec![],
            fixed: vec![],
            requires: vec![],
            needs: vec![],
            unless: vec![],
            answer_from: vec![],
            questions: None,
            conversation: None,
            talks: Default::default(),
            delegates: vec![],
            makes: None,
            autonomy: None,
            fixes: vec![],
            within: None,
            quiet: None,
            example: None,
            allow_empty: false,
            untraced: false,
            metadata: vec![],
            exact: false,
            unchecked_ok: false,
            reuse: None,
            reuse_most: None,
            ensures: vec![],
            best: None,
            on_fail: None,
            house: false,
            open: None,
            kept: Default::default(),
            line,
            num: 0,
            def: 0,
        };
        if let Some(goal) = said {
            t.goal = goal;
        }
        while open && !self.is_sym("}") {
            let l = self.line();
            if short
                && (self.is_kw("goal") || self.is_kw("prompt"))
                && matches!(self.peek_n(1), Tok::Sym(":"))
            {
                return self.err(
                    "this task's goal is written before its braces: it is not said again inside",
                );
            }
            if self.setting("label")? {
                t.label = Some(self.label()?);
            } else if self.setting("fix")? {
                t.fixes.push(self.expr_src()?);
            } else if self.setting("example")? {
                if t.example.is_some() {
                    return self.err("a task shows one `example`");
                }
                t.example = Some(self.expr_src()?);
            } else if self.setting("empty")? {
                if self.ident()? != "ok" {
                    return self.err("`empty: ok` is the one thing to say of an empty result");
                }
                t.allow_empty = true;
            } else if self.is_kw("metadata") && matches!(self.peek_n(1), Tok::Sym(":")) {
                let mut marks = Marks {
                    metadata: std::mem::take(&mut t.metadata),
                    ..Default::default()
                };
                self.marks(&mut marks)?;
                t.metadata = marks.metadata;
            } else if self.setting("trace")? {
                if self.ident()? != "no" {
                    return self.err(
                        "`trace: no` leaves a task out of the run's trace; every other is in it",
                    );
                }
                t.untraced = true;
            } else if self.setting("unchecked")? {
                if self.ident()? != "ok" {
                    return self
                        .err("`unchecked: ok` is the one thing to say of a result no check reads");
                }
                t.unchecked_ok = true;
            } else if self.setting("reuse")? {
                if t.reuse.is_some() {
                    return self.err("a task says `reuse:` once");
                }
                t.reuse = Some(self.duration("`reuse`")?);
                if self.is_kw("at") && self.is_kw_at(1, "most") {
                    let line = self.line();
                    self.bump();
                    self.bump();
                    let most = match self.bump() {
                        Tok::Int(n) => usize::try_from(n).ok(),
                        _ => None,
                    };
                    let most = most.filter(|n| (1..=crate::reuse::LIMIT).contains(n));
                    let Some(most) = most else {
                        return Err(format!(
                            "line {line}: `reuse: ... at most` is how many results of the task are kept, from 1 to {}, the last ones: `reuse: 30d at most 200`",
                            crate::reuse::LIMIT
                        ));
                    };
                    t.reuse_most = Some(most);
                }
            } else if self.setting("within")? {
                if t.within.is_some() {
                    return self.err("a task says `within:` once");
                }
                t.within = Some(self.within("within")?);
            } else if self.setting("quiet")? {
                if t.quiet.is_some() {
                    return self.err("a task says `quiet:` once");
                }
                t.quiet = Some(self.within("quiet")?);
            } else if self.setting("by")? {
                t.by = Some(self.agent_ref()?);
            } else if self.setting("system")? {
                t.system = Some(self.system_text(l)?);
            } else if (self.is_kw("goal") || self.is_kw("prompt"))
                && matches!(self.peek_n(1), Tok::Sym(":"))
            {
                let exact = self.is_kw("prompt");
                if !t.goal.is_empty() {
                    return self.err(if exact != t.exact {
                        "a task says what is asked once: by its `goal`, which the engine puts to the model with what it can read and the checks, or by a `prompt`, sent as it is written"
                    } else if exact {
                        "a task says `prompt:` once"
                    } else {
                        "a task says `goal:` once"
                    });
                }
                self.bump();
                self.bump();
                t.exact = exact;
                // Written here, or a value: a text kept in a file and given
                // what it reads (`goal: brief(ticket, team)`).
                if matches!(self.peek(), Tok::Str(_)) {
                    let s = self.raw_string()?;
                    t.goal = self.parts(&s, l)?;
                } else {
                    t.goal = vec![Part::Expr(self.expr()?)];
                }
            } else if self.setting("history")? {
                if t.history.is_some() {
                    return self.err("a task says `history:` once");
                }
                t.history = Some(self.expr_src()?);
            } else if self.setting("tools")? {
                let (tools, fixed, sometimes) = self.offered_list()?;
                t.tools.splice(0..0, tools);
                t.fixed.extend(fixed);
                t.tools_when = sometimes;
            } else if self.setting("questions")? {
                self.questions(&mut t)?;
            } else if self.setting("conversation")? {
                if t.conversation.is_some() {
                    return self.err("a task says `conversation:` once");
                }
                t.conversation = Some(self.expr_src()?);
            } else if self.is_kw("handoffs") || self.is_kw("speakers") {
                if t.hands.is_some() {
                    return self.err("a task says whom it may go to once: `handoffs: [billing, tech] up to 4`, or `speakers: [critic, writer] up to 10`");
                }
                t.hands = Some(self.hands()?);
            } else if self.setting("without")? {
                if !t.without.is_empty() {
                    return self.err("a task says `without:` once");
                }
                t.without = self.left_out()?;
            } else if self.setting("reads")? {
                t.reads = self.reads_list(&mut t.kept)?;
            } else if self.setting("remembers")? {
                let mut r = self.remembers()?;
                // `language` alone stands for the same field of the result.
                for (field, e, _) in &mut r.fields {
                    if matches!(e, Expr::Var(v) if v.is_empty()) {
                        *e = Expr::Field(Box::new(Expr::Var(t.out_name.clone())), field.clone());
                    }
                }
                t.kept.remembers.push(r);
            } else if self.setting("knows")? {
                t.kept.knows.extend(self.knows_list()?);
            } else if self.setting("learns")? {
                let who = t.name.clone();
                self.learns(&who, &mut t.kept)?;
            } else if self.is_kw("require") && !matches!(self.peek_n(1), Tok::Sym(":" | "=")) {
                self.task_needs(&mut t)?;
            } else if self.setting("requires")? {
                t.requires = self.ident_list()?;
            } else if self.setting("answer")? {
                t.answer_from = self.ident_list()?;
            } else if self.setting("delegates")? {
                t.delegates = self.ident_list()?;
            } else if self.setting("makes")? {
                let at = self.line();
                match self.bump() {
                    Tok::Int(n) if (1..=100).contains(&n) => t.makes = Some(n as usize),
                    _ => {
                        return Err(format!(
                            "line {at}: `makes:` is how many tasks and workflows the agent may make, 1 to 100 (`makes: 4`)"
                        ))
                    }
                }
            } else if self.setting("explore")? {
                self.explore.0 = Some(self.int()?);
                if self.is_kw("at") && self.is_kw_at(1, "least") {
                    self.bump();
                    self.bump();
                    self.explore_least = Some(self.int()?);
                }
            } else if self.setting("pick")? {
                self.explore.1 = Some(self.label()?);
            } else if self.setting("autonomy")? {
                t.autonomy = Some(self.autonomy()?);
            } else if self.is_kw("best") && self.is_kw_at(1, "of") {
                if t.best.is_some() {
                    return self.err("a task says `best of` once");
                }
                self.bump();
                self.bump();
                let line = self.line();
                let count = match self.bump() {
                    Tok::Int(n) if (2..=8).contains(&n) => n as u32,
                    Tok::Int(n) => {
                        return Err(format!(
                            "line {line}: `best of {n}`: a task makes 2 to 8 candidates (`best of 3 by expert \"...\"`)"
                        ))
                    }
                    other => {
                        return Err(format!(
                            "line {line}: `best of` is followed by how many candidates the task makes, 2 to 8 (`best of 3 by expert \"...\"`), found {}",
                            describe(&other)
                        ))
                    }
                };
                if !self.is_kw("by") {
                    return self.err("`best of 3` says who picks: `best of 3 by expert \"what makes one better\"`");
                }
                self.bump();
                let by = self.agent_ref()?;
                let pline = self.line();
                if !matches!(self.peek(), Tok::Str(_)) {
                    return self.err("`best of 3 by expert` is followed by what makes one candidate better, in quotes");
                }
                let raw = self.raw_string()?;
                t.best = Some(BestOf {
                    count,
                    by,
                    prompt: self.parts(&raw, pline)?,
                    text: plain(&raw),
                    line: l,
                });
            } else if self.is_kw("ensure") {
                t.ensures.push(self.ensure()?);
            } else if self.is_kw("should") {
                t.ensures.push(self.should()?);
            } else if self.eat_kw("on") {
                self.expect_kw("fail")?;
                let who = format!("task `{}`", t.name);
                let mut held = t.on_fail.take();
                self.fail_into(&mut held, &who, line)?;
                t.on_fail = held;
            } else {
                if let Some(meant) = self.a_setting_meant() {
                    return self.stop(&meant);
                }
                let hint = match self.peek() {
                    Tok::Ident(k) => crate::check::near(
                        k,
                        [
                            "label",
                            "by",
                            "system",
                            "goal",
                            "prompt",
                            "history",
                            "tools",
                            "without",
                            "requires",
                            "questions",
                            "conversation",
                            "handoffs",
                            "speakers",
                            "delegates",
                            "makes",
                            "reads",
                            "remembers",
                            "knows",
                            "learns",
                            "autonomy",
                            "fix",
                            "example",
                            "empty",
                            "unchecked",
                            "reuse",
                            "within",
                            "quiet",
                            "best",
                            "ensure",
                            "should",
                            "on",
                        ]
                        .into_iter(),
                    ),
                    _ => String::new(),
                };
                let of = |back: usize| self.pos.checked_sub(back).map(|i| &self.toks[i].tok);
                if self.is_sym("(")
                    && matches!(of(2), Some(Tok::Sym(":")))
                    && matches!(of(3), Some(Tok::Ident(k)) if k == "system")
                {
                    return self.stop("the `system` of a task is a text in quotes: `system: \"{expert()}\"` for one worked out");
                }
                if matches!(self.peek(), Tok::Ident(w) if ["let", "call", "say", "if", "for"].contains(&w.as_str()))
                {
                    let w = self.written();
                    return self.stop(&format!(
                        "`{w}` is a step, and a task holds none: it stands before the task, or after it (a task that is always played with such steps is a workflow that holds them all, played by `run`)"
                    ));
                }
                if let Some(why) = self.no_colon(&[
                    "label",
                    "by",
                    "system",
                    "goal",
                    "prompt",
                    "history",
                    "tools",
                    "without",
                    "requires",
                    "delegates",
                    "makes",
                    "reads",
                    "remembers",
                    "knows",
                    "learns",
                ]) {
                    return self.stop(&why);
                }
                return self.err(&format!(
                    "a task takes `label`, `by`, `system`, `goal` (or `prompt`), `history`, `answer`, `tools`, `without`, `requires`, `questions`, `conversation`, `handoffs`, `speakers`, `delegates`, `makes`, `reads`, `remembers`, `knows`, `learns`, `require`, `autonomy`, `explore`, `fix`, `example`, `empty: ok`, `unchecked: ok`, `reuse`, `within`, `quiet`, `trace`, `best of`, `ensure`, `should` and `on fail`{}",
                    hint
                ));
            }
        }
        if open {
            self.expect_sym("}")?;
        }
        // Short, and with no check of its own: it is held to its type and
        // to having something in it. `leash test` says what that lets by.
        if short && t.ensures.iter().all(Ensure::soft) {
            let out = t.out_name.clone();
            t.ensures.push(Ensure::Expr(
                Expr::Field(Box::new(Expr::Var(out.clone())), "exists".into()),
                format!("{out}.exists"),
                Some(vec![Part::Lit("something is handed in".into())]),
            ));
        }
        t.def = self.fingerprint(start);
        Ok(t)
    }

    /// `as finance who dana`, in a test: who does it.
    fn by_whom(&mut self, what: &str) -> PResult<Option<By>> {
        let fresh = self.is_kw("fresh");
        if fresh && !crate::people::FRESH.contains(&what) {
            return self.stop(&crate::people::not_fresh(what));
        }
        self.eat_kw("fresh");
        if !self.is_kw("as") && !self.is_kw("who") && !self.is_kw("refused") {
            if fresh {
                return self.stop("say who does it, after `fresh`: `answer paid with pass \"bo\" fresh as clerk who ana`");
            }
            return Ok(None);
        }
        let role = match self.eat_kw("as") {
            true => Some(self.ident()?),
            false => None,
        };
        let who = match self.eat_kw("who") {
            true => self.person()?,
            false => role.clone().unwrap_or_default(),
        };
        let refused = match (self.eat_kw("refused"), self.peek().clone()) {
            (true, Tok::Str(_)) => Some(self.string()?),
            (said, _) => said.then(String::new),
        };
        Ok(Some(By {
            role,
            who,
            refused,
            fresh,
        }))
    }

    /// `take fixes "A-17" as clerk who ana`, in a test: a person works an
    /// item of a queue. `pass fixes "A-17" to "bo"`, `release fixes "A-17"`,
    /// `note fixes "A-17" "..."`, `close fixes "A-17" done "..."`.
    fn item_hand(&mut self, line: usize) -> PResult<TestStep> {
        let what = self.ident()?;
        let queue = self.ident()?;
        let id = self.expr()?;
        let (mut said, mut blocked, mut evidence) = (None, false, None);
        match what.as_str() {
            "pass" => {
                self.expect_kw("to")?;
                said = Some(self.expr()?);
            }
            "share" => {
                self.expect_kw("with")?;
                said = Some(self.expr()?);
            }
            "note" | "draft" => said = Some(self.expr()?),
            "close" => {
                blocked = self.eat_kw("blocked");
                if !blocked && !self.eat_kw("done") {
                    return self.stop(&format!(
                        "an item is closed `done` or `blocked`: `close {queue} \"A-17\" done as clerk who ana`"
                    ));
                }
                if !self.is_kw("as") && !self.is_kw("evidence") {
                    said = Some(self.expr()?);
                }
                if self.eat_kw("evidence") {
                    evidence = Some(self.expr()?);
                }
            }
            _ => {}
        }
        let Some(by) = self.by_whom(&what)? else {
            return self.stop(&format!(
                "say who does it: `{what} {queue} ... as clerk who ana`"
            ));
        };
        Ok(TestStep::ItemHand(Box::new(ItemHand {
            queue,
            what,
            id,
            said,
            blocked,
            evidence,
            by,
            early: false,
            line,
        })))
    }

    /// `away "ana" until "2027-01-05" cover "ben" as manager who max`, in a
    /// test, or `back "ana"`.
    fn away_line(&mut self, line: usize) -> PResult<TestStep> {
        let back = self.ident()? == "back";
        let mut a = AwayLine {
            who: self.person()?,
            until: None,
            long: None,
            cover: None,
            fresh: false,
            back,
            by: None,
            early: false,
            line,
        };
        loop {
            if back {
                break;
            } else if a.until.is_none() && self.eat_kw("until") {
                a.until = Some(self.string()?);
            } else if a.long.is_none() && self.eat_kw("for") {
                match self.bump() {
                    Tok::Dur(d) => a.long = Some(d),
                    _ => {
                        return Err(format!(
                            "line {line}: `for` says how long they are away: `away \"{}\" for 3d`",
                            a.who
                        ))
                    }
                }
            } else if a.cover.is_none() && self.eat_kw("cover") {
                a.cover = Some(self.person()?);
            } else if !a.fresh && self.eat_kw("fresh") {
                a.fresh = true;
            } else {
                break;
            }
        }
        a.by = self.by_whom("away")?;
        Ok(TestStep::Away(Box::new(a)))
    }

    /// `(case.handler, not starter)`, after the role that is asked: which of
    /// its people.
    fn asked_of(&mut self, role: &str) -> PResult<Vec<AskedOf>> {
        let mut people = vec![];
        if !self.eat_sym("(") {
            return Ok(people);
        }
        while !self.is_sym(")") {
            let at = self.toks[self.pos].start;
            let not = self.eat_kw("not");
            let alone = matches!(self.peek_n(1), Tok::Sym("," | ")"));
            let who = match self.is_kw("starter") && alone {
                true => {
                    self.bump();
                    None
                }
                false => Some(self.expr()?),
            };
            let end = self.toks[self.pos - 1].end;
            people.push(AskedOf {
                not,
                who,
                src: self.src[at..end].to_string(),
            });
            if !self.eat_sym(",") {
                break;
            }
        }
        self.expect_sym(")")?;
        if people.is_empty() {
            return self.err(&format!(
                "`ask {role}(...)` names people of the role: `ask {role}(case.handler)`, `ask {role}(not starter)`; `ask {role}` asks any of them"
            ));
        }
        Ok(people)
    }

    /// Where a workflow written in place takes an input called as one that
    /// `person:` around it reads, its questions would go to somebody else.
    fn another_of_that_name(&self, params: &[Param]) -> Option<String> {
        self.persons.iter().find_map(|(role, people, _)| {
            let mut read = vec![];
            for e in people.iter().filter_map(|p| p.who.as_ref()) {
                crate::expr::reads(e, &mut vec![], &mut read);
            }
            let n = read.iter().find(|n| params.iter().any(|p| p.name == **n))?;
            Some(format!(
                "`person: {role}(...)` of the workflow around reads `{n}`, and this one has an input of that name: give the input another name"
            ))
        })
    }

    /// Whom `person:` says a question to a role is for, here.
    fn whom(&self) -> crate::ast::Whom {
        let all = self.persons.iter();
        all.map(|(role, people, _)| (role.clone(), people.clone()))
            .collect()
    }

    /// One of the roles a question is put to: `clerk(case.handler)`.
    fn asked_role(&mut self) -> PResult<(String, Vec<AskedOf>)> {
        let role = self.ident()?;
        let people = self.asked_of(&role)?;
        let whom = self.persons.iter().find(|p| p.0 == role);
        let people = match whom.filter(|_| people.is_empty()) {
            Some((_, whom, _)) => whom.clone(),
            None => people,
        };
        Ok((role, people))
    }

    fn ask_step(&mut self) -> PResult<AskStep> {
        let line = self.line();
        let start = self.pos;
        self.expect_kw("ask")?;
        if matches!(self.peek(), Tok::Str(_)) {
            return self.stop(&self.a_question("owner"));
        }
        let (role, people) = self.asked_role()?;
        let mut also = vec![];
        while self.eat_sym(",") {
            let more = self.asked_role()?;
            if more.0 == role || also.iter().any(|(r, _)| *r == more.0) {
                return self.stop(&format!(
                    "`{0}` is asked twice here: name its people once, `ask {0}(ana, handler)`",
                    more.0
                ));
            }
            also.push(more);
        }
        if matches!(self.peek(), Tok::Str(_) | Tok::Sym(":" | "{")) {
            return self.stop(&self.a_question(&role));
        }
        self.expect_sym("->")?;
        let out_name = self.ident()?;
        if self.is_sym("{") {
            return self.stop(&format!(
                "an answer has a type: `ask {role} -> {out_name}: Text {{ ... }}`, or `{out_name}: Approval` for a yes or a no"
            ));
        }
        self.expect_sym(":")?;
        let out_type = self.ty()?;
        self.expect_sym("{")?;
        let mut a = AskStep {
            role,
            people,
            also,
            out_name,
            out_type,
            label: None,
            show: None,
            draft: None,
            timeout: None,
            backup: None,
            moves: vec![],
            release: None,
            suspend: None,
            at_once: false,
            early: false,
            press: Work::default(),
            teaches: None,
            talks: false,
            apart: None,
            ensures: vec![],
            line,
            num: 0,
            def: 0,
        };
        while !self.is_sym("}") {
            if self.setting("label")? {
                a.label = Some(self.label()?);
            } else if self.setting("show")? {
                a.show = Some(self.expr()?);
            } else if self.setting("draft")? {
                a.draft = Some(self.expr()?);
            } else if self.is_kw("ensure") {
                let l = self.line();
                let en = self.ensure()?;
                a.ensures.push((en, l));
            } else if self.setting("teaches")? {
                let l = self.line();
                a.teaches = Some((self.ident()?, l));
            } else if self.setting("conversation")? {
                let l = self.line();
                if !self.eat_kw("none") {
                    return self.stop("a question is of the conversation its workflow shares by itself: `conversation: none` keeps one out of it");
                }
                a.apart = Some(l);
            } else if self.setting("early")? {
                let l = self.line();
                a.early = self.yes_or_no("early", l)?;
            } else if self.eat_kw("timeout") {
                if self.is_sym(":") {
                    return self.stop("a question's `timeout` is written with no `:`, and says what is done then: `timeout 24h then abort`");
                }
                let d = match self.bump() {
                    Tok::Dur(d) => d,
                    _ => return self.err("expected a duration after `timeout`"),
                };
                self.eat_kw("then");
                if !["notify", "abort", "log", "call", "skip"]
                    .iter()
                    .any(|w| self.is_kw(w))
                {
                    let word = match self.peek() {
                        Tok::Ident(w) => w.clone(),
                        _ => String::new(),
                    };
                    return self.stop(&habits::nobody_answered(&word, &d));
                }
                const SETTINGS: [&str; 15] = [
                    "label",
                    "show",
                    "draft",
                    "ensure",
                    "teaches",
                    "conversation",
                    "early",
                    "priority",
                    "due",
                    "timeout",
                    "else",
                    "pass",
                    "release",
                    "suspend",
                    "begin",
                ];
                a.timeout = Some((d, self.actions_up_to(&SETTINGS)?));
            } else if self.is_kw("else") && a.backup.is_none() {
                // `else admin after 4h`: who else is asked, once that time passed.
                self.bump();
                let role = self.ident()?;
                a.backup = Some((role, self.after_so_long()?));
            } else if self.is_kw("pass") {
                self.bump();
                self.expect_kw("to")?;
                let role = self.ident()?;
                let people = self.asked_of(&role)?;
                let fresh = self.eat_kw("fresh");
                let after = self.after_so_long()?;
                let ms = |d: &str| crate::expr::duration_ms(d);
                if a.moves.last().is_some_and(|m| ms(&m.after) >= ms(&after)) {
                    return self.stop(&format!(
                        "each `pass to` is later than the one before it, counted from when the question was put: `pass to {role} after ...` more than {}",
                        a.moves.last().map_or("", |m| m.after.as_str())
                    ));
                }
                a.moves.push(AskMove {
                    role,
                    people,
                    after,
                    fresh,
                });
            } else if self.is_kw("release") && a.release.is_none() {
                a.release = Some(self.lapse()?);
            } else if self.is_kw("begin") && !a.at_once {
                self.begin_at_once()?;
                a.at_once = true;
            } else if self.is_kw("suspend") && a.suspend.is_none() {
                self.bump();
                if !(self.eat_kw("up") && self.eat_kw("to")) {
                    return self.stop("a question whose time may stand still says for how long at most: `suspend up to 5d`");
                }
                a.suspend = Some(self.so_long("`suspend up to`")?);
            } else if self.pressing(&mut a.press)? {
            } else {
                if let Some(why) = self.no_colon(&["label", "show", "draft", "teaches", "early"]) {
                    return self.stop(&why);
                }
                return self.err("an ask takes `label`, `show`, `draft`, `ensure`, `teaches`, `conversation: none`, `early`, `priority`, `due`, `timeout`, `else <role> after <duration>`, `pass to <role> after <duration>`, `release after <duration>`, `suspend up to <duration>` (a minute or more) and `begin at once`");
            }
        }
        self.expect_sym("}")?;
        a.def = self.fingerprint(start);
        Ok(a)
    }

    /// `begin at once`: whoever has the work is at it.
    fn begin_at_once(&mut self) -> PResult<()> {
        self.bump();
        if self.eat_kw("at") && self.eat_kw("once") {
            return Ok(());
        }
        self.stop("work that is begun as soon as somebody has it says so with `begin at once`")
    }

    /// `release after 2h`, `release fresh after 2h`.
    fn lapse(&mut self) -> PResult<Lapse> {
        self.bump();
        let fresh = self.eat_kw("fresh");
        let after = self.after_so_long()?;
        Ok(Lapse { after, fresh })
    }

    /// `after 4h`, of a question that is still open then.
    fn after_so_long(&mut self) -> PResult<String> {
        self.expect_kw("after")?;
        self.so_long("`after`")
    }

    fn so_long(&mut self, what: &str) -> PResult<String> {
        match self.peek().clone() {
            Tok::Dur(d) if crate::expr::duration_ms(&d).is_some_and(|ms| ms >= 60_000) => {
                self.bump();
                Ok(d)
            }
            _ => self.err(&format!(
                "{what} takes a duration of a minute or more: 30m, 4h, 1d"
            )),
        }
    }

    /// `10%`, `every 10`, then `after N` (judged runs in a row that passed
    /// before the step is trusted) and `back N` (runs judged in full after
    /// a no).
    fn sample(&mut self) -> PResult<Sample> {
        let share = if self.eat_kw("every") {
            match self.bump() {
                Tok::Int(n) if n >= 2 => SampleShare::Every(n as u32),
                _ => return self.err("`sample every` is followed by a whole number from 2: one run in so many is judged"),
            }
        } else {
            let pct = match self.bump() {
                Tok::Int(n) if (1..=99).contains(&n) => n as u32,
                _ => return self.err(
                    "`sample` is followed by a share from 1% to 99% (`sample 10%`), or `every 10`",
                ),
            };
            if !self.eat_sym("%") {
                return self.err("a share is written with `%`: `sample 10%`");
            }
            SampleShare::Percent(pct)
        };
        let (mut after, mut window) = (SAMPLE_AFTER, SAMPLE_WINDOW);
        loop {
            if self.eat_kw("after") {
                after = match self.bump() {
                    Tok::Int(n) if n >= 1 => n as u32,
                    _ => return self.err("`after` is followed by a whole number from 1: judged runs in a row that must pass before the step is trusted"),
                };
            } else if self.eat_kw("back") {
                window = match self.bump() {
                    Tok::Int(n) if n >= 1 => n as u32,
                    _ => return self.err("`back` is followed by a whole number from 1: how many runs are judged in full after a no"),
                };
            } else {
                break;
            }
        }
        Ok(Sample {
            share,
            after,
            window,
        })
    }

    /// `require note != none else "..."`, in a task: what holds before the
    /// task begins, and what is done when it does not. Said with words, the
    /// step fails; with `skip`, the run goes on without the task; with
    /// `wait timeout 3d`, the run waits until it holds.
    #[inline(never)]
    fn task_needs(&mut self, t: &mut Task) -> PResult<()> {
        let (line, start) = (self.line(), self.pos);
        self.bump();
        let (on, src) = self.expr_src()?;
        if !self.eat_kw("else") {
            if let Some(why) = self.after_value() {
                return self.stop(why);
            }
            return Err(format!(
                "line {line}: a task's `require` says what is done when it does not hold: `require {src} else \"...\"` fails the step, `else skip` goes on without the task, and `else wait timeout 3d` waits until it holds"
            ));
        }
        if self.eat_kw("skip") {
            let after = t.needs.len();
            t.unless.push(Unless {
                on,
                src,
                after,
                line,
            });
        } else if self.eat_kw("wait") {
            let step = self.step_wait_held(&mut 0, line, start, (on, src))?;
            if matches!(&step, Step::WaitHeld(w) if w.out_name.is_some()) {
                return Err(format!(
                    "line {line}: what a task waits for has no name of its own: not held in time, the step fails. `wait until ... timeout 3d -> held` above the task says whether it did"
                ));
            }
            t.needs.push(step);
        } else if matches!(self.peek(), Tok::Str(_)) {
            let raw = self.raw_string()?;
            let says = self.parts(&raw, line)?;
            let seq = self.next_block();
            let en = Ensure::Expr(on, src, Some(says));
            let def = self.fingerprint(start);
            t.needs.push(Step::Ensure(en, line, seq, def));
        } else {
            return self.err("a task's `require` is followed, after `else`, by the words the step fails with, by `skip`, or by `wait timeout 3d`");
        }
        Ok(())
    }

    fn ensure(&mut self) -> PResult<Ensure> {
        let line = self.line();
        self.expect_kw("ensure")?;
        let by = self.is_kw("judge") && self.is_kw_at(1, "by");
        let bare_rubric = self.is_kw("judge") && self.is_kw_at(1, "rubric");
        if self.is_kw("judge") && (by || bare_rubric || matches!(self.peek_n(1), Tok::Str(_))) {
            self.bump();
            let mut judge = if by {
                self.bump();
                let jline = self.line();
                let listed = self.eat_sym("[");
                let mut agents = vec![self.agent_ref()?];
                if listed {
                    while self.eat_sym(",") {
                        if self.is_sym("]") {
                            break;
                        }
                        agents.push(self.agent_ref()?);
                    }
                    self.expect_sym("]")?;
                }
                let quorum = if self.eat_kw("quorum") {
                    match self.bump() {
                        Tok::Int(n) if n >= 1 => Some(n as u32),
                        _ => return self.err("`quorum` is followed by a whole number from 1: how many judges must say yes"),
                    }
                } else {
                    None
                };
                let cascade = self.eat_kw("cascade");
                Some(JudgeBy {
                    agents,
                    quorum,
                    listed,
                    rubric: None,
                    line: jline,
                    cascade,
                    with: None,
                    sample: None,
                })
            } else {
                None
            };
            // `rubric brand_voice`: the criteria of a named rubric, each
            // judged, in place of one question.
            if self.is_kw("rubric") {
                let rline = self.line();
                self.bump();
                let name = self.ident()?;
                if judge.as_ref().is_some_and(|j| j.cascade) {
                    return self.err("a `rubric` is judged by a quorum, not a `cascade`: `ensure judge by [a, b] quorum 2 rubric NAME`");
                }
                match &mut judge {
                    Some(j) => j.rubric = Some(name),
                    None => {
                        judge = Some(JudgeBy {
                            agents: vec![],
                            quorum: None,
                            listed: false,
                            rubric: Some(name),
                            line: rline,
                            cascade: false,
                            with: None,
                            sample: None,
                        })
                    }
                }
                // `rubric brand_voice with [evidence]`: each criterion is
                // judged with these in view.
                if self.eat_kw("with") {
                    let shown = self.expr_src()?;
                    if let Some(j) = judge.as_mut() {
                        j.with = Some(shown);
                    }
                }
                let says = if self.is_kw("else") && matches!(self.peek_n(1), Tok::Str(_)) {
                    self.bump();
                    let raw = self.raw_string()?;
                    Some(self.parts(&raw, line)?)
                } else {
                    None
                };
                return Ok(Ensure::Judge(vec![], String::new(), judge, says));
            }
            if !matches!(self.peek(), Tok::Str(_)) {
                return self.err("`ensure judge` is followed by what the judge is asked, in quotes (`ensure judge by expert \"the reply is polite\"`), or by `rubric` and the name of a rubric");
            }
            let s = self.raw_string()?;
            let mut judge = judge;
            // `with [frame1, frame2]` and `sample 10%`, in this order,
            // after what the judge is asked.
            if self.is_kw("with") {
                if judge.is_none() {
                    return self.err("`with` shows media to a judge that is named: `ensure judge by expert \"...\" with [frame]`");
                }
                self.bump();
                let shown = self.expr_src()?;
                if let Some(j) = judge.as_mut() {
                    j.with = Some(shown);
                }
            }
            if self.is_kw("sample") {
                if judge.is_none() {
                    return self.err("`sample` is for a judge that is named: `ensure judge by expert \"...\" sample 10%`");
                }
                self.bump();
                let sample = self.sample()?;
                if let Some(j) = judge.as_mut() {
                    j.sample = Some(sample);
                }
            }
            // What the agent that wrote the result is told besides the
            // judge's own reason.
            let says = self.ensure_says("ensure", line)?;
            return Ok(Ensure::Judge(self.parts(&s, line)?, plain(&s), judge, says));
        }
        let (e, src) = self.expr_src()?;
        // In plain words, for the agent that must meet it and the person
        // who reads why it failed.
        let says = self.ensure_says("ensure", line)?;
        Ok(Ensure::Expr(e, src, says))
    }

    /// `else "at most 400 words"`: why it is asked for, for whoever has to
    /// meet it or reads that it was not.
    fn ensure_says(&mut self, what: &str, line: usize) -> PResult<Option<Vec<Part>>> {
        let (els, at) = (self.is_kw("else"), self.line());
        let why = |t: &Tok| matches!(t, Tok::Str(_));
        if els && why(self.peek_n(1)) {
            self.bump();
            let raw = self.raw_string()?;
            return Ok(Some(self.parts(&raw, line)?));
        }
        // `ensure ok "why"`, `ensure ok, "why"`, `ensure ok else fail "why"`.
        let comma = self.is_sym(",") && why(self.peek_n(1));
        if els || at == line && (why(self.peek()) || comma) {
            return self.stop(&format!("`{what}` says why with `else`, and a text: `{what} <condition> else \"why it does not do\"`. Where the condition does not hold, that is what is said, with no `fail`"));
        }
        Ok(None)
    }

    /// `should note.words <= 400 else "at most 400 words"`: asked for, once
    /// more if it is not so, and refused never.
    fn should(&mut self) -> PResult<Ensure> {
        let line = self.line();
        self.expect_kw("should")?;
        if self.is_kw("judge")
            && (self.is_kw_at(1, "by")
                || self.is_kw_at(1, "rubric")
                || matches!(self.peek_n(1), Tok::Str(_)))
        {
            return self.err("a `should` of a task is a condition the engine works out (`should note.words <= 400`): what a judge would rather see is a `should` of a `rubric`");
        }
        let (e, src) = self.expr_src()?;
        let says = self.ensure_says("should", line)?;
        Ok(Ensure::Should(e, src, says))
    }

    // ---- expressions ----

    /// `trip 5`, `trip n in all or 40%`, `trip 10% of all`, `trip over 20% of all`,
    /// `trip never`.
    fn trips(&mut self, line: usize) -> PResult<Vec<Trip>> {
        if self.eat_kw("never") {
            return Ok(vec![]);
        }
        let mut all: Vec<Trip> = vec![];
        loop {
            // (Unless that is the name of a value: `trip over in all`.)
            let over = self.is_kw("over")
                && match self.peek_n(1) {
                    Tok::Int(_) | Tok::Sym("(") => true,
                    Tok::Ident(w) => !matches!(w.as_str(), "in" | "or"),
                    _ => false,
                };
            if over {
                self.bump();
            }
            let n = match self.peek().clone() {
                Tok::Int(n) => {
                    self.bump();
                    Width::Fixed(n)
                }
                Tok::Sym("{") => return self.err(
                    "`trip` is followed by how many failures stop the loop: `trip 5` in a row, `trip 5 in all`, `trip 40%` of those that ended",
                ),
                // No sum without its brackets: `%` stands after it.
                _ => {
                    let start = self.toks[self.pos].start;
                    let e = self.postfix()?;
                    let end = self.toks[self.pos - 1].end;
                    Width::Of(e, self.src[start..end].to_string())
                }
            };
            if let Tok::Sym(sign @ ("+" | "-" | "*" | "/")) = self.peek() {
                return self.stop(&format!(
                    "a number worked out stands in brackets after `trip`: `trip (n {sign} 1) in all`"
                ));
            }
            let share = self.eat_sym("%");
            let whole = self.eat_kw(if share { "of" } else { "in" });
            if whole {
                self.expect_kw("all")?;
            }
            let at = match (share, whole) {
                (false, false) => TripAt::InARow,
                (false, true) => TripAt::InAll,
                (true, false) => TripAt::Share,
                (true, true) => TripAt::ShareOfAll,
            };
            match n.fixed() {
                Some(n) if over && (n < 0 || share && n > 100) => {
                    return Err(format!(
                        "line {line}: `trip over {}` is {} that may fail before the loop stops",
                        at.said(&n),
                        if share { "the share, from 0% to 100%," } else { "how many" }
                    ))
                }
                Some(_) if over => {}
                Some(n) if share && !(1..=100).contains(&n) => {
                    return Err(format!(
                        "line {line}: `trip {n}%` is a share of the items, from 1% to 100%"
                    ))
                }
                Some(n) if n < 1 => {
                    return Err(format!(
                        "line {line}: `trip {}` is how many failures {} stop the loop, 1 or more (`trip never` for none)",
                        at.said(&n),
                        if whole { "in all" } else { "in a row" }
                    ))
                }
                _ => {}
            }
            if let Some(t) = all.iter().find(|t| t.at == at) {
                let now = Trip { at, over, n };
                return Err(format!(
                    "line {line}: `trip {} or {}` counts the same twice: the smaller of them stops the loop",
                    t.said(&t.n),
                    now.said(&now.n)
                ));
            }
            all.push(Trip { at, over, n });
            if !self.eat_kw("or") {
                return Ok(all);
            }
        }
    }

    fn expr_src(&mut self) -> PResult<(Expr, String)> {
        let start = self.toks[self.pos].start;
        let e = self.expr()?;
        let end = self.toks[self.pos - 1].end;
        // `where a == 1 and b == 2`
        for (w, sign) in [("and", "&&"), ("or", "||")] {
            if self.is_kw(w) && !matches!(self.peek_n(1), Tok::Sym("{")) {
                return self.stop(&format!(
                    "two conditions are joined by `{sign}`, not `{w}`: `a == 1 {sign} b == 2`"
                ));
            }
        }
        Ok((e, self.src[start..end].to_string()))
    }

    pub fn expr(&mut self) -> PResult<Expr> {
        self.inside(VALUE, VALUE_TOO_DEEP, Self::or)
    }

    fn or(&mut self) -> PResult<Expr> {
        let mut left = self.and()?;
        while self.eat_sym("||") {
            left = Expr::Binary(Box::new(left), "||", self.right(Self::and)?);
        }
        self.value_end = self.pos;
        Ok(left)
    }

    fn and(&mut self) -> PResult<Expr> {
        let mut left = self.cmp()?;
        while self.eat_sym("&&") {
            left = Expr::Binary(Box::new(left), "&&", self.right(Self::cmp)?);
        }
        Ok(left)
    }

    fn cmp(&mut self) -> PResult<Expr> {
        let left = self.or_else()?;
        for op in ["==", "!=", ">=", "<=", ">", "<"] {
            if self.eat_sym(op) {
                return Ok(Expr::Binary(Box::new(left), op, self.right(Self::or_else)?));
            }
        }
        Ok(left)
    }

    /// `note ?? "nothing said"`: the value, or what stands for it when
    /// there is none. `a ?? b ?? c` reads from the left.
    fn or_else(&mut self) -> PResult<Expr> {
        let left = self.add()?;
        if self.eat_sym("??") {
            let right = self.inside(1, VALUE_TOO_DEEP, Self::or_else)?;
            return Ok(Expr::Binary(Box::new(left), "??", Box::new(right)));
        }
        Ok(left)
    }

    fn add(&mut self) -> PResult<Expr> {
        let mut left = self.mul()?;
        loop {
            // `1 => "one"` then `-1 => "below"` on the next line: a number
            // followed by what only an arm's head holds begins that arm,
            // and takes nothing from the value before it.
            let next_arm = self.is_sym("-")
                && matches!(self.peek_n(1), Tok::Int(_))
                && (matches!(self.peek_n(2), Tok::Sym("=>") | Tok::Sym("|"))
                    || guarded(&self.toks, self.pos + 2).is_some());
            let op = if next_arm {
                return Ok(left);
            } else if self.eat_sym("+") {
                "+"
            } else if self.eat_sym("-") {
                "-"
            } else {
                return Ok(left);
            };
            left = Expr::Binary(Box::new(left), op, self.right(Self::mul)?);
        }
    }

    fn mul(&mut self) -> PResult<Expr> {
        let mut left = self.unary()?;
        loop {
            // `wait n * 30s`: what is ahead of the `*` is how many times.
            if self.nap_unit == Some(self.pos) {
                return Ok(left);
            }
            let op = if self.eat_sym("*") {
                "*"
            } else if self.eat_sym("/") {
                "/"
            } else if self.eat_sym("%") {
                "%"
            } else {
                return Ok(left);
            };
            left = Expr::Binary(Box::new(left), op, self.right(Self::unary)?);
        }
    }

    /// `0.87`: a number that is not whole. Written `3.0` it is one too: it
    /// is divided as they are.
    fn decimal(&mut self, d: &str) -> PResult<Expr> {
        let digits = d.split(['e', 'E']).next().unwrap_or(d);
        let digits = digits.trim_start_matches(['0', '.']).replace('.', "");
        if digits.trim_end_matches('0').len() > 15 {
            return self.stop(&format!("`{d}`: a Number keeps 15 digits"));
        }
        let Some(n) = crate::number::Num::parse(d) else {
            return self.stop(&format!("`{d}`: a Number is under 1.8e308"));
        };
        self.bump();
        let held = n.number().as_f64().unwrap_or(0.0);
        Ok(Expr::Lit(Value::from(held)))
    }

    fn unary(&mut self) -> PResult<Expr> {
        if self.eat_sym("!") {
            let e = self.inside(1, VALUE_TOO_DEEP, Self::unary)?;
            return Ok(Expr::Not(Box::new(e)));
        }
        if self.eat_sym("-") {
            // `-5.abs` is 5: a number written with its sign is one value,
            // and what follows the `.` is asked of it.
            if self.money_ahead() {
                let e = Expr::Neg(Box::new(Expr::Lit(self.money()?.value())));
                return self.postfix_on(e);
            }
            if let Tok::Int(n) = self.peek().clone() {
                self.bump();
                let e = Expr::Neg(Box::new(Expr::Lit(Value::from(n))));
                return self.postfix_on(e);
            }
            if let Tok::Dec(d) = self.peek().clone() {
                let e = Expr::Neg(Box::new(self.decimal(&d)?));
                return self.postfix_on(e);
            }
            if let Tok::Dur(d) = self.peek().clone() {
                self.bump();
                return self.postfix_on(crate::span::written(&format!("-{d}")));
            }
            let e = self.inside(1, VALUE_TOO_DEEP, Self::unary)?;
            return Ok(Expr::Neg(Box::new(e)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let e = self.primary()?;
        self.postfix_on(e)
    }

    /// `received(p).attributes.get("x-status")`, just read: no attribute has
    /// such a name, and what comes under it has another.
    fn no_attribute(&self, method: &str) -> Option<String> {
        if !matches!(method, "get" | "has") || self.has_own_received() {
            return None;
        }
        let first = self.pos.checked_sub(11)?;
        let said: Vec<&Tok> = self.toks[first..self.pos].iter().map(|t| &t.tok).collect();
        let [Tok::Ident(of), Tok::Sym("("), Tok::Ident(_), Tok::Sym(")"), Tok::Sym(_), Tok::Ident(field), Tok::Sym(_), Tok::Ident(_), Tok::Sym("("), Tok::Str(name), Tok::Sym(")")] =
            said[..]
        else {
            return None;
        };
        if of != crate::attributes::RECEIVED || field != "attributes" {
            return None;
        }
        let known = crate::webhook::attribute(name)?;
        (known != *name).then(|| {
            format!("an attribute's name is small letters and digits, so none is called `{name}`: a header of a message is there without its `-`, `_`, `.` and capitals, `.{method}(\"{known}\")`")
        })
    }

    fn postfix_on(&mut self, mut e: Expr) -> PResult<Expr> {
        loop {
            // `lead?.company`: the field when there is a lead, none when
            // there is not.
            let maybe = self.eat_sym("?.");
            if !maybe && self.is_sym(".") && matches!(self.peek_n(1), Tok::Sym(".")) {
                return self.stop(habits::A_RANGE);
            }
            if !maybe && !self.eat_sym(".") {
                break;
            }
            self.under()?;
            let whole = if maybe {
                Some(std::mem::replace(&mut e, Expr::Var(MAYBE.into())))
            } else {
                None
            };
            let line = self.line();
            // `pair.0`, `nested.0.1`: a part of a tuple, by its place.
            let place = match self.peek().clone() {
                Tok::Int(n) if n >= 0 => Some(vec![n.to_string()]),
                Tok::Dec(d)
                    if d.split('.')
                        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) =>
                {
                    Some(d.split('.').map(String::from).collect())
                }
                // `person."first-name"`: a field by its name in quotes.
                Tok::Str(_) => {
                    let name = self.quoted_name()?;
                    self.pos -= 1;
                    Some(vec![name])
                }
                _ => None,
            };
            if let Some(places) = place {
                self.bump();
                for p in places {
                    e = Expr::Field(Box::new(e), p);
                }
                if let Some(of) = whole {
                    e = Expr::Match(
                        Box::new(of),
                        vec![
                            Arm {
                                pats: vec![Pattern::Lit(Value::Null)],
                                guard: None,
                                body: Block {
                                    lets: vec![],
                                    value: Expr::Lit(Value::Null),
                                },
                                line,
                                head: 0,
                            },
                            Arm {
                                pats: vec![Pattern::Bind(MAYBE.into())],
                                guard: None,
                                body: Block {
                                    lets: vec![],
                                    value: e,
                                },
                                line,
                                head: 0,
                            },
                        ],
                        None,
                    );
                }
                continue;
            }
            let name = self.ident()?;
            if self.opens_call() {
                self.bump();
                let (mut args, mut named) = (vec![], vec![]);
                while !self.is_sym(")") {
                    if matches!(self.peek(), Tok::Ident(_))
                        && matches!(self.peek_n(1), Tok::Sym("=>"))
                    {
                        let p = self.binder("the item of `x => ...`")?;
                        self.bump();
                        args.push(Arg::Lambda(p, self.lambda_body()?));
                    } else if matches!(self.peek(), Tok::Ident(_))
                        && matches!(self.peek_n(1), Tok::Sym(":"))
                    {
                        // `xs.map(lambda x: x + 1)`: what was read as a value
                        // is no name of the program's, but a word of Python.
                        if matches!(&self.toks[self.pos - 1].tok, Tok::Ident(w) if w == "lambda") {
                            self.pos -= 1;
                            return self.no_lambda("lambda");
                        }
                        // `order.jq(r"map(select(.qty > $least))", least: 3)`
                        if crate::json::JQ.contains(&name.as_str()) {
                            let of = Expr::Lit(Value::from(self.ident()?));
                            self.bump();
                            named.push(Expr::Tuple(vec![of, self.expr()?]));
                            self.eat_sym(",");
                            continue;
                        }
                        // `order.with(qty: 5)`: a record made of another.
                        if name == "with" {
                            let field = match self.peek() {
                                Tok::Ident(n) => n.clone(),
                                _ => "field".to_string(),
                            };
                            return Err(format!(
                                "line {}: `.with(...)` is of a map, `m.with(key, value)`: a record like another, with one field changed, is written `Order {{ ...order, {field}: ... }}`, with the name of its type",
                                self.line()
                            ));
                        }
                        if crate::members::takes_nothing(&name) {
                            return self.stop(&format!(
                                "`.{name}` is given nothing: `.{name}`, with no brackets after it"
                            ));
                        }
                        return Err(format!(
                            "line {}: `.{name}(...)` is given its values in order, without their names: `.{name}(3)`",
                            self.line()
                        ));
                    } else if let Some(why) = self.odd_lambda() {
                        return self.stop(&why);
                    } else if self.tuple_lambda_ahead() {
                        // `pairs.map((lead, score) => ...)`: each item taken
                        // apart, as an arm of a `match` would.
                        let line = self.line();
                        let (whole, names) = self.tuple_names()?;
                        self.bump();
                        let body = self.lambda_body()?;
                        let parts = names
                            .into_iter()
                            .map(|n| n.map(Pattern::Bind).unwrap_or(Pattern::Wild))
                            .collect();
                        let arm = Arm {
                            pats: vec![Pattern::Tuple(parts)],
                            guard: None,
                            body: Block {
                                lets: vec![],
                                value: body,
                            },
                            line,
                            head: 0,
                        };
                        args.push(Arg::Lambda(
                            whole.clone(),
                            Expr::Match(Box::new(Expr::Var(whole)), vec![arm], None),
                        ));
                    } else {
                        args.push(Arg::Expr(self.expr()?));
                    }
                    if matches!(args.last(), Some(Arg::Lambda(..))) {
                        // `x => x with { a: 2 }`, `x => x.a and x.b`
                        if let Some(why) = self.after_value() {
                            return self.stop(why);
                        }
                    }
                    self.eat_sym(",");
                }
                self.expect_sym(")")?;
                if !named.is_empty() {
                    args.push(Arg::Expr(Expr::List(named)));
                }
                if let Some(why) = self.no_attribute(&name) {
                    self.pos -= 2;
                    return self.stop(&why);
                }
                e = Expr::Call(Box::new(e), name, args);
            } else {
                if crate::attributes::OF_THE_SENDER.contains(&name.as_str()) {
                    let said = crate::attributes::READS_SAID.to_string();
                    self.asked.borrow_mut().insert(said);
                }
                if name == "trail" {
                    let its = crate::attributes::READS_TRAIL.to_string();
                    self.asked.borrow_mut().insert(its);
                }
                e = Expr::Field(Box::new(e), name);
            }
            if let Some(of) = whole {
                let arm = |pat: Pattern, value: Expr| Arm {
                    pats: vec![pat],
                    guard: None,
                    body: Block {
                        lets: vec![],
                        value,
                    },
                    line,
                    head: 0,
                };
                e = Expr::Match(
                    Box::new(of),
                    vec![
                        arm(Pattern::Lit(Value::Null), Expr::Lit(Value::Null)),
                        arm(Pattern::Bind(MAYBE.into()), e),
                    ],
                    None,
                );
            }
        }
        // `tone(people[0])`: commas may be left out, but a bracket that
        // touches a value is an index, not the next value.
        if self.is_sym("[") && self.toks[self.pos - 1].end == self.toks[self.pos].start {
            return self.stop(match self.peek_n(1) {
                Tok::Str(_) => habits::A_KEY,
                _ => habits::AN_INDEX,
            });
        }
        Ok(e)
    }

    /// One value and what is written in it. The parts are functions of their
    /// own: values are read inside one another, and each level takes the room
    /// of what it reads alone.
    fn primary(&mut self) -> PResult<Expr> {
        let line = self.line();
        self.a_value_can_begin()?;
        if self.money_ahead() {
            return Ok(Expr::Lit(self.money()?.value()));
        }
        match self.peek().clone() {
            Tok::Int(n) => {
                self.bump();
                Ok(Expr::Lit(Value::from(n)))
            }
            Tok::Dec(d) => self.decimal(&d),
            Tok::Dur(d) if crate::span::own(&d).is_some() => {
                self.bump();
                Ok(crate::span::written(&d))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Expr::Str(self.parts(&s, line)?))
            }
            Tok::Sym("(") => self.in_brackets(line),
            // `{ week: 120 }`: a value with no declared type.
            Tok::Sym("{") => Ok(Expr::Struct(String::new(), self.fields_written()?)),
            Tok::Sym("[") => self.list_written(),
            Tok::Ident(name) => {
                self.bump();
                self.a_name(name, line)
            }
            _ => self.no_value(),
        }
    }

    /// `(a + b)`, and with a comma, a few values side by side: `(lead, 3)`.
    fn in_brackets(&mut self, line: usize) -> PResult<Expr> {
        self.bump();
        let e = self.expr()?;
        if !self.is_sym(",") {
            self.expect_sym(")")?;
            return Ok(e);
        }
        let mut items = vec![e];
        while self.eat_sym(",") {
            if self.is_sym(")") {
                break;
            }
            items.push(self.expr()?);
        }
        self.expect_sym(")")?;
        if items.len() < 2 {
            return Err(format!(
                "line {line}: a tuple holds two values or more: `(lead, 3)`"
            ));
        }
        Ok(Expr::Tuple(items))
    }

    /// `[a, b]`, and `[first, ...others]`: a list written with another in
    /// it is the lists around it joined to it, `[first] + others`.
    fn list_written(&mut self) -> PResult<Expr> {
        self.bump();
        let mut items = vec![];
        let mut before: Option<Expr> = None;
        let join = |before: Option<Expr>, more: Expr| match before {
            None => more,
            Some(b) => Expr::Binary(Box::new(b), "++", Box::new(more)),
        };
        while !self.is_sym("]") {
            if self.eat_sym("...") {
                // With nothing before it, it is still held to be a list.
                if before.is_none() || !items.is_empty() {
                    before = Some(join(before, Expr::List(std::mem::take(&mut items))));
                }
                let more = self.expr()?;
                before = Some(join(before, more));
            } else {
                items.push(self.expr()?);
            }
            self.eat_sym(",");
        }
        self.expect_sym("]")?;
        Ok(match before {
            Some(b) if items.is_empty() => b,
            Some(b) => join(Some(b), Expr::List(items)),
            None => Expr::List(items),
        })
    }

    /// What stands before a block: `if move == Closing { return n }` asks which
    /// shape it is, and does not write a `Closing` with fields.
    fn head<T>(&mut self, read: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let was = std::mem::replace(&mut self.heads, true);
        let r = read(self);
        self.heads = was;
        r
    }

    /// Whether the braces here are the block that the value being read stands
    /// before, and not the fields of a value: a value would go on, or be
    /// followed by the block.
    fn a_block_follows(&self) -> bool {
        let mut depth = 0;
        let end = self.toks[self.pos..].iter().position(|t| {
            match t.tok {
                Tok::Sym("{") => depth += 1,
                Tok::Sym("}") => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        let after = end.and_then(|n| self.toks.get(self.pos + n + 1));
        !matches!(after.map(|t| &t.tok), Some(Tok::Sym(s)) if *s != "}")
    }

    /// `{ ...doc, file: f, rule }`: every field of a value, then more. A field
    /// alone is also the name it is read from.
    fn fields_written(&mut self) -> PResult<Vec<StructItem>> {
        let was = std::mem::replace(&mut self.heads, false);
        let r = self.fields_within();
        self.heads = was;
        r
    }

    fn fields_within(&mut self) -> PResult<Vec<StructItem>> {
        self.bump();
        let mut items = vec![];
        while !self.is_sym("}") {
            if self.eat_sym("...") {
                items.push(StructItem::Spread(self.expr()?));
            } else {
                let f = self.field_name()?;
                let v = if self.eat_sym(":") {
                    self.expr()?
                } else {
                    Expr::Var(f.clone())
                };
                items.push(StructItem::Field(f, v));
            }
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(items)
    }

    /// What a name begins: a value of that name, a call, a value of a type.
    fn a_name(&mut self, name: String, line: usize) -> PResult<Expr> {
        match name.as_str() {
            "true" => return Ok(Expr::Lit(Value::Bool(true))),
            "false" => return Ok(Expr::Lit(Value::Bool(false))),
            "if" if self.value_follows() => return self.if_expr(),
            "match" if self.value_follows() => return self.match_expr(),
            "check" if matches!(self.peek(), Tok::Ident(_)) => {
                if let (Tok::Sym("."), Tok::Ident(tool)) = (self.peek_n(1), self.peek_n(2)) {
                    let why = format!("a check calls a tool by its own name: `check {tool}(...)`");
                    return self.stop(&why);
                }
                let tool = self.ident()?;
                return Ok(Expr::Check(tool, self.named_args()?));
            }
            "business_hours" if self.opens_call() => return self.business_hours(line),
            _ => {}
        }
        // `name(a, b)`: a rule of the file, asked about these values.
        if self.opens_call() {
            let (args, names) = self.given(&name)?;
            // Given a value by name, it is an agent handed to a
            // workflow: `review(text, checker: senior(effort: "high"))`.
            if !names.is_empty() {
                return Ok(Expr::Agent(AgentRef {
                    name,
                    args,
                    names,
                    handed: false,
                    path: vec![],
                    line,
                }));
            }
            // What came with a signal: `received(order).subject`.
            if name == crate::attributes::RECEIVED && !self.has_own_received() {
                let [Expr::Var(of)] = args.as_slice() else {
                    return Err(format!(
                        "line {line}: `received` takes the name a signal has here: `received(order).id`"
                    ));
                };
                let key = crate::attributes::key(of);
                let mut asked = self.asked.borrow_mut();
                asked.insert(crate::attributes::READS.to_string());
                asked.insert(key.clone());
                return Ok(Expr::Var(key));
            }
            // What the agent of a task did: `work(triage).calls`.
            if name == "work" && !self.has_own_work() {
                if let [Expr::Var(task)] = args.as_slice() {
                    self.asked.borrow_mut().insert(task.clone());
                    if self.gone.contains(task) {
                        let its = crate::work::WORK.to_string();
                        self.asked.borrow_mut().insert(its);
                        return Ok(Expr::Var(crate::ast::work_name(task)));
                    }
                }
                return Ok(Expr::Rule(crate::expr::WORK.to_string(), args));
            }
            return Ok(Expr::Rule(name, args));
        }
        // `List<OrderLine>.from_json(text)`: a list of them.
        let reads = |m: &str| matches!(m, "from_csv" | "from_json" | "from_xml");
        let name = match name == "List" && self.a_list_read() {
            true => {
                self.bump();
                let of = self.ident()?;
                self.bump();
                format!("List<{of}>")
            }
            false => name,
        };
        // A capitalised name followed by `{` builds a value of that type.
        // (By the last of its path: in a module `Lead` is `model::Lead`.)
        let upper = name
            .rsplit("::")
            .next()
            .and_then(|n| n.chars().next())
            .is_some_and(|c| c.is_uppercase());
        // `OrderLine.from_csv(text)`, `Rates.from_json(text)`: values of
        // a type read out of a file's text, field by field.
        if upper
            && self.is_sym(".")
            && matches!(self.peek_n(1), Tok::Ident(m) if reads(m))
            && matches!(self.peek_n(2), Tok::Sym("("))
        {
            self.bump();
            let Tok::Ident(how) = self.bump() else {
                unreachable!()
            };
            self.expect_sym("(")?;
            let text = self.expr()?;
            self.expect_sym(")")?;
            return Ok(Expr::Rule(how, vec![Expr::Lit(Value::String(name)), text]));
        }
        if upper && self.is_sym(".") {
            if let Some(said) = habits::read_as(&name, self.peek_n(1)) {
                return Err(format!("line {}: {said}", self.line()));
            }
        }
        if name == "Map" && self.is_sym("{") {
            return self.map_written();
        }
        if upper && self.is_sym("{") && !(self.heads && self.a_block_follows()) {
            if name == crate::failure::FAILURE {
                self.asked.borrow_mut().insert(name.clone());
            }
            return Ok(Expr::Struct(name, self.fields_written()?));
        }
        if name == crate::attributes::RECEIVED {
            let all = crate::attributes::READS_ALL.to_string();
            self.asked.borrow_mut().insert(all);
        }
        Ok(Expr::Var(name))
    }

    /// `<OrderLine>.from_json(` is next.
    fn a_list_read(&self) -> bool {
        self.is_sym("<")
            && matches!(self.peek_n(1), Tok::Ident(_))
            && matches!(self.peek_n(2), Tok::Sym(">"))
            && matches!(self.peek_n(3), Tok::Sym("."))
            && matches!(self.peek_n(4), Tok::Ident(m) if matches!(m.as_str(), "from_csv" | "from_json" | "from_xml") || habits::reads(m))
    }

    /// `Map { "nord": 3, "{name}": 4 }`: values under texts, in the order they
    /// are written. Read as the list of its pairs made a map:
    /// `[("nord", 3), (name, 4)].to_map`.
    fn map_written(&mut self) -> PResult<Expr> {
        self.bump();
        let mut pairs = vec![];
        while !self.is_sym("}") {
            let at = self.line();
            let key = match self.peek().clone() {
                Tok::Str(s) => {
                    self.bump();
                    Expr::Str(self.parts(&s, at)?)
                }
                _ => {
                    return Err(format!(
                        "line {at}: a key of a map is a text in quotes: `Map {{ \"nord\": 3 }}`, or `Map {{ \"{{name}}\": 3 }}` for the value of a name"
                    ))
                }
            };
            if !self.eat_sym(":") {
                return Err(format!(
                    "line {at}: a key of a map is followed by `:` and its value: `Map {{ \"nord\": 3 }}`"
                ));
            }
            let value = self.expr()?;
            pairs.push(Expr::Tuple(vec![key, value]));
            self.eat_sym(",");
        }
        self.expect_sym("}")?;
        Ok(Expr::Call(
            Box::new(Expr::List(pairs)),
            "to_map".into(),
            vec![],
        ))
    }

    /// Splits `"Bonjour {lead.name}"` into text and expressions.
    fn parts(&self, raw: &str, line: usize) -> PResult<Vec<Part>> {
        let mut out = vec![];
        let mut lit = String::new();
        let mut rest = raw;
        while let Some(i) = rest.find('{') {
            lit.push_str(&rest[..i]);
            // A brace that cannot begin a value is a brace: at the end, before
            // a `}` (`{}`, `{ }`), or before a JSON key (`{"for": ...}`).
            let after = &rest[i + 1..];
            let json_key = after.trim_start().strip_prefix('"').is_some_and(|k| {
                k.find('"')
                    .is_some_and(|e| k[e + 1..].trim_start().starts_with(':'))
            });
            if after.is_empty() || after.trim_start().starts_with('}') || json_key {
                lit.push('{');
                rest = after;
                continue;
            }
            let Some(j) = closing(&rest[i..]) else {
                return Err(format!("line {line}: unclosed `{{` in string"));
            };
            let inner = &rest[i + 1..i + j];
            let e = self.value_in_text(inner, line)?;
            // `{{request}}`, as other tools write it: here a record, and the
            // model would read `{"request": "..."}`.
            if let Expr::Struct(of, items) = &e {
                if let ("", [StructItem::Field(name, Expr::Var(v))]) = (of.as_str(), &items[..]) {
                    let bare = inner.trim().trim_start_matches('{').trim_end_matches('}');
                    if name == v && bare.trim() == name {
                        return Err(format!(
                            "line {line}: `{{{{{name}}}}}` is a value between two braces, which is a record with one field (`{{\"{name}\": ...}}`): a value stands in a text between single ones, `{{{name}}}`, and a brace of the text itself is written `\\{{`"
                        ));
                    }
                }
            }
            if !lit.is_empty() {
                out.push(Part::Lit(plain(&std::mem::take(&mut lit))));
            }
            out.push(Part::Expr(e));
            rest = &rest[i + j + 1..];
        }
        lit.push_str(rest);
        if !lit.is_empty() {
            out.push(Part::Lit(plain(&lit)));
        }
        Ok(out)
    }

    /// `lead.name` of `"Bonjour {lead.name}"`: what stands between the
    /// braces, read as the value it is.
    fn value_in_text(&self, inner: &str, line: usize) -> PResult<Expr> {
        let read = || {
            let toks = lex(inner).map_err(|e| {
                let why = e.split_once(": ").map_or(e.as_str(), |(_, why)| why);
                // A style, a program: its braces are not those of a value.
                match inner.contains(';') || inner.contains('#') {
                    true => crate::fault::said_of(line, &format!("{why}. {}", habits::A_BRACE)),
                    false => crate::fault::said_of(line, why),
                }
            })?;
            let hidden = self.last_str.clone().unwrap_or_default();
            let (toks, _) = named(toks, self.resolve, &hidden);
            let mut p = Parser::new(
                inner,
                toks,
                line.saturating_sub(1),
                self.resolve,
                Default::default(),
            );
            p.in_text = true;
            p.own_work = self.has_own_work().into();
            p.own_received = self.has_own_received().into();
            p.gone = self.gone.clone();
            p.deep.set(self.deep.get());
            p.in_blocks.set(self.in_blocks.get());
            let e = p.expr()?;
            self.asked.borrow_mut().append(&mut p.asked.borrow_mut());
            self.tall.set(self.tall.get().max(p.tall.get()));
            match (p.peek(), p.after_value()) {
                (Tok::Eof, _) => Ok(e),
                (_, Some(meant)) => p.stop(meant),
                _ if a_count(inner) => p.stop(&format!(
                    "`{{{inner}}}` in an ordinary text is a value, and this is a count of a pattern: write the pattern as a raw text, `r\"...{{{inner}}}\"`"
                )),
                _ => p.stop(&format!(
                    "`{{{inner}}}` in a text is to be one value, and is not: write `\\{{` for a brace that is only a brace"
                )),
            }
        };
        // Its place is one of the text it is written in: at the first
        // braces that hold it, one of a `\{` left aside.
        let from = self.src.get(self.str_at..).unwrap_or("");
        let held = format!("{{{inner}}}");
        let at = from
            .match_indices(&held)
            .map(|(i, _)| i)
            .find(|i| !from[..*i].ends_with('\\'));
        // Lines written `\n`: this is a text, a program or a page, whose
        // braces are its own.
        if at.is_none() && inner.contains('\n') {
            return read().map_err(|_| {
                crate::fault::said_of(
                    line,
                    "a `{` in a text begins a value (`{name}`), and what stands here up to its `}` is none: write `\\{` for a brace that is only a brace",
                )
            });
        }
        read().inspect_err(|_| {
            if let Some(i) = at {
                crate::fault::inside(self.src, self.str_at + i + 1);
            }
        })
    }
}

/// Where the `{` that begins `s` is closed: a brace inside a text of the
/// value, or one opened inside the value, is not its end.
pub(crate) fn closing(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0usize;
    let mut k = 0;
    while k < b.len() {
        match b[k] {
            // A text left open: the first brace is the end, as before.
            b'"' => match crate::lexer::text_end(b, k, true) {
                Some(end) => {
                    k = end;
                    continue;
                }
                None => return s.find('}'),
            },
            // A comment inside the value runs to the end of its line.
            b'/' if b.get(k + 1) == Some(&b'/') => {
                while k < b.len() && b[k] != b'\n' {
                    k += 1;
                }
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// Every name a file declares: what `public` can open.
pub fn declared_names(f: &File) -> std::collections::HashSet<String> {
    declared_list(f).into_iter().collect()
}

/// The same, once for each declaration.
pub fn declared_list(f: &File) -> Vec<String> {
    f.workflows
        .iter()
        .map(|w| w.name.clone())
        .chain(f.agents.iter().map(|a| a.name.clone()))
        .chain(f.types.iter().map(|t| t.name.clone()))
        .chain(f.rules.iter().map(|r| r.name.clone()))
        .chain(f.rule_sets.iter().map(|r| r.name.clone()))
        .chain(f.rubrics.iter().map(|r| r.name.clone()))
        .chain(f.failures.iter().map(|r| r.name.clone()))
        .chain(f.sign_ins.iter().map(|r| r.name.clone()))
        .chain(f.tls.iter().map(|t| t.name.clone()))
        .chain(
            f.fns
                .iter()
                .filter(|x| x.method.is_none())
                .map(|x| x.name.clone()),
        )
        .chain(f.traits.iter().map(|t| t.name.clone()))
        .chain(
            f.types
                .iter()
                .flat_map(|t| t.variants.iter().map(|v| v.name.clone())),
        )
        .chain(f.signals.iter().map(|x| x.name.clone()))
        .chain(f.models.iter().map(|m| m.name.clone()))
        .chain(
            f.tools
                .iter()
                .chain(f.handler_sets.iter())
                .filter(|e| !e.builtin && !e.hub)
                .map(|e| e.name.clone()),
        )
        .collect()
}

/// `1,6` of a pattern's `{1,6}`: how many times, and no value.
fn a_count(inner: &str) -> bool {
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    inner
        .split_once(',')
        .is_some_and(|(from, to)| !from.is_empty() && digits(from) && digits(to))
}

/// An `undo` stands after this step: it is of the workflow it plays, one with
/// `within:` or `on fail` of its own too, that ends as it does.
fn undone(s: &mut Step) {
    let within = match s {
        Step::Run(r) => return r.undone = true,
        Step::Workflow(w) => return w.undone = true,
        Step::For(f) if f.again.is_some() => &mut f.steps,
        Step::Race(r) if r.limit.is_some() => &mut r.ways[0],
        _ => return,
    };
    if let [one] | [one, Step::Yield(..)] = within.as_mut_slice() {
        undone(one);
    }
}

/// An `undo` alone, the last of these steps, is of the one above it: what the
/// engine keeps itself it can put back, and nobody else's.
fn puts_back(steps: &mut [Step]) -> PResult<()> {
    let Some((Step::Undo(u), above)) = steps.split_last_mut() else {
        return Ok(());
    };
    above.last_mut().into_iter().for_each(undone);
    if u.back.is_empty() {
        return Ok(());
    }
    /// The number of a step whose doing can be put back, or why it cannot.
    fn its(s: &mut Step) -> Result<usize, String> {
        let what = s.label();
        let Step::Keep(k) = s else {
            return Err(match s {
                Step::Undo(_) => "one `undo` is enough".into(),
                Step::Emit(e) => format!("a signal that was said has been heard: say another, `undo {{ emit {}_off(...) }}`", e.signal),
                Step::Call(_) => format!("only you know what puts `{what}` right: `undo {{ call ... }}`"),
                Step::Run(_) => format!("only you know what puts `{what}` right: `undo {{ ... }}`, or an `undo` in that workflow, played where it fails"),
                _ => format!("of `{what}` there is nothing to put back: `undo {{ ... }}` says steps of your own"),
            });
        };
        let why = match &k.op {
            KeepOp::Note { .. } | KeepOp::Remember { .. } => None,
            KeepOp::Put { until: None, .. } => None,
            KeepOp::Forget { .. } => {
                Some("what is forgotten is gone for good, and is on no record to be put back")
            }
            KeepOp::Put { .. } | KeepOp::Close { .. } | KeepOp::Mark { .. } => {
                Some("where the item stood is not kept: `undo { mark ... }`, or `undo { add ... }`")
            }
            _ => Some("`undo { ... }` says steps of your own"),
        };
        if let Some(why) = why {
            return Err(format!("`{what}`: {why}"));
        }
        k.was = true;
        Ok(k.num)
    }
    let line = u.line;
    let told = |why: String| {
        format!("line {line}: `undo` alone puts back a `note`, a `remember` or an `add`, the step above it: {why}")
    };
    let above = above
        .last_mut()
        .ok_or_else(|| told("there is none above it".into()))?;
    u.back = match above {
        Step::Hold(h) if h.whole => {
            let all: Result<Vec<usize>, String> = h.steps.iter_mut().map(its).collect();
            all.map_err(|e| told(format!("in this `together`, {e}")))?
        }
        one => vec![its(one).map_err(told)?],
    };
    Ok(())
}
