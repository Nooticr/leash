//! The tools the engine brings itself: `use tools { calc, word_count }`.
//!
//! A small model gets a sum wrong, cannot count the words of its own
//! sentence, and does not see that a text holds the word it was asked to
//! use. These are things a program does exactly. Each tool here is a few
//! lines of the engine, with no server behind it: nothing to reach, nothing
//! to lock, and the same answer every time. They are tools like any other
//! to a task (`tools: [calc]`), to a `call` and to the policy (`spina.calc`).

use crate::ast::{ApiTool, Endpoint, Type};
use serde_json::{json, Value};

/// The set they live in: `spina.calc`.
pub const SET: &str = "spina";

type Entry = (&'static str, &'static str, Vec<(&'static str, Type)>, Type);

/// Name, what the agent is told, what it takes, what it answers.
fn table() -> Vec<Entry> {
    let text = || Type::Text;
    vec![
        (
            "calc",
            "Work out a sum. Give the whole expression, with numbers and + - * / % and brackets, like \"12 * 899\" or \"(3 + 4) * 2.5\". A number you can read may be written by its name, like \"order.quantity * order.unit_cents\". The answer is exact, decimals included. Use it for every total, never your own arithmetic.",
            vec![("expression", text())],
            Type::Text,
        ),
        (
            "sum",
            "Add up a list of whole numbers exactly.",
            vec![("numbers", Type::List(Box::new(Type::Int)))],
            Type::Int,
        ),
        (
            "word_count",
            "Count the words of a text exactly. Use it before handing in a text that has a word limit.",
            vec![("text", text())],
            Type::Int,
        ),
        (
            "char_count",
            "Count the characters of a text exactly. Use it before handing in a text that has a length limit.",
            vec![("text", text())],
            Type::Int,
        ),
        (
            "first_words",
            "The first words of a text, exactly as many as asked: cuts a text that is too long down to its limit.",
            vec![("text", text()), ("words", Type::Int)],
            Type::Text,
        ),
        (
            "read_file",
            "Read a text file inside the program's directory. Give its path from there, like \"notes/today.md\".",
            vec![("path", text())],
            Type::Text,
        ),
        (
            "write_file",
            "Write a text file inside the program's directory, replacing what it held. Give its path from there and the whole text.",
            vec![("path", text()), ("text", text())],
            Type::Text,
        ),
        (
            "list_files",
            "List what a folder inside the program's directory holds, one name a line; a folder's name ends with /. Give \".\" for the directory itself.",
            vec![("path", text())],
            Type::List(Box::new(Type::Text)),
        ),
        (
            "find_files",
            "Find the files inside the program's directory whose path matches a pattern: * for any characters, like \"src/*.rs\" or \"*.md\".",
            vec![("pattern", text())],
            Type::List(Box::new(Type::Text)),
        ),
        (
            "grep",
            "Find the lines that hold a text, letter for letter, in a file or in every file under a folder inside the program's directory. Answers path:line: text, one a line.",
            vec![("text", text()), ("path", text())],
            Type::Text,
        ),
        (
            "file_exists",
            "Whether a file or folder exists inside the program's directory.",
            vec![("path", text())],
            Type::Bool,
        ),
        (
            "run_python",
            "Run Python code you write and read what it prints. Use it to work out anything exact: a date from a date and a number of days, a sum, a difference, a percentage, a count. The values you can read are in the dictionary `inputs`, as they are given to you. Print the results you need with print(). The code has the standard library, no network and no files of yours, and 15 seconds. If it fails you are shown the error: mend the code and run it again.",
            vec![("code", text())],
            Type::Text,
        ),
        (
            "contains",
            "Whether a text holds a word or phrase, letter for letter, capitals included. Use it to make sure a required word is in your text.",
            vec![("text", text()), ("part", text())],
            Type::Bool,
        ),
    ]
}

pub fn names() -> Vec<&'static str> {
    table().iter().map(|t| t.0).collect()
}

/// The set, holding the tools a program asked for, each under its contract.
pub fn endpoint(asked: &[String], line: usize) -> Result<Endpoint, String> {
    let mut e = Endpoint {
        name: SET.to_string(),
        builtin: true,
        line,
        ..Default::default()
    };
    for name in asked {
        let Some((_, describe, inputs, output)) = table().into_iter().find(|t| t.0 == name) else {
            return Err(format!(
                "line {line}: `{name}` is not a tool the engine brings. It brings: {}",
                names().join(", ")
            ));
        };
        if e.names.contains(name) {
            continue;
        }
        e.names.push(name.clone());
        e.contracts.push(ApiTool {
            name: name.clone(),
            describe: describe.to_string(),
            inputs: inputs
                .into_iter()
                .map(|(n, t)| (n.to_string(), t))
                .collect(),
            has_input: true,
            output: Some(output),
            line,
            ..Default::default()
        });
    }
    Ok(e)
}

/// The answer of one of these tools, or None for a tool that is not one.
/// Arguments have been held to the contract before this is reached.
pub fn call(full: &str, args: &Value) -> Option<Result<Value, String>> {
    call_reading(full, args, &Value::Null, None, true)
}

/// The same, for an agent in a task: `reads` is what the task can read, and
/// `calc` takes the names of the numbers in it (`order.quantity * 3`). A
/// model that writes the name where the number goes has said what it means.
pub fn call_reading(
    full: &str,
    args: &Value,
    reads: &Value,
    root: Option<&std::path::Path>,
    writes: bool,
) -> Option<Result<Value, String>> {
    let name = full.strip_prefix(SET)?.strip_prefix('.')?;
    if let Some(answer) = crate::files::call(name, args, root, writes) {
        return Some(answer);
    }
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    Some(match name {
        "calc" => calc(&text("expression"), reads).map(Value::String),
        "run_python" => crate::code::run_python(&text("code"), reads).map(Value::String),
        "sum" => {
            let mut total: i64 = 0;
            let mut over = false;
            for n in args["numbers"].as_array().into_iter().flatten() {
                match n.as_i64().and_then(|n| total.checked_add(n)) {
                    Some(t) => total = t,
                    None => over = true,
                }
            }
            if over {
                Err("the total is too large to hold".into())
            } else {
                Ok(json!(total))
            }
        }
        "word_count" => Ok(json!(text("text").split_whitespace().count())),
        "char_count" => Ok(json!(text("text").chars().count())),
        "first_words" => {
            let n = args["words"].as_i64().unwrap_or(0).max(0) as usize;
            let kept: Vec<&str> = args["text"]
                .as_str()
                .unwrap_or("")
                .split_whitespace()
                .take(n)
                .collect();
            Ok(json!(kept.join(" ")))
        }
        "contains" => Ok(json!(text("text").contains(&text("part")))),
        _ => return None,
    })
}

/// A number in a sum, held as a fraction of two whole numbers: every sum,
/// difference, product and division is then exact, decimals included
/// (`4.35 * 100` is 435, not 434.99999999999994).
#[derive(Clone, Copy)]
struct Num {
    n: i128,
    d: i128,
}

const TOO_LARGE: &str = "the numbers are too large to work out exactly";

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1) as i128
}

