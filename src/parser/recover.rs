//! Every syntax error of a file, not only the first.
//!
//! The parser stops at the first thing it cannot read, and says so. To find
//! what else is wrong, the item it stopped in (a step, a setting, an arm, a
//! declaration) is taken out of the tokens and the rest is read again from
//! the start, until the file reads or nothing is left of it.
//!
//! An error said twice, or one that is there only because an item was taken
//! out, is worse than one said late. So an error counts only when it is not
//! explained by what is missing: one said of a block that lost an item takes
//! the block out too, in silence.
//!
//! Where items begin is read from how the file is laid out: on a line of
//! their own, under the first item of their block. Where brackets do not match,
//! the indentation says which item is to blame, and that item is taken whole.

use super::*;
use crate::fault;

/// The most errors of one file that are said.
const MOST: usize = 50;

/// The most items taken out of one file: a text that is no program at all is
/// not read a thousand times to say so.
const TURNS: usize = 200;

/// A file read whole: what it declares, or all that is wrong in it.
pub fn parse_whole(
    src: &str,
    line_off: usize,
    resolve: Option<&Resolve<'_>>,
) -> Result<File, Vec<String>> {
    match lex(src) {
        Err(e) => Err(all(src, line_off, resolve, Some(shift(&e, line_off)))),
        Ok(lexed) => {
            let (toks, locals) = named(lexed, resolve, &Default::default());
            Parser::new(src, toks, line_off, resolve, locals)
                .file()
                .map_err(|_| all(src, line_off, resolve, None))
        }
    }
}

/// What was taken out: from where to where in the source, and the lines.
struct Hole {
    span: (usize, usize),
    line: usize,
    /// It was closed too soon: what follows it was meant to be in it.
    shut: bool,
}

fn all(
    src: &str,
    line_off: usize,
    resolve: Option<&Resolve<'_>>,
    unlexed: Option<String>,
) -> Vec<String> {
    let mut errors: Vec<String> = vec![];
    // What the lexer cannot read is blanked, and its line is known to be
    // wrong already.
    let mut text = src.to_string();
    let mut dirty: Vec<usize> = vec![];
    let lexed = match unlexed {
        None => lex(&text),
        Some(e) => {
            let mut next = Some(e);
            loop {
                let Some(e) = next.take() else {
                    break lex(&text);
                };
                let line = line_of(&e, line_off);
                if !dirty.contains(&line) {
                    fault::keep();
                    errors.push(e.clone());
                    dirty.push(line);
                }
                if errors.len() >= MOST || !blank(&mut text, &e, line) {
                    return errors;
                }
                if let Err(e) = lex(&text) {
                    next = Some(shift(&e, line_off));
                }
            }
        }
    };
    let Ok(lexed) = lexed else {
        return errors;
    };
    let (mut toks, locals) = named(lexed, resolve, &Default::default());
    let whole = std::rc::Rc::new(toks.clone());
    // What the parser says of some of the tokens, and where it stopped.
    let read = |toks: &[Token]| -> Option<(String, usize)> {
        let mut p = Parser::new(&text, toks.to_vec(), line_off, resolve, locals.clone());
        p.whole = Some(whole.clone());
        let e = p.file().err()?;
        fault::keep();
        let at = stopped_at(&p, &e, line_of(&e, line_off), toks);
        Some((e, at))
    };
    let mut holes: Vec<Hole> = vec![];
    let mut next = read(&toks);
    // Each turn takes out one token at least.
    while errors.len() < MOST && holes.len() < TURNS {
        let Some((e, at)) = next.take() else {
            break;
        };
        let line = line_of(&e, line_off);
        let layout = Layout::of(&text, &toks);
        let (from, to) = layout.item(at);
        let within = |h: &Hole| {
            toks[from].start <= h.span.0 && toks.get(to).is_none_or(|t| h.span.1 <= t.start)
        };
        let closes = matches!(toks[at].tok, Tok::Eof | Tok::Sym("}" | ")" | "]"))
            || matches!(&toks[at].tok, Tok::Ident(w) if w == "else");
        // It is about what is missing when the item it is in lost something,
        // and it is said of a line above that, or where the item ends.
        let explained = holes
            .iter()
            .any(|h| within(h) && (closes || line <= h.line || toks[at].start <= h.span.0))
            // The `start` it awaits, or the `call` it is of, may be what was
            // taken out.
            || (!holes.is_empty() && (e.contains(AWAITS_NONE) || e.contains(CALLS_NONE)));
        // Nothing begins with a text or a sign: it is what is left of a line
        // that was taken out. So is what follows a block closed too soon, and
        // the next branch of a `parallel` or a `race` whose first one was.
        let goes_on = matches!(&toks[at].tok, Tok::Ident(w) if w == "and" || w == "or");
        let rest = at == from
            && holes.iter().any(|h| {
                h.span.1 <= toks[at].start
                    && (at == 0 || toks[at - 1].start < h.span.0)
                    && (h.shut || goes_on || !matches!(toks[at].tok, Tok::Ident(_)))
            });
        // A word changed over with the `}` before it leaves the rest of its
        // line behind that bracket: `test } "a name" {`.
        let behind = at >= 2
            && toks[at - 1].tok == Tok::Sym("}")
            && toks[at - 1].line == toks[at].line
            && holes
                .iter()
                .any(|h| toks[at - 2].end <= h.span.0 && h.span.1 <= toks[at - 1].start);
        let spoiled = dirty.iter().any(|d| {
            *d == line
                || (toks[from].line <= *d
                    && toks
                        .get(to)
                        .is_none_or(|t| *d < t.line || matches!(t.tok, Tok::Eof)))
        });
        let without = |(from, to): (usize, usize)| {
            let mut left = toks.clone();
            left.drain(from..to.max(from + 1).min(toks.len() - 1).max(from));
            left
        };
        // An item that lacks its end takes the first words of the next one
        // for it, and the parser stops there. The one to blame is the one
        // without which it gets further.
        let before = (at <= from + 3 && from > 0)
            .then(|| layout.before(from))
            .flatten();
        let far = |next: &Option<(String, usize)>, left: &[Token]| {
            next.as_ref().map_or(usize::MAX, |(_, at)| left[*at].start)
        };
        let mut hole = (from, to);
        let mut left = without(hole);
        next = read(&left);
        let mut lacks = None;
        if let Some(before) = before {
            let other = without(before);
            let then = read(&other);
            if far(&then, &other) > far(&next, &left) {
                (hole, left, next) = (before, other, then);
                lacks = Some(toks[from - 1].line);
            }
        }
        if !explained && !rest && !behind && !spoiled && !errors.contains(&e) {
            errors.push(match lacks {
                Some(n) if n < line => {
                    fault::reworded(&e, &format!("{e} (line {n} seems to lack its end)"))
                }
                _ => e,
            });
        }
        if left.len() == toks.len() || left.len() <= 1 {
            break;
        }
        holes.push(Hole {
            span: (toks[hole.0].start, toks[hole.1.max(hole.0 + 1) - 1].end),
            line: toks[hole.0].line,
            shut: matches!(toks[at].tok, Tok::Sym("}")),
        });
        toks = left;
    }
    // In the order of the file, whichever was found first.
    errors.sort_by_key(|e| line_of(e, line_off));
    errors
}

