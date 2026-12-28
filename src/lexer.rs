use crate::fault;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    /// `2.50`: an amount, as written.
    Dec(String),
    /// `30m`, `48h`: a number with a unit.
    Dur(String),
    Str(String),
    Sym(&'static str),
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

// Longest first, so `...` and `->` win over `.` and `-`.
const SYMS: [&str; 33] = [
    "...", "::", "->", "=>", "+=", "==", "!=", ">=", "<=", "&&", "||", "??", "?.", "{", "}", "(",
    ")", "[", "]", ",", ":", ".", "<", ">", "=", "!", "+", "-", "*", "/", "%", "|", "?",
];

/// Stand-ins for `\{` and `\}` inside a string, so the parser can tell a
/// literal brace from the start of an interpolation.
pub const OPEN: char = '\u{E000}';
pub const CLOSE: char = '\u{E001}';

/// What to say of a raw text that was to hold a quote.
const ENDS: &str = "a raw text ends at its first `\"`: one that holds quotes is written between three, r\"\"\"...\"\"\"";

/// The braces of a text that are braces, and hold no value.
pub fn braces(text: &str) -> String {
    let one = |c| match c {
        OPEN => '{',
        CLOSE => '}',
        c => c,
    };
    text.chars().map(one).collect()
}

/// Where the `e23` or `e-9` that stands at `i` ends: there, when none does.
/// What a letter or a digit follows is something else.
fn past_exponent(b: &[u8], i: usize) -> usize {
    let signed = matches!(b.get(i + 1), Some(b'+' | b'-'));
    let from = i + 1 + usize::from(signed);
    let digits = (b.iter().skip(from))
        .take_while(|c| c.is_ascii_digit())
        .count();
    let end = from + digits;
    let ends = |c: &u8| !(c.is_ascii_alphanumeric() || *c == b'_' || !c.is_ascii());
    match matches!(b.get(i), Some(b'e' | b'E')) && digits > 0 && b.get(end).is_none_or(ends) {
        true => end,
        false => i,
    }
}

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    match read(src, &mut out) {
        Ok(()) => Ok(out),
        // A quote left out turns the texts below it inside out, and what is
        // then odd is far from it: the text it opened is what to look at.
        Err(odd) => Err(match left_open(src, &out) {
            Some(t) => fault::at(
                src,
                (t.start, t.start + 1),
                t.line,
                "unterminated string: no `\"` closes this text on its line (a text of several lines is written between three quotes)",
            ),
            None => odd,
        }),
    }
}

/// The first text that goes on past its line and is closed against a word:
/// what closed it was meant to open another.
fn left_open<'t>(src: &str, toks: &'t [Token]) -> Option<&'t Token> {
    toks.iter().find(|t| {
        let written = &src[t.start..t.end];
        matches!(t.tok, Tok::Str(_))
            && written.starts_with('"')
            && !written.as_bytes().starts_with(BLOCK)
            && written.contains('\n')
            && src[t.end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '{' | '_' | '\\'))
    })
}