/// The fraction in lowest terms, its lower part above zero.
fn num(n: i128, d: i128) -> Option<Num> {
    if d == 0 {
        return None;
    }
    let g = gcd(n, d);
    let (n, d) = (n.checked_div(g)?, d.checked_div(g)?);
    if d < 0 {
        Some(Num {
            n: n.checked_neg()?,
            d: d.checked_neg()?,
        })
    } else {
        Some(Num { n, d })
    }
}

fn apply(a: Num, op: char, b: Num) -> Result<Num, String> {
    if matches!(op, '/' | '%') && b.n == 0 {
        return Err("division by zero".into());
    }
    let out = match op {
        '+' | '-' => {
            let right = if op == '+' {
                Some(b.n)
            } else {
                b.n.checked_neg()
            };
            right.and_then(|bn| {
                let top = a.n.checked_mul(b.d)?.checked_add(bn.checked_mul(a.d)?)?;
                num(top, a.d.checked_mul(b.d)?)
            })
        }
        '*' => {
            a.n.checked_mul(b.n)
                .and_then(|n| num(n, a.d.checked_mul(b.d)?))
        }
        '/' => {
            a.n.checked_mul(b.d)
                .and_then(|n| num(n, a.d.checked_mul(b.n)?))
        }
        // What is left once `b` has been taken out a whole number of times,
        // counted towards zero: -7 % 3 is -1.
        _ => (|| {
            let q = apply(a, '/', b).ok()?;
            let whole = num(q.n.checked_div(q.d)?, 1)?;
            apply(a, '-', apply(whole, '*', b).ok()?).ok()
        })(),
    };
    out.ok_or_else(|| TOO_LARGE.to_string())
}

