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
const SYMS: [&str; 30] = [
    "...", "::", "->", "=>", "+=", "==", "!=", ">=", "<=", "&&", "||", "{", "}", "(", ")", "[",
    "]", ",", ":", ".", "<", ">", "=", "!", "+", "-", "*", "/", "%", "|",
];

/// Stand-ins for `\{` and `\}` inside a string, so the parser can tell a
/// literal brace from the start of an interpolation.
pub const OPEN: char = '\u{E000}';
pub const CLOSE: char = '\u{E001}';

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut line = 1;
    let mut out = Vec::new();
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
            // `2.50`: an amount of money in the policy, and nothing else.
            if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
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
            let tok = if i > num_end {
                Tok::Dur(src[start..i].to_string())
            } else {
                Tok::Int(
                    src[start..i]
                        .parse()
                        .map_err(|_| format!("line {line}: number too large"))?,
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
            i += 1;
            let mut s = String::new();
            loop {
                if i >= b.len() {
                    return Err(format!("line {start_line}: unterminated string"));
                }
                match b[i] {
                    b'"' => {
                        i += 1;
                        break;
                    }
                    b'\\' => {
                        match b.get(i + 1) {
                            Some(b'n') => s.push('\n'),
                            Some(b'"') => s.push('"'),
                            Some(b'\\') => s.push('\\'),
                            Some(b'{') => s.push(OPEN),
                            Some(b'}') => s.push(CLOSE),
                            _ => {
                                return Err(format!(
                                    "line {line}: unknown escape in string (use \\n, \\\", \\\\, \\{{ or \\}})"
                                ))
                            }
                        }
                        i += 2;
                    }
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
        return Err(format!("line {line}: unexpected character {c:?}"));
    }
    out.push(Token {
        tok: Tok::Eof,
        line,
        start: src.len(),
        end: src.len(),
    });
    Ok(out)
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
