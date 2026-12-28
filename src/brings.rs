//! What a package brings besides its code: sets of tools and agents that the
//! program lets in by their names, and what those may reach (SPEC §1,
//! *Packages*).
//!
//! ```text
//! package shared from "https://github.com/acme/leash-catalog" at "^1.2" {
//!   tools:    [store, crm(search as crm_search)]
//!   agents:   [care]
//!   hosts:    ["petstore.example"]
//!   env:      [STORE_KEY]
//!   programs: ["npx"]
//!   folders:  ["data"]
//! }
//! ```
//!
//! A package is written by somebody else, and a later version of it by them
//! too. So a set of its tools acts for the program only where the program
//! names the set, and with it each host it speaks to, each variable of the
//! machine it reads, each program it starts and each folder of the program its
//! programs work in: a version that takes more is refused until the program
//! says so.

use crate::ast::{Brings, Endpoint, File};
use crate::lexer::{Tok, Token};
use std::cell::RefCell;

thread_local! {
    /// The tools of the package being read that the program calls otherwise,
    /// each with the program's name for it.
    static RENAMED: RefCell<Vec<(String, String)>> = const { RefCell::new(vec![]) };
}

/// `f`, with the tools of a package's file named as the program names them.
pub(crate) fn renaming<T>(names: &[(String, String)], f: impl FnOnce() -> T) -> T {
    struct Back(Vec<(String, String)>);
    impl Drop for Back {
        fn drop(&mut self) {
            RENAMED.with(|r| *r.borrow_mut() = std::mem::take(&mut self.0));
        }
    }
    let _back = Back(RENAMED.with(|r| r.replace(names.to_vec())));
    f()
}

/// Gives each tool that the program calls otherwise its name there, wherever
/// a file of the package names it: where its set declares or lists it, in a
/// `call` or a `check`, in the lists of a task and an agent.
pub(crate) fn rename(toks: &mut Vec<Token>) {
    let names = RENAMED.with(|r| r.borrow().clone());
    if names.is_empty() {
        return;
    }
    // The lists tools stand in, and those of a set that say which tools its
    // server has: there, the server goes on knowing one by its own name.
    const LISTS: [&str; 8] = [
        "tools",
        "requires",
        "answer",
        "once",
        "reads",
        "untrusted",
        "pending",
        "allow",
    ];
    let word = |t: Option<&Token>| match t.map(|t| &t.tok) {
        Some(Tok::Ident(w)) => Some(w.clone()),
        _ => None,
    };
    let sym =
        |t: Option<&Token>, s: &str| matches!(t.map(|t| &t.tok), Some(Tok::Sym(x)) if *x == s);
    let mut out: Vec<Token> = Vec::with_capacity(toks.len() + 2 * names.len());
    // Inside the `[ ]` of a list of tools: the word before it, and how deep.
    let mut list: Option<(String, i32)> = None;
    for i in 0..toks.len() {
        let before = i.checked_sub(1).and_then(|k| toks.get(k));
        if sym(toks.get(i), "[") && list.is_none() {
            let of = i.checked_sub(2).and_then(|k| word(toks.get(k)));
            let of = of.filter(|w| sym(before, ":") && (w == "use" || LISTS.contains(&w.as_str())));
            list = of.map(|w| (w, 0));
        } else if let Some((_, depth)) = &mut list {
            match &toks[i].tok {
                Tok::Sym("(" | "[" | "{") => *depth += 1,
                Tok::Sym("]") if *depth == 0 => list = None,
                Tok::Sym(")" | "]" | "}") => *depth -= 1,
                _ => {}
            }
        }
        let new = word(toks.get(i)).and_then(|w| names.iter().find(|(old, _)| *old == w));
        let Some((_, new)) = new else {
            out.push(toks[i].clone());
            continue;
        };
        let after = word(before);
        let given = after.as_deref() == Some("as");
        let begins = list.as_ref().is_some_and(|(_, d)| *d == 0)
            && !given
            && after.as_deref() != Some("by")
            && !sym(before, ":")
            && !sym(before, ".");
        // `use: [search]`: the server's own name, and now another beside it.
        let served = matches!(&list, Some((w, _)) if w == "use" || w == "allow");
        if begins && served && word(toks.get(i + 1)).as_deref() != Some("as") {
            let mut more = |tok: Tok| {
                out.push(Token {
                    tok,
                    ..toks[i].clone()
                })
            };
            more(toks[i].tok.clone());
            more(Tok::Ident("as".into()));
            more(Tok::Ident(new.clone()));
            continue;
        }
        let called = matches!(
            after.as_deref(),
            Some("tool" | "call" | "check" | "follow" | "resource" | "prompt" | "list")
        ) && sym(toks.get(i + 1), "(")
            || (after.as_deref() == Some("tool") && !sym(toks.get(i + 1), ":"));
        if (begins && !served) || (list.is_some() && given) || called {
            out.push(Token {
                tok: Tok::Ident(new.clone()),
                ..toks[i].clone()
            });
        } else {
            out.push(toks[i].clone());
        }
    }
    *toks = out;
}

