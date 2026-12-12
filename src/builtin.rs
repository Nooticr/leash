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
            "Work out a sum. Give the whole expression, with numbers and + - * / % and brackets, like \"12 * 899\" or \"(3 + 4) * 2.5\". Whole numbers are exact, whatever their size. Use it for every total, never your own arithmetic.",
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
    let name = full.strip_prefix(SET)?.strip_prefix('.')?;
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    Some(match name {
        "calc" => calc(&text("expression")).map(Value::String),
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

/// A number in a sum: whole and exact for as long as it can be, a decimal
/// once a division does not come out even or a decimal was written.
#[derive(Clone, Copy)]
enum Num {
    Whole(i128),
    Dec(f64),
}

impl Num {
    fn dec(self) -> f64 {
        match self {
            Num::Whole(n) => n as f64,
            Num::Dec(d) => d,
        }
    }
}

const TOO_LARGE: &str = "the numbers are too large to work out exactly";

fn apply(a: Num, op: char, b: Num) -> Result<Num, String> {
    if let (Num::Whole(x), Num::Whole(y)) = (a, b) {
        let exact = match op {
            '+' => x.checked_add(y),
            '-' => x.checked_sub(y),
            '*' => x.checked_mul(y),
            '/' | '%' if y == 0 => return Err("division by zero".into()),
            '%' => x.checked_rem(y),
            // A division that comes out even stays whole.
            '/' if x % y == 0 => x.checked_div(y),
            '/' => return Ok(Num::Dec(x as f64 / y as f64)),
            _ => None,
        };
        // Never a rounded answer where an exact one was asked for.
        return exact.map(Num::Whole).ok_or_else(|| TOO_LARGE.to_string());
    }
    let (x, y) = (a.dec(), b.dec());
    if matches!(op, '/' | '%') && y == 0.0 {
        return Err("division by zero".into());
    }
    Ok(Num::Dec(match op {
        '+' => x + y,
        '-' => x - y,
        '*' => x * y,
        '/' => x / y,
        _ => x % y,
    }))
}

/// Arithmetic on whole numbers, exact, and on decimals, as close as a
/// machine holds them.
fn calc(src: &str) -> Result<String, String> {
    struct P {
        s: Vec<char>,
        i: usize,
    }
    impl P {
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
                    apply(Num::Whole(0), '-', self.factor(depth + 1)?)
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
                    if t.contains('.') {
                        t.parse::<f64>()
                            .ok()
                            .filter(|d| d.is_finite())
                            .map(Num::Dec)
                            .ok_or_else(|| format!("`{t}` is not a number"))
                    } else {
                        t.parse::<i128>()
                            .map(Num::Whole)
                            .map_err(|_| TOO_LARGE.to_string())
                    }
                }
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
    };
    let v = p.expr(0)?;
    p.ws();
    if let Some(c) = p.s.get(p.i) {
        return Err(format!(
            "`{c}` is not part of a sum: only numbers, + - * / % and brackets"
        ));
    }
    match v {
        Num::Whole(n) => Ok(n.to_string()),
        Num::Dec(d) if !d.is_finite() => Err(TOO_LARGE.into()),
        // A decimal that is a whole number is written as one; any other is
        // written in full, as the machine holds it, not cut to a few places.
        Num::Dec(d) if d.fract() == 0.0 && d.abs() < 9.0e15 => Ok(format!("{}", d as i64)),
        Num::Dec(d) => Ok(format!("{d}")),
    }
}
