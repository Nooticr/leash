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
            "Work out a sum exactly. Give the whole expression, with numbers and + - * / % and brackets, like \"12 * 899\" or \"(3 + 4) * 2.5\". Use it for every total, never your own arithmetic.",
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

/// Arithmetic on decimal numbers, exact where whole numbers stay whole.
fn calc(src: &str) -> Result<String, String> {
    struct P<'a> {
        s: &'a [u8],
        i: usize,
    }
    impl P<'_> {
        fn ws(&mut self) {
            // A thousands separator or a currency sign a model put in is not
            // part of the sum.
            while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'_') {
                self.i += 1;
            }
        }
        fn expr(&mut self, depth: u32) -> Result<f64, String> {
            let mut v = self.term(depth)?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'+') => {
                        self.i += 1;
                        v += self.term(depth)?;
                    }
                    Some(b'-') => {
                        self.i += 1;
                        v -= self.term(depth)?;
                    }
                    _ => return Ok(v),
                }
            }
        }
        fn term(&mut self, depth: u32) -> Result<f64, String> {
            let mut v = self.factor(depth)?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'*') | Some(b'x') | Some(b'X') => {
                        self.i += 1;
                        v *= self.factor(depth)?;
                    }
                    Some(b'/') => {
                        self.i += 1;
                        let d = self.factor(depth)?;
                        if d == 0.0 {
                            return Err("division by zero".into());
                        }
                        v /= d;
                    }
                    Some(b'%') => {
                        self.i += 1;
                        let d = self.factor(depth)?;
                        if d == 0.0 {
                            return Err("division by zero".into());
                        }
                        v %= d;
                    }
                    _ => return Ok(v),
                }
            }
        }
        fn factor(&mut self, depth: u32) -> Result<f64, String> {
            self.ws();
            if depth > 50 {
                return Err("too many brackets".into());
            }
            match self.s.get(self.i) {
                Some(b'-') => {
                    self.i += 1;
                    Ok(-self.factor(depth + 1)?)
                }
                Some(b'+') => {
                    self.i += 1;
                    self.factor(depth + 1)
                }
                Some(b'(') => {
                    self.i += 1;
                    let v = self.expr(depth + 1)?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b')') {
                        return Err("a bracket is never closed".into());
                    }
                    self.i += 1;
                    Ok(v)
                }
                Some(c) if c.is_ascii_digit() || *c == b'.' => {
                    let start = self.i;
                    while self
                        .s
                        .get(self.i)
                        .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
                    {
                        self.i += 1;
                    }
                    std::str::from_utf8(&self.s[start..self.i])
                        .ok()
                        .and_then(|t| t.parse::<f64>().ok())
                        .ok_or_else(|| "a number is not written right".to_string())
                }
                Some(c) => Err(format!(
                    "`{}` is not part of a sum: only numbers, + - * / % and brackets",
                    *c as char
                )),
                None => Err("the expression stops too early".into()),
            }
        }
    }
    if src.len() > 500 {
        return Err("the expression is too long".into());
    }
    let mut p = P {
        s: src.as_bytes(),
        i: 0,
    };
    let v = p.expr(0)?;
    p.ws();
    if p.i < p.s.len() {
        return Err(format!(
            "`{}` is not part of a sum: only numbers, + - * / % and brackets",
            src[p.i..].chars().next().unwrap_or(' ')
        ));
    }
    if !v.is_finite() {
        return Err("the result is too large to hold".into());
    }
    // Whole numbers are written whole; the rest to six places at most.
    if v.fract() == 0.0 && v.abs() < 9.0e15 {
        Ok(format!("{}", v as i64))
    } else {
        let t = format!("{v:.6}");
        Ok(t.trim_end_matches('0').trim_end_matches('.').to_string())
    }
}