/// The line an error is said of, in its file.
fn line_of(e: &str, line_off: usize) -> usize {
    e.strip_prefix("line ")
        .and_then(|r| r.split_once(':'))
        .and_then(|(n, _)| n.parse::<usize>().ok())
        .map_or(0, |n| n.saturating_sub(line_off))
}

/// Blanks what the lexer stopped on: an odd character alone, a text no quote
/// closes to the end of its line, but for the bracket that ends it.
fn blank(text: &mut String, e: &str, line: usize) -> bool {
    let span = fault::span_of(e).unwrap_or_else(|| {
        let start: usize = text
            .split_inclusive('\n')
            .take(line - 1)
            .map(str::len)
            .sum();
        (start, start)
    });
    let row_end = text[span.0.min(text.len())..]
        .find('\n')
        .map_or(text.len(), |i| span.0 + i);
    let quote = text[span.0..row_end].starts_with('"') || span.0 == span.1;
    let to = if quote {
        let row = text[span.0..row_end].trim_end();
        span.0 + row.trim_end_matches(['{', '(', '[']).len()
    } else {
        span.1.clamp(span.0, row_end)
    };
    if to <= span.0 {
        return false;
    }
    // Byte for byte, so that every place after it is still its own.
    text.replace_range(span.0..to, &" ".repeat(to - span.0));
    true
}

/// The token an error is about: where the reader said it stopped, or where
/// the parser stood, or the last one it read when that is a line further on.
fn stopped_at(p: &Parser<'_>, e: &str, line: usize, toks: &[Token]) -> usize {
    let end = toks.len() - 1;
    let holding = |b: usize| toks.iter().position(|t| b < t.end).unwrap_or(end);
    if let Some((from, _)) = fault::span_of(e) {
        let i = holding(from);
        if toks[i].line <= line {
            return i;
        }
    }
    let i = holding(p.toks[p.pos].start);
    if matches!(p.toks[p.pos].tok, Tok::Eof) {
        return end;
    }
    if toks[i].line > line && i > 0 {
        i - 1
    } else {
        i
    }
}

/// How the tokens are laid out: which bracket each is in, and which begin an
/// item of the block they are in.
struct Layout<'t> {
    toks: &'t [Token],
    /// The bracket each token is in; a closing one is where its opening one is.
    open: Vec<Option<usize>>,
    /// The token's column, when it is the first of its line.
    first: Vec<Option<usize>>,
    /// The items whose brackets do not match, from where to where.
    torn: Vec<(usize, usize)>,
}