/// Written out: whole when it is whole, an exact decimal when it has one,
/// and otherwise cut after twelve places, with `...` to say it goes on.
fn written(v: Num) -> String {
    if v.d == 1 {
        return v.n.to_string();
    }
    let sign = if v.n < 0 { "-" } else { "" };
    let (n, d) = (v.n.unsigned_abs(), v.d.unsigned_abs());
    let mut out = format!("{sign}{}.", n / d);
    let mut rest = n % d;
    for _ in 0..12 {
        if rest == 0 {
            return out;
        }
        // `rest` is below `d`, which is below 2^127: ten times it fits.
        rest = match rest.checked_mul(10) {
            Some(r) => r,
            None => break,
        };
        out.push(char::from(b'0' + (rest / d) as u8));
        rest %= d;
    }
    if rest != 0 {
        out.push_str("...");
    }
    out
}

/// Arithmetic that is exact: on whole numbers and on decimals alike.
fn calc(src: &str, reads: &Value) -> Result<String, String> {
    struct P<'r> {
        s: Vec<char>,
        i: usize,
        reads: &'r Value,
    }
    impl P<'_> {
        /// `order.quantity`: a number the task can read, by its name.
        fn named(&mut self) -> Result<Num, String> {
            let start = self.i;
            while self
                .s
                .get(self.i)
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
            {
                self.i += 1;
            }
            let name: String = self.s[start..self.i].iter().collect();
            let name = name.trim_end_matches('.').to_string();
            let mut at = self.reads;
            for part in name.split('.') {
                at = &at[part];
            }
            let text = match at {
                Value::Number(n) => n.to_string(),
                Value::String(t) => t.trim().to_string(),
                Value::Null => {
                    let known: Vec<String> = numbers_in(self.reads, "");
                    return Err(if known.is_empty() {
                        format!(
                            "`{name}` is not a number: write the numbers themselves, like 12 * 899"
                        )
                    } else {
                        format!(
                            "there is no number called `{name}`. The numbers you can name: {}. Or write the numbers themselves",
                            known.join(", ")
                        )
                    });
                }
                _ => return Err(format!("`{name}` is not a number")),
            };
            // Read as it would be if it had been written in the sum.
            let mut inner = P {
                s: text.chars().collect(),
                i: 0,
                reads: &Value::Null,
            };
            let ok = text
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-'));
            match (ok, inner.factor(0)) {
                (true, Ok(v)) if inner.i == inner.s.len() => Ok(v),
                _ => Err(format!("`{name}` is {text:?}, which is not a number")),
            }
        }

        fn ws(&mut self) {
            while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
                self.i += 1;
            }
        }
        fn expr(&mut self, depth: u32) -> Result<Num, String> {
            let mut v = self.term(depth)?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(&op @ ('+' | '-')) => {
                        self.i += 1;
                        v = apply(v, op, self.term(depth)?)?;
                    }
                    _ => return Ok(v),
                }
            }
        }
        fn term(&mut self, depth: u32) -> Result<Num, String> {
            let mut v = self.factor(depth)?;
            loop {
                self.ws();
                let op = match self.s.get(self.i) {
                    Some('*' | '×') => '*',
                    Some('/' | '÷') => '/',
                    Some('%') => '%',
                    // "12 x 899", as people write it: only with a space
                    // before it, so that `0x10` is not read as 0 times 10.
                    Some('x' | 'X') if self.i > 0 && self.s[self.i - 1].is_whitespace() => '*',
                    _ => return Ok(v),
                };
                self.i += 1;
                v = apply(v, op, self.factor(depth)?)?;
            }
        }
        fn factor(&mut self, depth: u32) -> Result<Num, String> {
            self.ws();
            if depth > 50 {
                return Err("too many brackets".into());
            }
            match self.s.get(self.i).copied() {
                Some('-') => {
                    self.i += 1;
                    apply(Num { n: 0, d: 1 }, '-', self.factor(depth + 1)?)
                }
                Some('+') => {
                    self.i += 1;
                    self.factor(depth + 1)
                }
                Some('(') => {
                    self.i += 1;
                    let v = self.expr(depth + 1)?;
                    self.ws();
                    if self.s.get(self.i) != Some(&')') {
                        return Err("a bracket is never closed".into());
                    }
                    self.i += 1;
                    Ok(v)
                }
                Some(c) if c.is_ascii_digit() || c == '.' => {
                    let start = self.i;
                    while self
                        .s
                        .get(self.i)
                        .is_some_and(|c| c.is_ascii_digit() || *c == '.')
                    {
                        self.i += 1;
                    }
                    let t: String = self.s[start..self.i].iter().collect();
                    let (whole, part) = t.split_once('.').unwrap_or((&t, ""));
                    if part.contains('.') || (whole.is_empty() && part.is_empty()) {
                        return Err(format!("`{t}` is not a number"));
                    }
                    // 4.35 is 435 over 100.
                    let digits = format!("{whole}{part}");
                    let top = if digits.is_empty() {
                        Some(0)
                    } else {
                        digits.parse::<i128>().ok()
                    };
                    let under = 10i128.checked_pow(part.len() as u32);
                    top.zip(under)
                        .and_then(|(n, d)| num(n, d))
                        .ok_or_else(|| TOO_LARGE.to_string())
                }
                // A name where a number goes: read from what the task can read.
                Some(c) if c.is_alphabetic() || c == '_' => self.named(),
                Some(c) => Err(format!(
                    "`{c}` is not part of a sum: only numbers, + - * / % and brackets"
                )),
                None => Err("the expression stops too early".into()),
            }
        }
    }
    if src.len() > 500 {
        return Err("the expression is too long".into());
    }
    let mut p = P {
        s: src.chars().collect(),
        i: 0,
        reads,
    };
    let v = p.expr(0)?;
    p.ws();
    if let Some(c) = p.s.get(p.i) {
        return Err(format!(
            "`{c}` is not part of a sum: only numbers, + - * / % and brackets"
        ));
    }
    Ok(written(v))
}