/// The name of the package a declaration came with, if the program was read
/// with one.
pub(crate) fn package_of<'a>(file: &File, name: &'a str) -> Option<&'a str> {
    let (first, _) = name.split_once("::")?;
    (file.packages_used.iter())
        .any(|p| p.name == first)
        .then_some(first)
}

/// What one set, agent or workflow of a package reaches.
#[derive(Default)]
struct Reach {
    hosts: Vec<String>,
    env: Vec<String>,
    programs: Vec<String>,
    folders: Vec<String>,
}

/// A folder as it is compared: `./data/` is `data`, the program's own `.`.
fn folder(f: &str) -> &str {
    let f = f.strip_prefix("./").unwrap_or(f).trim_end_matches('/');
    match f.is_empty() {
        true => ".",
        false => f,
    }
}

/// Whether `inner` is that folder or something in it.
fn within(outer: &str, inner: &str) -> bool {
    let (o, i) = (folder(outer), folder(inner));
    let up = i.split(['/', '\\']).any(|p| p == "..") || i.starts_with('/');
    o == i || (!up && (o == "." || i.strip_prefix(o).is_some_and(|r| r.starts_with('/'))))
}

impl Reach {
    fn url(&mut self, url: Option<&String>) {
        let host = url.map(|u| crate::net::host_of(u));
        self.hosts.extend(host.filter(|h| !h.is_empty()));
    }