fn read(src: &str, out: &mut Vec<Token>) -> Result<(), String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut line = 1;
    'outer: while i < b.len() {
        let c = src[i..].chars().next().unwrap();
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        if c == '/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        let start_line = line;
        // `r"\d{4}-\d{2}"`: a raw text, read as it is written: no escape,
        // no value between braces. Patterns are written this way.
        if c == 'r' && b.get(i + 1) == Some(&b'"') {
            let block = b[i + 1..].starts_with(BLOCK);
            let close: &[u8] = if block { BLOCK } else { b"\"" };
            i += 1 + close.len();
            let from = i;
            loop {
                if i >= b.len() || (!block && b[i] == b'\n') {
                    return Err(fault::at(
                        src,
                        (start, from),
                        start_line,
                        "unterminated raw text (r\"...\" ends on its own line; r\"\"\"...\"\"\" may hold several)",
                    ));
                }
                if b[i..].starts_with(close) {
                    break;
                }
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            let mut raw: String = src[from..i]
                .chars()
                .map(|ch| match ch {
                    '{' => OPEN,
                    '}' => CLOSE,
                    other => other,
                })
                .collect();
            if block {
                raw = without_margin(&crate::endings::plain(raw));
            }
            i += close.len();
            // `r"join(\"-\")"`, `r".a["b"]"`: it was meant to go on.
            let next = src[i..].chars().next().unwrap_or(' ');
            let ends = next.is_whitespace() || ")]},.?:;/".contains(next);
            let escaped = raw.ends_with('\\') && !ends;
            if !block && (escaped || next == '\\' || next.is_alphanumeric()) {
                let quote = (i - 1, i + next.len_utf8());
                return Err(fault::at(src, quote, line, ENDS));
            }
            out.push(Token {
                tok: Tok::Str(raw),
                line: start_line,
                start,
                end: i,
            });
            continue;
        }
        // Names are for people: any alphabet's letters, so `rédacteur` works.
        if c.is_alphabetic() || c == '_' {
            while let Some(ch) = src[i..].chars().next() {
                if !(ch.is_alphanumeric() || ch == '_') {
                    break;
                }
                i += ch.len_utf8();
            }
            out.push(Token {
                tok: Tok::Ident(src[start..i].to_string()),
                line,
                start,
                end: i,
            });
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            // `2.50`, `6.02e23`, `1e-9`: a number that need not be whole.
            let whole = i;
            if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            i = past_exponent(b, i);
            if i > whole {
                out.push(Token {
                    tok: Tok::Dec(src[start..i].to_string()),
                    line,
                    start,
                    end: i,
                });
                continue;
            }
            let num_end = i;
            while i < b.len() && b[i].is_ascii_alphabetic() {
                i += 1;
            }
            // `1h30m`: one duration, in more units than one.
            while crate::span::own(&src[start..i]).is_some() {
                let past = |from: usize, of: fn(&u8) -> bool| {
                    from + b[from..].iter().take_while(|c| of(c)).count()
                };
                let digits = past(i, u8::is_ascii_digit);
                let end = past(digits, u8::is_ascii_alphabetic);
                if digits == i || !crate::span::unit(&src[digits..end]) {
                    break;
                }
                i = end;
            }
            let tok = if i > num_end {
                Tok::Dur(src[start..i].to_string())
            } else {
                Tok::Int(
                    src[start..i]
                        .parse()
                        .map_err(|_| fault::at(src, (start, i), line, "number too large"))?,
                )
            };
            out.push(Token {
                tok,
                line,
                start,
                end: i,
            });
            continue;
        }
        if c == '"' {
            // Three quotes open a text of several lines, closed by three:
            // a quote alone is part of it, and the margin its lines share
            // is not.
            let block = b[i..].starts_with(BLOCK);
            i += if block { 3 } else { 1 };
            let mut s = String::new();
            loop {
                if i >= b.len() {
                    return Err(fault::at(
                        src,
                        (start, start + if block { 3 } else { 1 }),
                        start_line,
                        if block {
                            "unterminated string (opened with three quotes, it is closed with three)"
                        } else {
                            "unterminated string"
                        },
                    ));
                }
                if block && b[i..].starts_with(BLOCK) {
                    i += 3;
                    break;
                }
                match b[i] {
                    b'"' if !block => {
                        i += 1;
                        break;
                    }
                    // `\u{1F600}`: a character by its number.
                    b'\\' if b.get(i + 1) == Some(&b'u') => {
                        let (c, long) = numbered(&src[i + 2..]).map_err(|(long, m)| {
                            let m = if long == 0 && is_drive(&s) { DRIVE } else { m };
                            fault::at(src, (i, i + 2 + long), line, m)
                        })?;
                        s.push(match c {
                            '{' => OPEN,
                            '}' => CLOSE,
                            c => c,
                        });
                        i += 2 + long;
                    }
                    b'\\' => {
                        match b.get(i + 1) {
                            Some(b'n') => s.push('\n'),
                            Some(b't') => s.push('\t'),
                            Some(b'r') => s.push('\r'),
                            Some(b'"') => s.push('"'),
                            Some(b'\\') => s.push('\\'),
                            Some(b'{') => s.push(OPEN),
                            Some(b'}') => s.push(CLOSE),
                            after => {
                                let next = src[i + 1..].chars().next();
                                let long = match after {
                                    None | Some(b'\n') => 1,
                                    Some(_) => 1 + next.map_or(0, char::len_utf8),
                                };
                                let m = match is_drive(&s) {
                                    true => DRIVE,
                                    false => "unknown escape in string (use \\n, \\t, \\r, \\\", \\\\, \\{, \\} or \\u{E9}, a character by its number)",
                                };
                                return Err(fault::at(src, (i, i + long), line, m));
                            }
                        }
                        i += 2;
                    }
                    // `"{note ?? "-"}"`: what stands between the braces is
                    // a value, and a text inside it is its own.
                    b'{' if value_end(b, i).is_some() => {
                        let end = value_end(b, i).unwrap();
                        s.push_str(&crate::endings::plain(src[i..end].to_string()));
                        i = end;
                    }
                    // A line of the file ended as Windows ends it.
                    b'\r' if b.get(i + 1) == Some(&b'\n') && !crate::endings::kept() => i += 1,
                    _ => {
                        let ch = src[i..].chars().next().unwrap();
                        if ch == '\n' {
                            line += 1;
                        }
                        s.push(ch);
                        i += ch.len_utf8();
                    }
                }
            }
            if block {
                s = without_margin(&s);
            }
            out.push(Token {
                tok: Tok::Str(s),
                line: start_line,
                start,
                end: i,
            });
            continue;
        }
        for s in SYMS {
            if src[i..].starts_with(s) {
                i += s.len();
                out.push(Token {
                    tok: Tok::Sym(s),
                    line,
                    start,
                    end: i,
                });
                continue 'outer;
            }
        }
        let why = meant_by(c).map(|m| format!(": {m}")).unwrap_or_default();
        return Err(fault::at(
            src,
            (start, start + c.len_utf8()),
            line,
            &format!("unexpected character {}{why}", shown(c)),
        ));
    }
    out.push(Token {
        tok: Tok::Eof,
        line,
        start: src.len(),
        end: src.len(),
    });
    Ok(())
}