/// The sums that can be made of two of the numbers a task can read, each
/// written by name: what `calc` is narrowed to for a model that keeps
/// writing a sum it cannot be given.
pub fn sums(reads: &Value) -> Vec<String> {
    // Only names `calc` can read back.
    let names: Vec<String> = numbers_in(reads, "")
        .into_iter()
        .filter(|n| {
            n.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
        })
        .collect();
    if names.len() < 2 || names.len() > 6 {
        return vec![];
    }
    let mut out = vec![];
    for (i, a) in names.iter().enumerate() {
        for (j, b) in names.iter().enumerate() {
            if i == j {
                continue;
            }
            if i < j {
                out.push(format!("{a} * {b}"));
                out.push(format!("{a} + {b}"));
            }
            out.push(format!("{a} - {b}"));
            out.push(format!("{a} / {b}"));
        }
    }
    out
}

/// The names of the numbers in what a task can read: `order.quantity`.
fn numbers_in(v: &Value, under: &str) -> Vec<String> {
    let mut out = vec![];
    if let Value::Object(m) = v {
        for (k, x) in m {
            let name = if under.is_empty() {
                k.clone()
            } else {
                format!("{under}.{k}")
            };
            match x {
                Value::Number(_) => out.push(name),
                Value::Object(_) => out.extend(numbers_in(x, &name)),
                _ => {}
            }
        }
    }
    out.truncate(12);
    out
}