    fn of_set(e: &Endpoint) -> Reach {
        let mut r = Reach::default();
        match e.url.as_deref().and_then(|u| u.strip_prefix("sqlite:")) {
            Some(file) => r
                .folders
                .push(file.strip_prefix("//").unwrap_or(file).into()),
            None => r.url(e.url.as_ref()),
        }
        // A host that differs from call to call: `{shop}.shops.example`.
        fn widened(h: &mut String) {
            if h.contains('{') {
                let rest = h.rsplit('}').next().unwrap_or("");
                *h = match rest.strip_prefix('.').filter(|r| r.contains('.')) {
                    Some(rest) => format!("*.{rest}"),
                    None => "*".into(),
                };
            }
        }
        // (One that is given whole is at one of the `hosts`.)
        let whole = crate::hosts::whole(e.url.as_deref().unwrap_or("")).is_some();
        r.hosts.retain(|_| !whole || e.hosts.is_empty());
        r.hosts.iter_mut().for_each(widened);
        r.hosts.extend(e.hosts.iter().cloned());
        // An address that comes with each call, held to no host.
        if e.hosts.is_empty() && e.apis.iter().any(|t| t.addressed_by().is_some()) {
            r.hosts.push("*".into());
        }
        if let Some(o) = &e.oauth {
            if o.file.is_some() {
                r.url(Some(&crate::identity::GOOGLE.to_string()));
            }
            // Its server says where people sign in: anywhere.
            if o.discovers {
                r.hosts.push("*".into());
            }
            let more = o.revoke.iter().chain(&o.register).chain(&o.renew);
            for at in [o.at()].into_iter().chain(more) {
                if at.var().is_none() {
                    r.url(at.now().as_ref());
                }
            }
            r.hosts.iter_mut().for_each(widened);
            r.env.extend(o.address_vars().into_iter().map(String::from));
        }
        r.env.extend(e.keys().into_iter().map(String::from));
        r.env.extend(e.url_var.iter().cloned());
        let set = e.headers.iter().chain(&e.env_set);
        r.env.extend(set.filter_map(|h| h.var.clone()));
        r.env.extend(e.env.iter().cloned());
        if let Some(image) = &e.image {
            r.env.extend(image.var.iter().cloned());
            r.programs.extend(image.name.iter().cloned());
            r.folders.extend(e.root.iter().cloned());
            r.folders
                .extend(image.volumes.iter().map(|v| v.folder.clone()));
        } else if e.cli {
            r.folders.push(e.root.clone().unwrap_or(".".into()));
            (r.programs).extend(e.programs().into_iter().map(String::from));
        }
        r.programs.extend(e.command.iter().cloned());
        r
    }
}

/// Each package that brings tools or agents and has a policy of its own,
/// which is not read with the program.
pub(crate) fn unheld(file: &File) -> Vec<String> {
    let brings = |b: &Brings| !b.tools.is_empty() || !b.agents.is_empty();
    (file.packages_used.iter())
        .filter(|p| p.brings.as_ref().is_some_and(brings))
        .filter_map(|p| {
            Some(format!(
                "package {}: its own `policy` ({}) does not come with what it brings: the program's policy alone holds for that, so write there what should hold of it (an `approve`, a `limit`)",
                p.name,
                p.policy.as_ref()?
            ))
        })
        .collect()
}

