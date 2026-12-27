//! Which expression an error of the types is about, so that it is shown
//! there. An expression keeps no place of its own: it is known by its words
//! in the order they are written, and found again by them in the source.

use crate::ast::{Arg, Block, Expr, Pattern, StructItem};
use crate::lexer::Tok;
use serde_json::Value;
use std::cell::RefCell;

#[derive(Clone, Debug, PartialEq)]
enum Word {
    Name(String),
    Number(String),
    /// A text, whatever it holds.
    Text,
}

struct Said {
    line: usize,
    message: String,
    words: Vec<Word>,
    /// It is a record written with no type: `{ name: "x" }`.
    braces: bool,
    /// Its first word is that of the field it is given to, which is no part
    /// of it: `age` of `{ age: "9" }`.
    of_field: bool,
    /// A program of another language in a text, and the bytes of it that the
    /// error is about.
    within: Option<(String, usize, usize)>,
    /// It is the default of this field, in the type that stands on the line.
    default_of: Option<String>,
}

thread_local! {
    static SAID: RefCell<Vec<Said>> = const { RefCell::new(vec![]) };
}

/// Every place known so far is of a program read before.
pub(crate) fn begin() {
    SAID.with(|s| s.borrow_mut().clear());
}

/// The error `line N: message` came up in `e`: the innermost says so first.
pub(crate) fn note(error: &str, e: &Expr) {
    note_given(error, e, None);
}

/// The same, of what a field of a record is given.
pub(crate) fn note_given(error: &str, e: &Expr, field: Option<&str>) {
    let Some((line, message)) = parts(error) else {
        return;
    };
    SAID.with(|s| {
        let mut s = s.borrow_mut();
        if s.iter().any(|x| x.line == line && x.message == message) {
            return;
        }
        let mut words: Vec<Word> = field.map(last).into_iter().collect();
        let known = put(e, &mut words).is_some() && words.len() > field.iter().len();
        if !known {
            words.clear();
        }
        s.push(Said {
            line,
            message: message.to_string(),
            words,
            braces: field.is_none() && matches!(e, Expr::Struct(name, _) if name.is_empty()),
            of_field: field.is_some() && known,
            within: None,
            default_of: None,
        });
    });
}

/// The error `line N: message` is about the default a type gives a field.
pub(crate) fn note_default(error: &str, field: &str) {
    let Some((line, message)) = parts(error) else {
        return;
    };
    SAID.with(|s| {
        s.borrow_mut().push(Said {
            line,
            message: message.to_string(),
            words: vec![],
            braces: false,
            of_field: false,
            within: None,
            default_of: Some(field.to_string()),
        });
    });
}

/// Where the default of a field stands, in these words of the type it is of.
fn default_in(toks: &[crate::lexer::Token], field: &str) -> Option<(usize, usize)> {
    let is =
        |i: usize, s: &str| matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Sym(x)) if *x == s);
    let mut depth = 0i64;
    let mut of = false;
    let mut from = None;
    let mut end = 0;
    for (i, t) in toks.iter().enumerate() {
        let next = depth == 1 && matches!(t.tok, Tok::Ident(_)) && is(i + 1, ":");
        match &t.tok {
            Tok::Sym("{" | "[" | "(") => depth += 1,
            Tok::Sym("}" | "]" | ")") => depth -= 1,
            _ => {}
        }
        if depth == 0 && end > 0 || next || depth == 1 && t.tok == Tok::Sym(",") {
            if from.is_some() {
                break;
            }
            of = next && t.tok == Tok::Ident(field.into());
        } else if of && depth == 1 && from.is_none() && t.tok == Tok::Sym("=") {
            from = Some(toks.get(i + 1)?.start);
        }
        end = t.end;
    }
    from.map(|a| (a, end))
}

/// The error `line N: message` is about a word of a program written in a text.
pub(crate) fn note_in(error: &str, program: &str, place: usize) {
    let Some((line, message)) = parts(error) else {
        return;
    };
    let rest = program.get(place..).unwrap_or_default();
    let part = |c: char| c.is_alphanumeric() || "_$@".contains(c);
    let word = rest.find(|c| !part(c)).unwrap_or(rest.len());
    // A sign is one letter, and past the end stands what closes the text.
    let one = rest.chars().next().map_or(1, char::len_utf8);
    SAID.with(|s| {
        s.borrow_mut().push(Said {
            line,
            message: message.to_string(),
            words: vec![],
            braces: false,
            of_field: false,
            within: Some((program.to_string(), place, place + word.max(one))),
            default_of: None,
        });
    });
}

fn parts(error: &str) -> Option<(usize, &str)> {
    let (line, message) = error.strip_prefix("line ")?.split_once(": ")?;
    Some((line.parse::<usize>().ok()? % crate::FILE_SPAN, message))
}