impl<'t> Layout<'t> {
    fn of(text: &str, toks: &'t [Token]) -> Layout<'t> {
        let first: Vec<Option<usize>> = toks
            .iter()
            .map(|t| {
                let row = text[..t.start.min(text.len())]
                    .rfind('\n')
                    .map_or(0, |i| i + 1);
                let before = &text[row..t.start.min(text.len())];
                before
                    .chars()
                    .all(char::is_whitespace)
                    .then(|| before.chars().count())
            })
            .collect();
        let mut layout = Layout {
            toks,
            open: vec![None; toks.len()],
            first,
            torn: vec![],
        };
        match brackets(toks, 0, toks.len()) {
            Some(open) => layout.open = open,
            None => layout.items(0, toks.len() - 1, None),
        }
        layout
    }

    /// The items of a stretch, looked at one by one: they begin where its
    /// first one does.
    fn items(&mut self, from: usize, to: usize, inside: Option<usize>) {
        let column = self.first.get(from).copied().flatten().unwrap_or(0);
        let mut starts: Vec<usize> = (from..to)
            .filter(|i| {
                self.first[*i].is_some_and(|c| c <= column)
                    && matches!(self.toks[*i].tok, Tok::Ident(_))
            })
            .collect();
        if starts.first() != Some(&from) {
            starts.insert(0, from);
        }
        starts.push(to);
        for w in starts.windows(2) {
            self.one(w[0], w[1], inside);
        }
    }

    /// One item. If its brackets do not match, they may but for one item of
    /// its own block: when its first line opens the block, and a `}` under the
    /// line's first word closes it.
    fn one(&mut self, from: usize, to: usize, inside: Option<usize>) {
        if from >= to {
            return;
        }
        if let Some(open) = brackets(self.toks, from, to) {
            for (i, o) in (from..to).zip(open) {
                self.open[i] = o.or(inside);
            }
            return;
        }
        let head = (from..to - 1).find(|i| self.first[i + 1].is_some());
        let last = to - 1;
        if let Some(head) = head {
            let closed = self.toks[head].tok == Tok::Sym("{")
                && self.toks[last].tok == Tok::Sym("}")
                && self.first[last].is_some()
                && self.first[last] == self.first[from]
                && head + 1 < last;
            if let Some(open) = closed.then(|| brackets(self.toks, from, head)).flatten() {
                for (i, o) in (from..head).zip(open) {
                    self.open[i] = o.or(inside);
                }
                self.open[head] = inside;
                self.open[last] = inside;
                self.items(head + 1, last, Some(head));
                return;
            }
        }
        for i in from..to {
            self.open[i] = inside;
        }
        self.torn.push((from, to));
    }

    /// The item that ends where this one begins, in the same block.
    fn before(&self, from: usize) -> Option<(usize, usize)> {
        if self.open[from - 1] != self.open[from] && self.toks[from - 1].tok == Tok::Sym("{") {
            return None;
        }
        let (start, end) = self.item(from - 1);
        (end <= from && start < from).then_some((start, from))
    }

    /// The item a token is in, from where to where.
    fn item(&self, at: usize) -> (usize, usize) {
        if let Some(t) = self.torn.iter().find(|(from, _)| *from <= at) {
            return *t;
        }
        let end = self.toks.len() - 1;
        let at = at.min(end);
        let mut inside = self.open[at];
        loop {
            // The items of this block begin under its first one.
            let begin = inside.map_or(0, |k| k + 1);
            let own = match inside {
                Some(k) if self.toks[k].tok != Tok::Sym("{") => None,
                _ => self.first[begin],
            };
            if let Some(column) = own {
                let starts = |i: &usize| {
                    self.open[*i] == inside
                        && self.first[*i].is_some_and(|c| c <= column)
                        && !matches!(self.toks[*i].tok, Tok::Sym("}" | ")" | "]") | Tok::Eof)
                };
                let from = (begin..=at).rev().find(starts).unwrap_or(begin);
                let to = (at.max(from) + 1..end)
                    .find(|i| {
                        starts(i)
                            || (self.open[*i] == inside.and_then(|k| self.open[k])
                                && inside.is_some())
                    })
                    .unwrap_or(end);
                return (from, to);
            }
            match inside {
                Some(k) => inside = self.open[k],
                None => return (at, (at + 1).min(end)),
            }
        }
    }
}

/// The bracket each token of a stretch is in, when all of them match.
fn brackets(toks: &[Token], from: usize, to: usize) -> Option<Vec<Option<usize>>> {
    let mut stack: Vec<usize> = vec![];
    let mut open = Vec::with_capacity(to - from);
    for (i, t) in toks.iter().enumerate().take(to).skip(from) {
        match &t.tok {
            Tok::Sym("{" | "(" | "[") => {
                open.push(stack.last().copied());
                stack.push(i);
            }
            Tok::Sym(close @ ("}" | ")" | "]")) => {
                let k = stack.pop()?;
                let pair = matches!(
                    (&toks[k].tok, *close),
                    (Tok::Sym("{"), "}") | (Tok::Sym("("), ")") | (Tok::Sym("["), "]")
                );
                if !pair {
                    return None;
                }
                open.push(stack.last().copied());
            }
            _ => open.push(stack.last().copied()),
        }
    }
    stack.is_empty().then_some(open)
}
