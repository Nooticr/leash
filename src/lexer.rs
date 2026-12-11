#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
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
const SYMS: [&str; 26] = [
    "...", "->", "=>", "==", "!=", ">=", "<=", "&&", "||", "{", "}", "(", ")", "[", "]", ",", ":",
    ".", "<", ">", "=", "!", "+", "-", "*", "|",
];

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut line = 1;
    let mut out = Vec::new();
    'outer: while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        let start_line = line;
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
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
        if c == b'"' {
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
                            _ => return Err(format!("line {line}: unknown escape in string")),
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
        return Err(format!(
            "line {line}: unexpected character {:?}",
            src[i..].chars().next().unwrap()
        ));
    }
    out.push(Token {
        tok: Tok::Eof,
        line,
        start: src.len(),
        end: src.len(),
    });
    Ok(out)
}