/// The bytes of `all` the error is about, said of `line` of it.
pub(crate) fn stretch(all: &str, line: usize, message: &str) -> Option<(usize, usize)> {
    let (words, braces, of_field, within, default_of) = SAID.with(|s| {
        let s = s.borrow();
        let one = s.iter().find(|x| x.line == line && x.message == message)?;
        Some((
            one.words.clone(),
            one.braces,
            one.of_field,
            one.within.clone(),
            one.default_of.clone(),
        ))
    })?;
    let begins = |line: usize| match line {
        0 | 1 => Some(0),
        n => Some(all.match_indices('\n').nth(n - 2)?.0 + 1),
    };
    if let Some((program, a, b)) = within {
        return word_of(all, begins(line)?, &program, a, b);
    }
    if let Some(field) = default_of {
        let from = begins(line)?;
        let toks = crate::lexer::lex(&all[from..]).ok()?;
        return default_in(&toks, &field).map(|(a, b)| (from + a, from + b));
    }
    if words.is_empty() {
        return None;
    }
    let from = begins(line)?;
    // A text left open further down does not hide what stands before it.
    let toks = crate::lexer::lex(&all[from..]).ok()?;
    let mut read: Vec<(Word, usize, usize)> = vec![];
    // The texts it opens: an expression may stand within one (`"{a.b}"`).
    let mut texts = vec![];
    // What is said of a test may be of any line of it, or of the lines under
    // one of its runs.
    let of_test = message.starts_with("test \"");
    let whole = of_test
        && toks
            .first()
            .is_some_and(|t| t.tok == Tok::Ident("test".into()));
    let mut depth = 0i64;
    for (i, t) in toks.iter().enumerate() {
        let word = match &t.tok {
            // `shapes::Order`: its last name says which it is.
            Tok::Ident(_) if matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Sym("::"))) => {
                continue
            }
            Tok::Ident(n) => Word::Name(n.clone()),
            Tok::Int(n) => Word::Number(n.to_string()),
            Tok::Dec(n) | Tok::Dur(n) => Word::Number(n.clone()),
            Tok::Str(_) => {
                texts.push((from + t.start, from + t.end));
                Word::Text
            }
            Tok::Sym("{") => {
                depth += 1;
                continue;
            }
            Tok::Sym("}") => {
                depth -= 1;
                // Past the end of what the line opens, or stands in.
                let next = toks.get(i + 1).map_or(0, |n| n.line);
                let over = match of_test {
                    true => whole,
                    false => next != t.line,
                };
                if depth < 0 || depth == 0 && over {
                    break;
                }
                continue;
            }
            _ => continue,
        };
        read.push((word, from + t.start, from + t.end));
    }
    // One text says no more than that it is a text: it is the one that holds
    // a name the message quotes.
    if let [Word::Text] = words[..] {
        let mut named = message.split('`').skip(1).step_by(2);
        let holds = named.find_map(|q| texts.iter().find(|(a, b)| all[*a..*b].contains(q)));
        if let Some(at) = holds {
            return Some(*at);
        }
    }
    // It ends where what it opened is closed.
    let closed = |(a, b): (usize, usize)| {
        let of = |t: &crate::lexer::Token| match &t.tok {
            Tok::Sym("{" | "[" | "(") => 1,
            Tok::Sym("}" | "]" | ")") => -1,
            _ => 0,
        };
        let within = toks.iter().filter(|t| from + t.start >= a);
        let mut open = 0i64;
        let mut end = b;
        for t in within {
            let by = of(t);
            if from + t.start >= b {
                let closes = open > 0 && (by < 0 || t.tok == Tok::Sym(","));
                if !closes {
                    break;
                }
                if by < 0 {
                    end = from + t.end;
                }
            }
            open += by;
        }
        (a, end)
    };
    if braces {
        // It goes from brace to brace, and holds these words and no other.
        let depth = |open: &mut i64, t: &Tok| {
            match t {
                Tok::Sym("{") => *open += 1,
                Tok::Sym("}") => *open -= 1,
                _ => {}
            }
            *open == 0
        };
        let opens = toks.iter().enumerate();
        return opens
            .filter(|(_, t)| t.tok == Tok::Sym("{"))
            .find_map(|(i, t)| {
                let mut open = 0;
                let end = toks[i..].iter().find(|t| depth(&mut open, &t.tok))?;
                let (a, b) = (from + t.start, from + end.end);
                let mut held = read.iter().filter(|(_, x, y)| *x >= a && *y <= b);
                let same = words
                    .iter()
                    .all(|w| held.next().is_some_and(|(h, ..)| h == w));
                (same && held.next().is_none()).then_some((a, b))
            });
    }
    if of_field {
        let same = |w: &&[(Word, usize, usize)]| w.iter().zip(&words).all(|((a, ..), b)| a == b);
        let mut here = read.windows(words.len()).filter(same);
        let at = here.find(|w| all[w[0].2..].trim_start().starts_with(':'))?;
        return Some(closed((at[1].1, at[words.len() - 1].2)));
    }
    found(all, &read, &words).map(closed).or_else(|| {
        let within = |(a, b): (usize, usize)| held_in(&all[a..b]).map(move |(i, j)| (a + i, a + j));
        texts.into_iter().flat_map(within).find_map(|(a, b)| {
            let toks = crate::lexer::lex(&all[a..b]).ok()?;
            let read: Vec<_> = (toks.iter())
                .filter_map(|t| {
                    let word = match &t.tok {
                        Tok::Ident(n) => Word::Name(n.clone()),
                        Tok::Int(n) => Word::Number(n.to_string()),
                        Tok::Dec(n) | Tok::Dur(n) => Word::Number(n.clone()),
                        Tok::Str(_) => Word::Text,
                        _ => return None,
                    };
                    Some((word, a + t.start, a + t.end))
                })
                .collect();
            found(all, &read, &words)
        })
    })
}