/// A character as an error shows it, between the quotes names are shown in.
fn shown(c: char) -> String {
    match c {
        '`' => "'`'".into(),
        c if c.is_control() => format!("{c:?}"),
        c => format!("`{c}`"),
    }
}

/// What a character Leash does not have is written for in other languages,
/// and what Leash writes instead.
fn meant_by(c: char) -> Option<&'static str> {
    Some(match c {
        ';' => "a step ends with its line, and nothing closes it",
        '#' => "a comment begins with `//`",
        '\'' | '`' | '\u{201C}' | '\u{201D}' | '\u{2018}' | '\u{2019}' | '\u{AB}' | '\u{BB}' => {
            "a text is written between straight double quotes, `\"...\"`"
        }
        '&' => "and is written `&&`",
        '^' => "a power is `n.pow(2)`",
        '$' => "a value is read by its name alone: `{name}` inside a text. A text with braces of its own, as a GraphQL query has, is raw: `r\"...\"`",
        _ => return None,
    })
}

/// What opens and closes a text of several lines.
pub const BLOCK: &[u8] = b"\"\"\"";

/// A text written between three quotes, as it is meant: without the line
/// the opening quotes end, without the one the closing quotes stand on, and
/// without the margin every line of it shares.
fn without_margin(s: &str) -> String {
    let mut lines: Vec<&str> = s.split('\n').collect();
    if lines.len() > 1 && lines[0].trim().is_empty() {
        lines.remove(0);
    }
    if lines.len() > 1 && lines[lines.len() - 1].trim().is_empty() {
        lines.pop();
    }
    let margin = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.len() >= margin {
                &l[margin..]
            } else {
                l.trim_start_matches([' ', '\t'])
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// From inside a text of several lines at `from`, where it ends: just
/// after its three closing quotes. None when it is still open at the end
/// of `b`.
pub fn block_close(b: &[u8], from: usize) -> Option<usize> {
    let mut k = from;
    while k < b.len() {
        if b[k..].starts_with(BLOCK) {
            return Some(k + 3);
        }
        match b[k] {
            b'\\' => k += 2,
            b'{' => match value_end(b, k) {
                Some(end) => k = end,
                None => k += 1,
            },
            _ => k += 1,
        }
    }
    None
}

/// From inside a string at `from`, where the string ends: just after its
/// closing quote, read as the lexer reads it. None when it is still open at
/// the end of `b`.
pub fn text_close(b: &[u8], from: usize) -> Option<usize> {
    let mut k = from;
    while k < b.len() {
        match b[k] {
            b'"' => return Some(k + 1),
            b'\\' => k += 2,
            b'{' => match value_end(b, k) {
                Some(end) => k = end,
                None => k += 1,
            },
            _ => k += 1,
        }
    }
    None
}

/// Whether a text begins as a path of Windows does: `C:`.
fn is_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 1 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

const DRIVE: &str = "unknown escape in string: a path of Windows is written with `/`, which Windows reads too (\"C:/Users/ana/a.csv\"), or as a raw text (r\"C:\\Users\\ana\\a.csv\")";

/// What `\u` is followed by: the character, and how long it is written. Or
/// how much of it is wrong, and why.
fn numbered(rest: &str) -> Result<(char, usize), (usize, &'static str)> {
    let within = rest.strip_prefix('{').and_then(|r| r.split_once('}'));
    let (Some((hex, _)), false) = (within, rest.starts_with("{}")) else {
        return Err((
            0,
            "`\\u` is followed by the number of a character between braces: \\u{E9} is é",
        ));
    };
    let long = hex.len() + 2;
    let digits = hex.len() <= 6 && hex.bytes().all(|c| c.is_ascii_hexdigit());
    let c = digits.then(|| u32::from_str_radix(hex, 16).ok()).flatten();
    match c.and_then(char::from_u32).filter(|c| *c != '\0') {
        // The two that stand in for braces are no character of a text.
        Some(c) if c != OPEN && c != CLOSE => Ok((c, long)),
        // A long wrong one is not underlined whole: it may hold the line's end.
        _ => Err((long.min(rest.find('\n').unwrap_or(long)), "no character has this number: \\u{E9} takes one to six digits, from 0 to 9 and from A to F")),
    }
}

/// Where the value begun by the `{` at `i` ends, just after its `}`, when
/// it holds a text of its own and stays on its line. Without a text inside
/// there is nothing to protect, and the string is read as it always was.
fn value_end(b: &[u8], i: usize) -> Option<usize> {
    let mut k = i + 1;
    let mut depth = 1usize;
    let mut texts = false;
    while k < b.len() {
        match b[k] {
            b'\n' | b'\\' => return None,
            b'/' if b.get(k + 1) == Some(&b'/') => return None,
            b'"' => {
                texts = true;
                k = text_end(b, k, false)?;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return texts.then_some(k + 1);
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// Where the text begun by the `"` at `i` ends, just after its closing
/// quote: a value inside it may hold a text again.
pub fn text_end(b: &[u8], i: usize, lines: bool) -> Option<usize> {
    let mut k = i + 1;
    let mut depth = 0usize;
    while k < b.len() {
        match b[k] {
            b'\n' if !lines => return None,
            b'\\' => {
                k += 2;
                continue;
            }
            b'"' if depth == 0 => return Some(k + 1),
            b'"' => {
                k = text_end(b, k, lines)?;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        k += 1;
    }
    None
}

/// `workflows::email::Example`: a path is one name, written with `::`.
pub fn join_paths(toks: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i].clone();
        if let Tok::Ident(first) = &t.tok {
            let mut name = first.clone();
            let mut end = t.end;
            let mut j = i + 1;
            while j + 1 < toks.len()
                && matches!(toks[j].tok, Tok::Sym("::"))
                && matches!(toks[j + 1].tok, Tok::Ident(_))
            {
                if let Tok::Ident(next) = &toks[j + 1].tok {
                    name.push_str("::");
                    name.push_str(next);
                }
                end = toks[j + 1].end;
                j += 2;
            }
            out.push(Token {
                tok: Tok::Ident(name),
                line: t.line,
                start: t.start,
                end,
            });
            i = j;
        } else {
            out.push(t);
            i += 1;
        }
    }
    out
}