/// Everything the sets and agents of a package reach is what the program let
/// them: each package that takes more, on the line it is declared.
pub(crate) fn check(file: &File) -> Vec<String> {
    let mut errs = vec![];
    for p in &file.packages_used {
        let own = |name: &str| package_of(file, name) == Some(p.name.as_str());
        let mut all: Vec<(String, Reach)> = vec![];
        let sets = file.tools.iter().chain(&file.handler_sets);
        let doors = file.agents.iter().filter(|a| own(&a.name));
        let doors = doors.filter_map(|a| Some((&a.name, a.door.as_deref()?)));
        let of_sets = sets.clone().filter(|e| own(&e.name)).map(|e| (&e.name, e));
        if let Some((name, _)) = of_sets
            .chain(doors)
            .find(|(_, e)| e.as_the_machine().is_some())
        {
            errs.push(format!(
                "line {}: package {}: `{name}` signs in as the machine the program runs on (`identity`, `profile`), and that is not a package's to use: it is given a key by its variable, in `env: [...]`",
                p.line, p.name
            ));
        }
        for e in sets.filter(|e| own(&e.name)) {
            all.push((format!("`{}`", e.name), Reach::of_set(e)));
        }
        for a in file.agents.iter().filter(|a| own(&a.name)) {
            let mut r = Reach::default();
            r.url(a.url.as_ref());
            let own = [&a.key, &a.url_var, &a.model_var].into_iter().flatten();
            r.env.extend(own.cloned());
            if let Some(e) = &a.door {
                let of = Reach::of_set(e);
                r.hosts.extend(of.hosts);
                r.env.extend(of.env);
            }
            r.env.extend(a.headers.iter().filter_map(|h| h.var.clone()));
            // A model that runs here is fetched from the hub, and the command
            // that serves it is the package's to write.
            if a.source.is_some() {
                r.hosts.push("huggingface.co".into());
            }
            r.programs.extend(a.serve.iter().cloned());
            all.push((format!("the agent `{}`", a.name), r));
        }
        for (w, var, _) in crate::settings(file) {
            if own(&w) {
                let r = Reach {
                    env: vec![var],
                    ..Default::default()
                };
                all.push((format!("`{w}`"), r));
            }
        }
        let none = Brings::default();
        let let_in = p.brings.as_ref().unwrap_or(&none);
        let host =
            |h: &str| (let_in.hosts.iter()).any(|x| x == h || crate::egress::host_matches(x, h));
        let mut lacks = Reach::default();
        let mut who: Vec<String> = vec![];
        for (name, r) in all {
            let more = |all: Vec<String>, into: &mut Vec<String>, has: &dyn Fn(&str) -> bool| {
                let mut any = false;
                for x in all.into_iter().filter(|x| !has(x)) {
                    any = true;
                    if !into.contains(&x) {
                        into.push(x);
                    }
                }
                any
            };
            let a = more(r.hosts, &mut lacks.hosts, &host);
            let b = more(r.env, &mut lacks.env, &|v| {
                let_in.env.iter().any(|x| x == v)
            });
            let c = more(r.programs, &mut lacks.programs, &|v| {
                let_in.programs.iter().any(|x| x == v)
            });
            let d = more(r.folders, &mut lacks.folders, &|v| {
                let_in.folders.iter().any(|x| within(x, v))
            });
            if (a || b || c || d) && !who.contains(&name) {
                who.push(name);
            }
        }
        if who.is_empty() {
            continue;
        }
        // The lists as they are to stand, what is there already with them.
        let list = |key: &str, now: &[String], more: &[String], quoted: bool| {
            let one = |x: &String| match quoted {
                true => format!("{x:?}"),
                false => x.clone(),
            };
            let all: Vec<String> = now.iter().chain(more).map(one).collect();
            (!all.is_empty()).then(|| format!("{key}: [{}]", all.join(", ")))
        };
        // The whole of what stands between its braces, as it is to be.
        let after = |n: &str| n.split_once("::").map_or(n, |(_, r)| r).to_string();
        let sets = let_in.tools.iter().map(|(n, other, _)| {
            let other: Vec<String> = other.iter().map(|(a, b)| format!("{a} as {b}")).collect();
            match other.is_empty() {
                true => after(n),
                false => format!("{}({})", after(n), other.join(", ")),
            }
        });
        let sets: Vec<String> = sets.collect();
        let agents: Vec<String> = let_in.agents.iter().map(|(n, _)| after(n)).collect();
        let say: Vec<String> = [
            list("tools", &[], &sets, false),
            list("agents", &[], &agents, false),
            list("hosts", &let_in.hosts, &lacks.hosts, true),
            list("env", &let_in.env, &lacks.env, false),
            list("programs", &let_in.programs, &lacks.programs, true),
            list("folders", &let_in.folders, &lacks.folders, true),
        ]
        .into_iter()
        .flatten()
        .collect();
        let does = |what: &str, all: &[String]| {
            let all: Vec<String> = all.iter().map(|x| format!("`{x}`")).collect();
            (!all.is_empty()).then(|| format!("{what} {}", all.join(", ")))
        };
        let does: Vec<String> = [
            does("speaks to", &lacks.hosts),
            does("reads", &lacks.env),
            does("starts", &lacks.programs),
            does("works in", &lacks.folders),
        ]
        .into_iter()
        .flatten()
        .collect();
        errs.push(format!(
            "line {}: `package {}`: {} {}, which the program does not say. A package reaches what the program names and no more, a later version of it too. Write `package {} from ... {{ {} }}`",
            p.line,
            p.name,
            who.join(" and "),
            does.join(", and "),
            p.name,
            say.join("  "),
        ));
    }
    errs
}