/// Where a word of a program stands that is written in a text after `from`.
/// A text of several lines stands further in than what it says.
fn word_of(all: &str, from: usize, program: &str, a: usize, b: usize) -> Option<(usize, usize)> {
    let top = program.get(..a)?.rfind('\n').map_or(0, |i| i + 1);
    let its = |line: &str| line.len() - line.trim_start().len();
    let first = program.lines().next()?.trim();
    let mut at = from;
    loop {
        at += all[at..].find(first)?;
        // The lines of the source, from there, and those of the program.
        let source = all[at..].split_inclusive('\n');
        let mut read = program[..a].split_inclusive('\n').zip(source.clone());
        let same = read.all(|(p, s)| p.ends_with('\n') <= (p.trim() == s.trim()));
        if same {
            let down = program[..a].matches('\n').count();
            let over: usize = source.clone().take(down).map(str::len).sum();
            let line = source.clone().nth(down).unwrap_or_default();
            let of = program[top..].lines().next().unwrap_or_default();
            // The first line was found where its first word is.
            let begun = match down {
                0 => 0,
                _ => its(line),
            };
            let place = at + over + begun + (a - top).checked_sub(its(of))?;
            let end = place + (b - a);
            return all
                .is_char_boundary(place)
                .then_some((place, end.min(all.len())));
        }
        at += first.chars().next().map_or(1, char::len_utf8);
        if at > all.len() || first.is_empty() {
            return None;
        }
    }
}

/// Where these words stand one after the other. In `Pair { x: x }` the value
/// is meant, not the name of the field that takes it.
fn found(all: &str, read: &[(Word, usize, usize)], words: &[Word]) -> Option<(usize, usize)> {
    let names_a_field = |w: &[(Word, usize, usize)]| {
        let after = all[w[0].2..].trim_start();
        after.starts_with(':') && !after.starts_with("::")
    };
    let same = |w: &&[(Word, usize, usize)]| w.iter().zip(words).all(|((a, ..), b)| a == b);
    let mut here = read.windows(words.len()).filter(same);
    let at = here.find(|w| !names_a_field(w))?;
    Some((at[0].1, at[words.len() - 1].2))
}

/// What stands between the braces of a text, each by its bytes.
fn held_in(text: &str) -> impl Iterator<Item = (usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut from, mut escaped) = (0, 0, false);
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => {
                depth += 1;
                if depth == 1 {
                    from = i + 1;
                }
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    out.push((from, i));
                }
            }
            _ => {}
        }
    }
    out.into_iter()
}

fn last(name: &str) -> Word {
    Word::Name(name.rsplit("::").next().unwrap_or(name).to_string())
}

