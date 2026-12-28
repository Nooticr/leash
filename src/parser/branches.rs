//! Branches that say when they begin, or whether they do:
//!
//! ```text
//! parallel news { ... }
//! and prices { ... }
//! and report after news, prices { ... }
//! and alert after 1 of news, prices if urgent { ... }
//!
//! all = for r in reviewers parallel 5 { ... } once 2 as early { ... }
//!
//! parallel work { ... } and watch while work { ... stop work }
//! ```
//!
//! A branch begins after branches written above it, so none can wait for
//! itself, however far round.

use super::*;
use crate::ast::{leaves, stops_deep, After, Branch, Branches, Deep, More, StopAt, StopStep};

/// The words a branch is not named by: each says something of the branch.
const NOT_NAMES: [&str; 7] = ["after", "if", "and", "of", "once", "for", "while"];

impl Parser<'_> {
    /// Whether `parallel` or `and`, which is here, is followed by what a
    /// branch may begin with: its block, its name, `after ...` or `if ...`.
    pub(super) fn a_branch_follows(&self) -> bool {
        let word = |t: &Tok, w: &[&str]| matches!(t, Tok::Ident(k) if w.contains(&k.as_str()));
        match (self.peek_n(1), self.peek_n(2)) {
            (Tok::Sym("{"), _) => true,
            (one @ Tok::Ident(_), next) => {
                if word(one, &["after", "if", "while"]) {
                    return !matches!(next, Tok::Sym("="));
                }
                !word(one, &NOT_NAMES)
                    && (matches!(next, Tok::Sym("{")) || word(next, &["after", "if", "while"]))
            }
            _ => false,
        }
    }

    /// `news after a, b while c if long`, up to its block.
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
        let during = match self.eat_kw("while") {
            true => self.branch_names(above, &name, "while")?,
            false => vec![],
        };
        let cond = match self.eat_kw("if") {
            true => Some(self.head(Self::expr_src)?),
            false => None,
        };
        if self.is_kw("after") || self.is_kw("while") {
            return self.stop("a branch says what it comes after, then for how long it goes on, then whether it is played: `and remind after news while prices if long { ... }`");
        }
        Ok(Branch {
            name,
            after,
            during,
            cond,
            steps: vec![],
            line,
            def: self.fingerprint(start),
            sees: vec![],
            maybe: false,
            stopped: false,
            afar: false,
        })
    }

    /// `a, b`, or `2 of a, b, c`.
    fn branch_after(&mut self, above: &[Branch], own: &Option<String>) -> PResult<After> {
        if self.is_kw("each") || self.is_kw("any") && !matches!(self.peek_n(1), Tok::Sym("{" | ","))
        {
            return self.stop("a branch begins once: after all of those it names, `after news, prices`, or after so many of them, `after 1 of news, prices`. What is done as each one ends stands at the end of each");
        }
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
        let of = self.branch_names(above, own, "after")?;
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

    /// `news, prices`, after the `word` that says what they are to this one:
    /// branches written above it.
    fn branch_names(
        &mut self,
        above: &[Branch],
        own: &Option<String>,
        word: &str,
    ) -> PResult<Vec<usize>> {
        let mut of: Vec<usize> = vec![];
        loop {
            let Tok::Ident(w) = self.peek().clone() else {
                return self.stop(match word {
                    "after" => "`after` is followed by the names of the branches it waits for: `parallel news { ... } and report after news { ... }`",
                    _ => "`while` is followed by the names of the branches it goes on beside: `parallel work { ... } and watch while work { ... }`",
                });
            };
            let Some(i) = above
                .iter()
                .position(|b| b.name.as_deref() == Some(w.as_str()))
            else {
                let names: Vec<&str> = above.iter().filter_map(|b| b.name.as_deref()).collect();
                let there = match names.as_slice() {
                    [] => format!("none of them has a name yet: `parallel news {{ ... }} and report {word} news {{ ... }}`"),
                    l => format!("they are `{}`", l.join("`, `")),
                };
                let what = match own.as_deref() == Some(w.as_str()) {
                    true => "a branch does not wait for itself".to_string(),
                    false => format!("no branch above this one is named `{w}`"),
                };
                return self.stop(&format!(
                    "{what}: a branch {} branches written before it, and {there}",
                    match word {
                        "after" => "comes after",
                        _ => "goes on beside",
                    }
                ));
            };
            if of.contains(&i) {
                return self.stop(&format!("`{w}` is named twice after this `{word}`"));
            }
            of.push(i);
            self.bump();
            if !self.eat_sym(",") {
                return Ok(of);
            }
        }
    }

    /// The branches of a `parallel`, whose first is read next, and whether
    /// one of them has a head: a name, an `after`, an `if`.
    pub(super) fn branches(&mut self, n: &mut usize, line: usize) -> PResult<(Vec<Branch>, bool)> {
        let mut list: Vec<Branch> = vec![];
        loop {
            let mut one = self.branch_head(&list)?;
            // Another may stop it, or a wait in it: whether one does is seen
            // once all of them are read (`end_some_day`).
            self.racing += 1;
            let steps = self.block(n);
            self.racing -= 1;
            one.steps = steps?;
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
        let plain = |b: &Branch| b.name.is_none() && b.during.is_empty() && !b.waits();
        let headed = !list.iter().all(plain);
        Ok((list, headed))
    }

    /// The step these branches are: a plain block of them where nothing sets
    /// one apart from the others, as it always was.
    pub(super) fn branched(&mut self, mut list: Vec<Branch>, line: usize, start: usize) -> Step {
        let seq = self.next_block();
        let names: Vec<Option<String>> = list.iter().map(|b| b.name.clone()).collect();
        let mut stopped = vec![];
        for (own, b) in list.iter_mut().enumerate() {
            aim(&mut b.steps, &names, (seq, own), &mut stopped);
        }
        stopped.into_iter().for_each(|i| list[i].stopped = true);
        for b in list.iter_mut().filter(|b| !b.during.is_empty()) {
            b.stopped = true;
        }
        let mut lines: Vec<&mut Vec<Step>> = list.iter_mut().map(|b| &mut b.steps).collect();
        let deep = self.reach(&mut lines, seq, false);
        Step::Branches(Branches {
            list: settled(list),
            line,
            seq,
            def: self.fingerprint(start),
            lone: false,
            deep,
        })
    }

    /// The `stop`s in each of these lines of work, which go on side by side,
    /// that name a step, or a branch, inside another one. Whether there is
    /// any. `items`: there is one, that every item of a loop plays.
    pub(super) fn reach(&mut self, lines: &mut [&mut Vec<Step>], seq: usize, items: bool) -> bool {
        let mut any = false;
        for own in 0..lines.len() {
            for name in unknown(lines[own]) {
                let mut of = vec![];
                for (within, steps) in lines.iter_mut().enumerate() {
                    if items || within != own {
                        self.reached(steps, &name, within, &mut of);
                    }
                }
                if !of.is_empty() {
                    any = true;
                    aim_deep(lines[own], &name, &StopAt::Deep { seq, of });
                }
            }
        }
        any
    }

    /// The branches of that name among these steps, and the steps: each is
    /// then a branch of its own, with nothing beside it, and with the `undo`
    /// right after it: what was never done is not put right.
    fn reached(&mut self, steps: &mut Vec<Step>, name: &str, within: usize, of: &mut Vec<Deep>) {
        for i in 0..steps.len() {
            let Some(s) = steps.get_mut(i) else { return };
            if let Step::Branches(b) = s {
                let its = |b: &Branch| b.name.as_deref() == Some(name);
                if let Some(lane) = b.list.iter().position(its) {
                    let one = &mut b.list[lane];
                    one.afar |= !one.stopped;
                    one.stopped = true;
                    b.list = settled(std::mem::take(&mut b.list));
                    of.push(Deep {
                        within,
                        seq: b.seq,
                        lane,
                    });
                    continue;
                }
            }
            if s.stops_as() == Some(name) {
                let (seq, line) = (self.next_block(), s.line());
                let undone = steps[i + 1..].iter();
                let undone = undone.take_while(|s| matches!(s, Step::Undo(_))).count();
                // What a loop took from a queue before its first item is its.
                let from = i - usize::from(i > 0 && takes_for(&steps[i - 1], &steps[i]));
                let its: Vec<Step> = steps.drain(from..=i + undone).collect();
                let one = Branch {
                    name: Some(name.to_string()),
                    after: After::Start,
                    during: vec![],
                    cond: None,
                    steps: its,
                    line,
                    def: 0,
                    sees: vec![],
                    maybe: false,
                    stopped: true,
                    afar: true,
                };
                let lone = Step::Branches(Branches {
                    list: settled(vec![one]),
                    line,
                    seq,
                    def: 0,
                    lone: true,
                    deep: false,
                });
                steps.insert(from, lone);
                of.push(Deep {
                    within,
                    seq,
                    lane: 0,
                });
            } else if !matches!(s, Step::Undo(_)) {
                for b in s.blocks_mut() {
                    self.reached(b, name, within, of);
                }
            }
        }
    }

    /// `stop news, size`: branches of a `parallel` around the step. Which
    /// they are is known once the block has been read whole (`aim`): one may
    /// stop a branch written after it.
    #[inline(never)]
    pub(super) fn step_stop(&mut self, n: &mut usize, line: usize) -> PResult<Step> {
        let start = self.pos;
        self.bump();
        let mut names: Vec<(String, StopAt)> = vec![];
        loop {
            let w = self.ident()?;
            if names.iter().any(|(n, _)| *n == w) {
                return self.stop(&format!("`{w}` is named twice after this `stop`"));
            }
            names.push((w, StopAt::Unknown));
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(Step::Stop(StopStep {
            names,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }

    /// Steps played side by side, one of which leaves the workflow: they are
    /// branches, for the others have to be told.
    pub(super) fn side_by_side(&mut self, list: Vec<Step>, line: usize, start: usize) -> Step {
        let reaches = list.iter().enumerate().any(|(own, s)| {
            unknown(std::slice::from_ref(s)).iter().any(|name| {
                let mut all = list.iter().enumerate();
                all.any(|(i, other)| i != own && has(std::slice::from_ref(other), name))
            })
        });
        if !leaves(&list) && !reaches {
            return Step::Parallel(list, line);
        }
        let list = list
            .into_iter()
            .map(|s| Branch {
                name: None,
                after: After::Start,
                during: vec![],
                cond: None,
                line: s.line(),
                def: 0,
                steps: match s {
                    Step::Seq(own) => own,
                    one => vec![one],
                },
                sees: vec![],
                maybe: false,
                stopped: false,
                afar: false,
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
            if let Step::For(f) = &lp {
                let until = f.more.as_ref().and_then(|m| Some((m.until.as_ref()?, m)));
                if let Some((MoreUntil::Once, m)) = until {
                    return Err(format!(
                        "line {}: `and each signal {} until once` takes more items until the `once` after the loop has what it asks for, and there is none: `}} once 2 as early {{ ... }}`. Until something else holds: `until yard.closed`",
                        m.line, m.signal
                    ));
                }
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
            during: vec![],
            cond: None,
            steps,
            line,
            def,
            sees: vec![],
            maybe: false,
            stopped: false,
            afar: false,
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
        let until = match self.eat_kw("until") {
            true if self.is_kw("once") => {
                self.bump();
                Some(MoreUntil::Once)
            }
            true => {
                let (e, src) = self.head(Self::expr_src)?;
                Some(MoreUntil::Holds(e, src))
            }
            false => None,
        };
        Ok(Some(More {
            signal,
            cond,
            cond_src,
            until,
            line,
            num: next_num(n),
            def: self.fingerprint(start),
        }))
    }
}

/// Whether every wait in what goes on side by side ends some day.
pub(super) fn end_some_day(whole: &Step) -> PResult<()> {
    match whole {
        Step::Branches(b) => stopped_some_day(b),
        s => match s.waits_open() {
            Some((line, with_end)) => Err(no_end(line, &with_end)),
            None => Ok(()),
        },
    }
}

/// What is said of a wait with no end, where nothing ends it.
fn no_end(line: usize, with_end: &str) -> String {
    let what = match with_end {
        w if w.starts_with("listen") => "a `listen`",
        w if w.starts_with("wait until") => "a wait until something holds",
        _ => "a wait for a signal",
    };
    format!(
        "line {line}: {what} has an end, so that the run is never left waiting for ever: `{with_end}`. Another branch of the `parallel` may end it too, with a `stop` and the name of what it gives"
    )
}

/// A branch whose wait has no end is stopped by one that comes to its own.
fn stopped_some_day(b: &Branches) -> PResult<()> {
    fn stops(steps: &[Step], seq: usize, out: &mut Vec<usize>) {
        for s in steps {
            if let Step::Stop(x) = s {
                out.extend(x.names.iter().filter_map(|(_, to)| match to {
                    StopAt::Branch { seq: of, lane } if *of == seq => Some(*lane),
                    _ => None,
                }));
            }
            s.blocks().into_iter().for_each(|b| stops(b, seq, out));
        }
    }
    let open = |b: &Branch, ended: &[(usize, usize)]| {
        let mut all = b.steps.iter();
        all.find_map(|s| s.waits_open_but(ended))
    };
    let mut deep: Vec<(usize, usize)> = vec![];
    let mut ends: Vec<bool> = b.list.iter().map(|b| open(b, &deep).is_none()).collect();
    loop {
        let before = ends.clone();
        for (i, one) in b.list.iter().enumerate() {
            if ends[i] {
                let mut told = vec![];
                stops(&one.steps, b.seq, &mut told);
                told.into_iter().for_each(|lane| ends[lane] = true);
                deep.extend(stops_deep(&one.steps));
            }
            ends[i] |= open(one, &deep).is_none();
            ends[i] |= !one.during.is_empty() && one.during.iter().all(|j| ends[*j]);
        }
        if ends == before {
            break;
        }
    }
    let Some(i) = ends.iter().position(|e| !e) else {
        return Ok(());
    };
    let Some((line, with_end)) = open(&b.list[i], &deep) else {
        return Ok(());
    };
    let Some(name) = &b.list[i].name else {
        return Err(no_end(line, &with_end));
    };
    Err(match b.list[i].stopped {
        false => format!(
            "line {line}: a wait has an end, so that the run is never left waiting for ever: `{with_end}`, or another branch of this `parallel` ends it, with `stop {name}`, or the branch goes on for as long as others do, `{name} while ...`"
        ),
        true => format!(
            "line {line}: the branches that would end `{name}` wait themselves for what may never come: give one of these waits an end, `{with_end}`"
        ),
    })
}

/// Finds the branches that the `stop`s among these steps name, those of the
/// innermost block first: `at` is this block and the branch the steps are of.
fn aim(steps: &mut [Step], names: &[Option<String>], at: (usize, usize), stopped: &mut Vec<usize>) {
    for s in steps {
        if let Step::Stop(x) = s {
            for (name, to) in x.names.iter_mut().filter(|(_, to)| *to == StopAt::Unknown) {
                match names.iter().position(|n| n.as_ref() == Some(name)) {
                    Some(lane) if lane == at.1 => *to = StopAt::Own,
                    Some(lane) => {
                        *to = StopAt::Branch { seq: at.0, lane };
                        stopped.push(lane);
                    }
                    None => {}
                }
            }
        } else if !matches!(s, Step::Undo(_)) {
            for b in s.blocks_mut() {
                aim(b, names, at, stopped);
            }
        }
    }
}

/// The names after the `stop`s of these steps that are of no branch of a
/// block around them.
fn unknown(steps: &[Step]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for s in steps {
        if let Step::Stop(x) = s {
            let these = x.names.iter().filter(|(_, to)| *to == StopAt::Unknown);
            out.extend(these.map(|(n, _)| n.clone()));
        } else if !matches!(s, Step::Undo(_)) {
            out.extend(s.blocks().into_iter().flat_map(unknown));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn aim_deep(steps: &mut [Step], name: &str, at: &StopAt) {
    for s in steps {
        if let Step::Stop(x) = s {
            let its = x.names.iter_mut();
            let its = its.filter(|(n, to)| n == name && *to == StopAt::Unknown);
            its.for_each(|(_, to)| *to = at.clone());
        } else if !matches!(s, Step::Undo(_)) {
            for b in s.blocks_mut() {
                aim_deep(b, name, at);
            }
        }
    }
}

/// Whether a `stop` could name something among these steps so.
pub(crate) fn has(steps: &[Step], name: &str) -> bool {
    steps.iter().any(|s| match s {
        Step::Undo(_) => false,
        Step::Branches(b) if b.list.iter().any(|b| b.name.as_deref() == Some(name)) => true,
        s => s.stops_as() == Some(name) || s.blocks().into_iter().any(|b| has(b, name)),
    })
}

/// Whether the step before takes from a queue what this loop goes through.
fn takes_for(before: &Step, step: &Step) -> bool {
    match (before, step) {
        (Step::Keep(k), Step::For(f)) => {
            matches!((&k.op, &f.iter), (KeepOp::Take { bind, .. }, Expr::Var(v)) if v == bind)
        }
        _ => false,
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
        list[i].maybe = !reached || list[i].cond.is_some() || list[i].stopped;
        list[i].sees = sees;
    }
    list
}
