//! Branches that say when they begin, or whether they do:
//!
//! ```text
//! parallel news { ... }
//! and prices { ... }
//! and report after news, prices { ... }
//! and alert after 1 of news, prices if urgent { ... }
//!
//! all = for r in reviewers parallel 5 { ... } once 2 as early { ... }
//! ```
//!
//! A branch begins after branches written above it, so none can wait for
//! itself, however far round.

use super::*;
use crate::ast::{leaves, After, Branch, Branches, More};

/// The words a branch is not named by: each says something of the branch.
const NOT_NAMES: [&str; 6] = ["after", "if", "and", "of", "once", "for"];

impl Parser<'_> {
    /// Whether `parallel` or `and`, which is here, is followed by what a
    /// branch may begin with: its block, its name, `after ...` or `if ...`.
    pub(super) fn a_branch_follows(&self) -> bool {
        let word = |t: &Tok, w: &[&str]| matches!(t, Tok::Ident(k) if w.contains(&k.as_str()));
        match (self.peek_n(1), self.peek_n(2)) {
            (Tok::Sym("{"), _) => true,
            (one @ Tok::Ident(_), next) => {
                if word(one, &["after", "if"]) {
                    return !matches!(next, Tok::Sym("="));
                }
                !word(one, &NOT_NAMES)
                    && (matches!(next, Tok::Sym("{")) || word(next, &["after", "if"]))
            }
            _ => false,
        }
    }

    /// `news after a, b if long`, up to its block.
    fn branch_head(&mut self, above: &[Branch]) -> PResult<Branch> {
        let (line, start) = (self.line(), self.pos);
        let name = match self.peek().clone() {
            Tok::Ident(w) if !NOT_NAMES.contains(&w.as_str()) => {
                if above.iter().any(|b| b.name.as_ref() == Some(&w)) {
                    return self.stop(&format!(
                        "two branches of this `parallel` are named `{w}`: what comes `after {w}` would not know which"
                    ));
                }
                self.bump();
                Some(w)
            }
            _ => None,
        };
        let after = if self.eat_kw("after") {
            self.branch_after(above, &name)?
        } else {
            After::Start
        };
        let cond = match self.eat_kw("if") {
            true => Some(self.head(Self::expr_src)?),
            false => None,
        };
        if self.is_kw("after") {
            return self.stop("what a branch comes after is said before its `if`: `and report after news, prices if long { ... }`");
        }
        Ok(Branch {
            name,
            after,
            cond,
            steps: vec![],
            line,
            def: self.fingerprint(start),
            sees: vec![],
            maybe: false,
        })
    }

    /// `a, b`, or `2 of a, b, c`.
    fn branch_after(&mut self, above: &[Branch], own: &Option<String>) -> PResult<After> {
        // A count is a number, a name or a value in brackets, and `of`.
        let counted = match (self.peek(), self.peek_n(1)) {
            (Tok::Int(_) | Tok::Sym("("), _) => true,
            (Tok::Ident(_), Tok::Ident(k)) => k == "of",
            _ => false,
        };
        let count = match counted {
            true => {
                let (n, src) = self.head(Self::expr_src)?;
                if !self.is_kw("of") {
                    return self.stop(&format!(
                        "after how many, and of which: `after {src} of a, b, c`"
                    ));
                }
                self.bump();
                Some((n, src))
            }
            false => None,
        };
        let mut of: Vec<usize> = vec![];
        loop {
            let Tok::Ident(w) = self.peek().clone() else {
                return self.stop("`after` is followed by the names of the branches it waits for: `parallel news { ... } and report after news { ... }`");
            };
            let Some(i) = above
                .iter()
                .position(|b| b.name.as_deref() == Some(w.as_str()))
            else {
                let names: Vec<&str> = above.iter().filter_map(|b| b.name.as_deref()).collect();
                let there = match names.as_slice() {
                    [] => "none of them has a name yet: `parallel news { ... } and report after news { ... }`".to_string(),
                    l => format!("they are `{}`", l.join("`, `")),
                };
                let what = match own.as_deref() == Some(w.as_str()) {
                    true => "a branch does not wait for itself".to_string(),
                    false => format!("no branch above this one is named `{w}`"),
                };
                return self.stop(&format!(
                    "{what}: a branch comes after branches written before it, and {there}"
                ));
            };
            if of.contains(&i) {
                return self.stop(&format!("`{w}` is named twice after this `after`"));
            }
            of.push(i);
            self.bump();
            if !self.eat_sym(",") {
                break;
            }
        }
        let Some((n, src)) = count else {
            return Ok(After::All(of));
        };
        if let Expr::Lit(v) = &n {
            let many = v.as_i64().unwrap_or(0);
            if many < 1 || many > of.len() as i64 {
                return Err(format!(
                    "line {}: `after {src} of` {} branch(es): it is a count of them, from 1 to {}",
                    self.line(),
                    of.len(),
                    of.len()
                ));
            }
        }
        Ok(After::Some { of, n, src })
    }

    /// The branches of a `parallel`, whose first is read next, and whether
    /// one of them has a head: a name, an `after`, an `if`.
    pub(super) fn branches(&mut self, n: &mut usize, line: usize) -> PResult<(Vec<Branch>, bool)> {
        let mut list: Vec<Branch> = vec![];
        loop {
            let mut one = self.branch_head(&list)?;
            one.steps = self.block(n)?;
            if one.steps.is_empty() && (!list.is_empty() || self.is_kw("and")) {
                return Err(format!(
                    "line {line}: a branch of this `parallel` has no step: leave it out"
                ));
            }
            list.push(one);
            if self.is_kw("or") && self.a_branch_follows() {
                return self.stop("the branches of a `parallel` are all waited for, and `and` stands between them; the first to end is `race { ... } or { ... }`");
            }
            if !(self.is_kw("and") && self.a_branch_follows()) {
                break;
            }
            self.bump();
        }
        let plain =
            |b: &Branch| b.name.is_none() && b.cond.is_none() && matches!(b.after, After::Start);
        let headed = !list.iter().all(plain);
        Ok((list, headed))
    }

    /// The step these branches are: a plain block of them where nothing sets
    /// one apart from the others, as it always was.
    pub(super) fn branched(&mut self, list: Vec<Branch>, line: usize, start: usize) -> Step {
        Step::Branches(Branches {
            list: settled(list),
            line,
            seq: self.next_block(),
            def: self.fingerprint(start),
        })
    }

    /// Steps played side by side, one of which leaves the workflow: they are
    /// branches, for the others have to be told.
    pub(super) fn side_by_side(&mut self, list: Vec<Step>, line: usize, start: usize) -> Step {
        if !leaves(&list) {
            return Step::Parallel(list, line);
        }
        let list = list
            .into_iter()
            .map(|s| Branch {
                name: None,
                after: After::Start,
                cond: None,
                line: s.line(),
                def: 0,
                steps: match s {
                    Step::Seq(own) => own,
                    one => vec![one],
                },
                sees: vec![],
                maybe: false,
            })
            .collect();
        self.branched(list, line, start)
    }

    /// `once 2 as early { ... }`, after a loop: steps that begin as soon as so
    /// many of its items have come in, while the others go on.
    pub(super) fn once(&mut self, lp: Step, n: &mut usize, start: usize) -> PResult<Step> {
        if !self.is_kw("once") || matches!(self.peek_n(1), Tok::Sym("=" | "{")) {
            if self.is_kw("once") && matches!(self.peek_n(1), Tok::Sym("{")) {
                return self
                    .stop("`once` says how many items have come in: `once 2 as early { ... }`");
            }
            return Ok(lp);
        }
        let line = self.line();
        let mut lp = lp;
        let Step::For(f) = &mut lp else {
            return self.stop("`once` follows a loop over a list; the items of a queue are taken by this run, one after the other");
        };
        if f.parallel.is_none() {
            return self.stop("`once` follows a loop whose items are played side by side: `for r in reviewers parallel 5 { ... } once 2 as early { ... }`");
        }
        if f.first.is_some() {
            return self.stop("a loop with `first` ends when so many have come in, and the others are stopped; with `once` they go on. It has one or the other");
        }
        self.bump();
        let head = self.pos;
        let (many, src) = self.head(Self::expr_src)?;
        if matches!(&many, Expr::Lit(v) if v.as_i64().is_none_or(|n| n < 1)) {
            return Err(format!(
                "line {line}: `once {src}` is a count of items, 1 or more"
            ));
        }
        let name = match self.eat_kw("as") {
            true => Some(self.binder("what the first of them yielded")?),
            false => None,
        };
        let mut read = vec![];
        crate::expr::reads(&many, &mut vec![], &mut read);
        let when = name.as_ref().is_some_and(|n| read.contains(n));
        if let (Some(name), None) = (&name, &f.bind) {
            return Err(format!(
                "line {line}: `once {src} as {name}` is what the first items yielded: name what the whole loop yields, `all = for {} in ... parallel ...`",
                f.var
            ));
        }
        f.counted = true;
        let line_of = f.line;
        let def = self.fingerprint(head);
        let steps = self.block(n)?;
        if steps.is_empty() {
            return Err(format!("line {line}: this `once` has no step"));
        }
        let branch = |steps, after, line| Branch {
            name: None,
            after,
            cond: None,
            steps,
            line,
            def,
            sees: vec![],
            maybe: false,
        };
        let list = vec![
            branch(vec![lp], After::Start, line_of),
            branch(
                steps,
                After::Items {
                    n: many,
                    src,
                    name,
                    when,
                },
                line,
            ),
        ];
        Ok(self.branched(list, line_of, start))
    }

    /// `and each signal claim where claim.case == id`, after the list a loop
    /// goes through: each of them is one more item.
    pub(super) fn more_items(&mut self, var: &str, n: &mut usize) -> PResult<Option<More>> {
        let word = |k: usize, w: &str| matches!(self.peek_n(k), Tok::Ident(x) if x == w);
        if !self.is_kw("and") {
            return Ok(None);
        }
        if !(word(1, "each") && word(2, "signal")) {
            if word(1, "signal") {
                return self.stop(&format!(
                    "more items come by a signal, each of them one: `for {var} in ... and each signal more parallel 5 {{ ... }}`"
                ));
            }
            return Ok(None);
        }
        let (line, start) = (self.line(), self.pos);
        for _ in 0..3 {
            self.bump();
        }
        let signal = self.ident()?;
        let (cond, cond_src) = match self.eat_kw("where") {
            true => {
                let (e, src) = self.head(Self::expr_src)?;
                (Some(e), src)
            }
            false => (None, String::new()),
        };
        Ok(Some(More {
            signal,
            cond,
            cond_src,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }
}

/// Which branches each one reads, and which may come to be left out.
fn settled(mut list: Vec<Branch>) -> Vec<Branch> {
    for i in 0..list.len() {
        let maybe = |l: &[Branch], j: usize| l[j].maybe;
        // (branch, sure)
        let mut sees: Vec<(usize, bool)> = vec![];
        let mut add = |j: usize, sure: bool| match sees.iter_mut().find(|(k, _)| *k == j) {
            Some((_, s)) => *s |= sure,
            None => sees.push((j, sure)),
        };
        let reached = match &list[i].after {
            After::Start => true,
            After::All(of) => {
                for j in of {
                    add(*j, !maybe(&list, *j));
                    for (k, sure) in &list[*j].sees {
                        add(*k, *sure);
                    }
                }
                true
            }
            After::Some { of, n, .. } => {
                for j in of {
                    add(*j, false);
                    for (k, _) in &list[*j].sees {
                        add(*k, false);
                    }
                }
                let there = of.iter().filter(|j| !maybe(&list, **j)).count() as i64;
                matches!(n, Expr::Lit(v) if v.as_i64().is_some_and(|n| n <= there))
            }
            After::Items { .. } => false,
        };
        sees.sort_unstable();
        list[i].maybe = !reached || list[i].cond.is_some();
        list[i].sees = sees;
    }
    list
}