/// The words of an expression as they are written. None where the parser
/// made it of something else.
fn put(e: &Expr, out: &mut Vec<Word>) -> Option<()> {
    let block = |b: &Block, out: &mut Vec<Word>| {
        for (name, e) in &b.lets {
            out.push(Word::Name("let".into()));
            out.push(last(name));
            put(e, out)?;
        }
        put(&b.value, out)
    };
    match e {
        Expr::Lit(Value::String(_)) | Expr::Str(_) => out.push(Word::Text),
        Expr::Lit(Value::Number(n)) => {
            out.push(Word::Number(n.to_string().trim_start_matches('-').into()))
        }
        Expr::Lit(Value::Bool(b)) => out.push(Word::Name(b.to_string())),
        Expr::Lit(Value::Null) => out.push(Word::Name("none".into())),
        Expr::Lit(_) => return None,
        Expr::Var(n) if n == crate::parser::MAYBE => {}
        Expr::Var(n) => out.push(last(n)),
        Expr::Field(of, name) => {
            put(of, out)?;
            match name.bytes().all(|b| b.is_ascii_digit()) {
                true => out.push(Word::Number(name.clone())),
                false => out.push(last(name)),
            }
        }
        Expr::Call(of, name, args) => {
            put(of, out)?;
            out.push(last(name));
            for a in args {
                match a {
                    Arg::Expr(e) => put(e, out)?,
                    Arg::Lambda(name, e) => lambda(name, e, out)?,
                }
            }
        }
        Expr::Not(x) | Expr::Neg(x) => put(x, out)?,
        Expr::Binary(l, _, r) => {
            put(l, out)?;
            put(r, out)?;
        }
        Expr::Struct(name, items) => {
            if !name.is_empty() {
                out.push(last(name));
            }
            for it in items {
                match it {
                    StructItem::Spread(e) => put(e, out)?,
                    StructItem::Field(name, e) => {
                        out.push(last(name));
                        put(e, out)?;
                    }
                }
            }
        }
        Expr::List(all) | Expr::Tuple(all) => all.iter().try_for_each(|x| put(x, out))?,
        Expr::Rule(name, all) => {
            out.push(last(name));
            all.iter().try_for_each(|x| put(x, out))?;
        }
        Expr::If(cond, yes, no) => {
            out.push(Word::Name("if".into()));
            put(cond, out)?;
            block(yes, out)?;
            out.push(Word::Name("else".into()));
            block(no, out)?;
        }
        // `lead?.company`.
        Expr::Match(of, arms, _) => match &arms[..] {
            [_, there] if there.pats == [Pattern::Bind(crate::parser::MAYBE.into())] => {
                put(of, out)?;
                put(&there.body.value, out)?;
            }
            _ => return None,
        },
        Expr::Check(..) | Expr::Agent(_) => return None,
    }
    Some(())
}

/// `x => ...`, and `(lead, score) => ...`, which is read as a `match`.
fn lambda(name: &str, e: &Expr, out: &mut Vec<Word>) -> Option<()> {
    if let Expr::Match(of, arms, None) = e {
        if let (Expr::Var(n), [arm]) = (of.as_ref(), &arms[..]) {
            if let ([Pattern::Tuple(parts)], true) = (&arm.pats[..], n == name) {
                for p in parts {
                    match p {
                        Pattern::Bind(n) => out.push(last(n)),
                        Pattern::Wild => out.push(Word::Name("_".into())),
                        _ => return None,
                    }
                }
                return put(&arm.body.value, out);
            }
        }
    }
    out.push(last(name));
    put(e, out)
}

#[cfg(test)]
mod tests {
    /// The program's one error, shown: its line, and what is marked there.
    fn marked(src: &str) -> (usize, String) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("leash-about-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.leash");
        std::fs::write(&path, src).unwrap();
        let report = crate::analyze::analyze(&path.to_string_lossy());
        let d = &report.diagnostics[0];
        let row = src.lines().nth(d.line - 1).unwrap();
        let chars: Vec<char> = row.chars().collect();
        let part = chars[d.column - 1..d.end_column - 1].iter().collect();
        std::fs::remove_dir_all(&dir).unwrap();
        (d.line, part)
    }

    #[test]
    fn the_mark_is_on_what_is_wrong_and_not_on_the_same_word_before_it() {
        let two = "type C { t: Text, cells: List<Text> }\nfn f(cs: List<C>) -> Int {\n  let a = cs.map(c => c.t.len).max ?? 0\n  let b = cs.first?.cells.len ?? 0\n  a + b\n}\nmain() -> Int { return f([]) }\n";
        assert_eq!(marked(two), (4, ".len".to_string()));
        let one = "main(a: Text = \"x\", b: Text? = none) -> Bool {\n  return a == \"x\" && (b == \"y\")\n}\n";
        assert_eq!(marked(one).0, 2);
        let split = "main(a: Text = \"x\", b: Text? = none) -> Bool {\n  return a == \"x\"\n    && b == \"y\"\n}\n";
        assert_eq!(marked(split), (3, "==".to_string()));
    }

    #[test]
    fn a_record_is_marked_to_its_end_and_a_name_where_it_is_one() {
        let short =
            "type T { a: Text, b: Int }\nmain() {\n  let t = T { a: \"x\" }\n  return t.a\n}\n";
        assert_eq!(marked(short), (3, "T { a: \"x\" }".to_string()));
        let tool = "agent w { provider: anthropic  model: \"claude-haiku-5-5\" }\nmain() {\n  agent: w\n  task draft -> n: Text {\n    // search is for later\n    goal: \"Use search\"\n    tools: [search]\n    ensure n != \"\"\n  }\n  return n\n}\n";
        assert_eq!(marked(tool), (7, "search".to_string()));
    }
}
