//! Reads a jq program: its words, then what they say, each name held to what
//! there is.

use crate::shared::Val;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// An expression, and whether it gives one value, always: then what follows
/// it is worked out in its place, and a function that calls itself last takes
/// no room.
#[derive(Debug, Clone)]
pub struct Node {
    pub e: E,
    pub one: bool,
}

pub type Kid = Box<Node>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// `=`, `|=`, `//=`, and an operator with `=` after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Set,
    Update,
    Alt,
    By(Op),
}

#[derive(Clone)]
pub enum E {
    /// `.`
    Same,
    /// `..`
    Down,
    Const(Val),
    /// A text with `\(...)` in it, each written as the format says.
    Text(Option<String>, Vec<Piece>),
    /// `@csv`, asked of the value.
    Format(String),
    Var(String),
    /// `term[key]`: the key is worked out on what the whole was given.
    At(Kid, Kid),
    Slice(Kid, Option<Kid>, Option<Kid>),
    Each(Kid),
    /// `.a?`, `.[0]?`, `.[]?`: the last step of a term gives nothing where the
    /// value has no such place. What is before it may still fail.
    Opt(Kid),
    Array(Option<Kid>),
    Object(Vec<(Node, Node)>),
    Neg(Kid),
    Pipe(Kid, Kid),
    Comma(Vec<Node>),
    Two(Op, Kid, Kid),
    And(Kid, Kid),
    Or(Kid, Kid),
    Alt(Kid, Kid),
    Put(Put, Kid, Kid),
    If(Kid, Kid, Option<Kid>),
    Try(Kid, Option<Kid>),
    Reduce(Box<Fold>),
    Foreach(Box<Fold>),
    As(Kid, Box<Shape>, Kid),
    Label(String, Kid),
    Break(String),
    Def(Box<Def>, Kid),
    Call(Call),
}

impl std::fmt::Debug for E {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("jq")
    }
}

#[derive(Debug, Clone)]
pub enum Piece {
    Words(String),
    Node(Node),
}

/// `reduce f as $x (init; update)`, and `foreach` with what it gives.
#[derive(Debug, Clone)]
pub struct Fold {
    pub of: Node,
    pub shape: Shape,
    pub init: Node,
    pub update: Node,
    pub gives: Option<Node>,
}

/// What a value is taken apart into.
#[derive(Debug, Clone)]
pub enum Shape {
    Var(String),
    List(Vec<Shape>),
    /// A key, the name of the whole of it, and what it is taken apart into.
    Object(Vec<(Node, Option<String>, Option<Shape>)>),
}

#[derive(Debug, Clone)]
pub struct Def {
    pub name: String,
    pub takes: Vec<Param>,
    pub body: Node,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    /// `$x`: its value, and whether the function asks for `x` too, which is
    /// the expression itself.
    Var(String, bool),
    /// `f`: the expression itself, asked anew each time.
    Way(String),
}

impl Param {
    pub fn name(&self) -> &str {
        match self {
            Param::Var(n, _) | Param::Way(n) => n,
        }
    }

    pub fn is_var(&self) -> bool {
        matches!(self, Param::Var(..))
    }

    /// Whether the expression itself is asked for by its name.
    pub fn is_way(&self) -> bool {
        matches!(self, Param::Var(_, true) | Param::Way(_))
    }
}

#[derive(Debug, Clone)]
pub struct Call {
    pub name: String,
    pub args: Vec<Node>,
    pub to: To,
}

/// Where what is called is found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum To {
    /// Among those the program defines, or was given as `f`.
    Near,
    /// In the jq that comes with the language, by its place.
    Kept(usize),
    /// In the engine.
    Engine,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// `.name`
    Field(String),
    Name(String),
    /// `$name`
    Var(String),
    /// `@name`
    Format(String),
    Num(serde_json::Number),
    Text(Vec<Bit>),
    Sign(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
enum Bit {
    Words(String),
    Inside(Vec<(Tok, usize)>, usize),
}

/// The longest first.
const SIGNS: [&str; 36] = [
    "?//", "//=", "|=", "+=", "-=", "*=", "/=", "%=", "==", "!=", "<=", ">=", "//", "..", ".", "[",
    "]", "(", ")", "{", "}", "|", ",", ":", ";", "=", "<", ">", "+", "-", "*", "/", "%", "?", "$",
    "@",
];

const WORDS: [&str; 17] = [
    "def", "if", "then", "elif", "else", "end", "as", "reduce", "foreach", "try", "catch", "label",
    "import", "include", "and", "or", "__loc__",
];

/// Why it cannot be read, and where in its text.
pub type Wrong = (usize, String);

struct Words<'a> {
    text: &'a str,
    at: usize,
}

fn begins(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

impl<'a> Words<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn name(&mut self) -> String {
        let rest = self.rest();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let name = rest[..end].to_string();
        self.at += end;
        name
    }

    /// Up to the end, or to the `)` that closes what is inside a text.
    fn all(&mut self, inside: bool) -> Result<Vec<(Tok, usize)>, Wrong> {
        let (mut out, mut open) = (vec![], 0usize);
        loop {
            let rest = self.rest();
            let Some(c) = rest.chars().next() else {
                return match inside {
                    true => Err((self.at, "a `\\(` in a text is not closed".into())),
                    false => Ok(out),
                };
            };
            let at = self.at;
            let next = rest[c.len_utf8()..].chars().next();
            if c.is_whitespace() {
                self.at += c.len_utf8();
            } else if c == '#' {
                self.at += rest.find('\n').unwrap_or(rest.len());
            } else if c == '"' {
                out.push((Tok::Text(self.words()?), at));
            } else if begins(c) {
                out.push((Tok::Name(self.name()), at));
            } else if (c == '.' || c == '$' || c == '@') && next.is_some_and(begins) {
                self.at += 1;
                let name = self.name();
                out.push((
                    match c {
                        '.' => Tok::Field(name),
                        '$' => Tok::Var(name),
                        _ => Tok::Format(name),
                    },
                    at,
                ));
            } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
                out.push((Tok::Num(self.number()?), at));
            } else {
                let Some(sign) = SIGNS.iter().find(|s| rest.starts_with(**s)) else {
                    return Err((at, format!("`{c}` says nothing in jq")));
                };
                match *sign {
                    "(" => open += 1,
                    ")" if open == 0 && inside => return Ok(out),
                    ")" => open = open.saturating_sub(1),
                    _ => {}
                }
                self.at += sign.len();
                out.push((Tok::Sign(sign), at));
            }
        }
    }

    fn number(&mut self) -> Result<serde_json::Number, Wrong> {
        let (at, rest) = (self.at, self.rest().as_bytes());
        let digits = |mut i: usize| {
            while rest.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            i
        };
        let mut end = digits(0);
        if rest.get(end) == Some(&b'.') {
            end = digits(end + 1);
        }
        if matches!(rest.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(rest.get(end + 1), Some(b'+' | b'-')));
            let after = digits(end + 1 + sign);
            if after > end + 1 + sign {
                end = after;
            }
        }
        let said = &self.text[at..at + end];
        self.at += end;
        let written = format!(
            "{}{}",
            if said.starts_with('.') { "0" } else { "" },
            said.trim_end_matches('.')
                .replace(".e", "e")
                .replace(".E", "e")
        );
        let read = serde_json::from_str::<Value>(&written).ok();
        let read = read.and_then(|v| crate::number::Num::read(&v).ok().map(|n| (v, n)));
        match read {
            Some((Value::Number(n), _)) if n.is_i64() => Ok(n),
            Some((_, n)) => Ok(n.number()),
            None => match written.parse::<i64>() {
                Ok(n) => Ok(n.into()),
                Err(_) => Err((at, format!("{said} is beyond the numbers of the language"))),
            },
        }
    }

    /// What stands between two quotes.
    fn words(&mut self) -> Result<Vec<Bit>, Wrong> {
        let from = self.at;
        self.at += 1;
        let (mut bits, mut words) = (vec![], String::new());
        let text = self.text;
        loop {
            let mut chars = text[self.at..].chars();
            let Some(c) = chars.next() else {
                return Err((from, "a text is not closed: a `\"` is missing".into()));
            };
            self.at += c.len_utf8();
            match c {
                '"' => {
                    if !words.is_empty() || bits.is_empty() {
                        bits.push(Bit::Words(words));
                    }
                    return Ok(bits);
                }
                '\\' => {
                    let Some(e) = chars.next() else { continue };
                    let at = self.at - 1;
                    self.at += e.len_utf8();
                    match e {
                        '(' => {
                            if !words.is_empty() {
                                bits.push(Bit::Words(std::mem::take(&mut words)));
                            }
                            let inside = self.all(true)?;
                            bits.push(Bit::Inside(inside, self.at));
                            self.at += 1;
                        }
                        'n' => words.push('\n'),
                        't' => words.push('\t'),
                        'r' => words.push('\r'),
                        'b' => words.push('\u{8}'),
                        'f' => words.push('\u{c}'),
                        '"' | '\\' | '/' => words.push(e),
                        'u' => words.push(self.letter(at)?),
                        _ => return Err((at, format!("`\\{e}` is no letter of a jq text"))),
                    }
                }
                c => words.push(c),
            }
        }
    }

    /// `\u00e9`, and the two halves of one that needs them.
    fn letter(&mut self, at: usize) -> Result<char, Wrong> {
        let half = |s: &mut Self| -> Option<u32> {
            let four = s.rest().get(..4)?;
            let n = u32::from_str_radix(four, 16).ok()?;
            s.at += 4;
            Some(n)
        };
        let wrong = || {
            (
                at,
                "`\\u` is followed by four digits, 0 to 9 and a to f".to_string(),
            )
        };
        let first = half(self).ok_or_else(wrong)?;
        if (0xd800..0xdc00).contains(&first) && self.rest().starts_with("\\u") {
            self.at += 2;
            let second = half(self).ok_or_else(wrong)?;
            let both = 0x10000 + ((first - 0xd800) << 10) + (second.wrapping_sub(0xdc00) & 0x3ff);
            return Ok(char::from_u32(both).unwrap_or('\u{fffd}'));
        }
        Ok(char::from_u32(first).unwrap_or('\u{fffd}'))
    }
}

/// A name that can be used where the parser stands.
#[derive(Clone, PartialEq)]
enum Known {
    Var(String),
    Label(String),
    /// A function, and how many it takes.
    Fun(String, usize),
}

pub struct Parser<'a> {
    toks: Vec<(Tok, usize)>,
    i: usize,
    end: usize,
    known: Vec<Known>,
    /// Those of the jq that comes with the language.
    kept: &'a HashMap<(String, usize), usize>,
    /// What was asked for by its name alone, up to here.
    asked: Rc<RefCell<HashSet<String>>>,
    deep: usize,
}

/// How deep the brackets of a program go at most, and how many operators
/// stand in a row.
const DEEP: usize = 500;

/// Reads a program that is given the values of these names.
pub fn read(
    text: &str,
    names: &[String],
    kept: &HashMap<(String, usize), usize>,
) -> Result<Node, Wrong> {
    let mut p = begin(text, kept)?;
    p.known = names.iter().cloned().map(Known::Var).collect();
    let node = p.pipe()?;
    match p.peek() {
        None => Ok(node),
        Some(_) => Err(p.wrong("the end, or an operator")),
    }
}

fn begin<'a>(text: &str, kept: &'a HashMap<(String, usize), usize>) -> Result<Parser<'a>, Wrong> {
    let toks = Words { text, at: 0 }.all(false)?;
    Ok(Parser {
        toks,
        i: 0,
        end: text.len(),
        known: vec![],
        kept,
        asked: Rc::default(),
        deep: 0,
    })
}

/// Functions, and where each stands by its name and how many it takes.
pub type Defs = (Vec<Def>, HashMap<(String, usize), usize>);

/// Reads a list of functions, each knowing those before it and itself.
pub fn defs(text: &str) -> Result<Defs, Wrong> {
    let (mut out, mut kept) = (vec![], HashMap::new());
    let toks = Words { text, at: 0 }.all(false)?;
    let mut i = 0;
    while i < toks.len() {
        // Its own name stands before what it says.
        if let (Some((Tok::Name(name), _)), Some(next)) = (toks.get(i + 1), toks.get(i + 2)) {
            let mut takes = usize::from(next.0 == Tok::Sign("("));
            let mut j = i + 3;
            while takes > 0 && toks.get(j).is_some_and(|t| t.0 != Tok::Sign(")")) {
                takes += usize::from(toks[j].0 == Tok::Sign(";"));
                j += 1;
            }
            kept.insert((name.clone(), takes), out.len());
        }
        let mut p = Parser {
            toks: toks.clone(),
            i,
            end: text.len(),
            known: vec![],
            kept: &kept,
            asked: Rc::default(),
            deep: 0,
        };
        let def = p.def()?;
        i = p.i;
        out.push(def);
    }
    Ok((out, kept))
}

fn node(e: E, one: bool) -> Node {
    Node { e, one }
}

fn kid(e: E, one: bool) -> Kid {
    Box::new(node(e, one))
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.0)
    }

    fn at(&self) -> usize {
        self.toks.get(self.i).map_or(self.end, |t| t.1)
    }

    fn is(&self, sign: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sign(s)) if *s == sign)
    }

    fn eat(&mut self, sign: &str) -> bool {
        let is = self.is(sign);
        self.i += usize::from(is);
        is
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(s)) if s == word)
    }

    fn word(&mut self, word: &str) -> bool {
        let is = self.is_word(word);
        self.i += usize::from(is);
        is
    }

    fn wrong(&self, wanted: &str) -> Wrong {
        let found = match self.peek() {
            None => "its end".to_string(),
            Some(Tok::Field(n)) => format!("`.{n}`"),
            Some(Tok::Name(n)) => format!("`{n}`"),
            Some(Tok::Var(n)) => format!("`${n}`"),
            Some(Tok::Format(n)) => format!("`@{n}`"),
            Some(Tok::Num(n)) => format!("`{n}`"),
            Some(Tok::Text(_)) => "a text".to_string(),
            Some(Tok::Sign(s)) => format!("`{s}`"),
        };
        (self.at(), format!("expected {wanted}, found {found}"))
    }

    fn need(&mut self, sign: &str) -> Result<(), Wrong> {
        match self.eat(sign) {
            true => Ok(()),
            false => Err(self.wrong(&format!("`{sign}`"))),
        }
    }

    fn need_word(&mut self, word: &str) -> Result<(), Wrong> {
        match self.word(word) {
            true => Ok(()),
            false => Err(self.wrong(&format!("`{word}`"))),
        }
    }

    /// Reads with names that hold only there.
    fn with<T>(
        &mut self,
        names: Vec<Known>,
        read: impl FnOnce(&mut Self) -> Result<T, Wrong>,
    ) -> Result<T, Wrong> {
        let before = self.known.len();
        self.known.extend(names);
        let out = read(self);
        self.known.truncate(before);
        out
    }

    /// Reads what stands inside something, or after it: only so deep.
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T, Wrong>) -> Result<T, Wrong> {
        self.deep += 1;
        if self.deep > DEEP {
            let why = format!("it goes more than {DEEP} deep: put a part of it in a `def`");
            return Err((self.at(), why));
        }
        let out = read(self);
        self.deep -= 1;
        out
    }

    /// One more of a row of operators.
    fn link(&self, links: &mut usize) -> Result<(), Wrong> {
        *links += 1;
        match *links > DEEP {
            true => Err((
                self.at(),
                format!("more than {DEEP} operators stand in a row: `add` sums a list"),
            )),
            false => Ok(()),
        }
    }

    fn pipe(&mut self) -> Result<Node, Wrong> {
        self.pipe_in(true)
    }

    fn pipe_in(&mut self, commas: bool) -> Result<Node, Wrong> {
        self.deeper(|p| p.pipe_of(commas))
    }

    fn pipe_of(&mut self, commas: bool) -> Result<Node, Wrong> {
        if self.is_word("def") {
            let def = self.def()?;
            let known = Known::Fun(def.name.clone(), def.takes.len());
            let then = self.with(vec![known], |p| p.pipe_in(commas))?;
            let one = then.one;
            return Ok(node(E::Def(Box::new(def), Box::new(then)), one));
        }
        if self.word("label") {
            let name = self.var()?;
            self.need("|")?;
            let then = self.with(vec![Known::Label(name.clone())], |p| p.pipe_in(commas))?;
            return Ok(node(E::Label(name, Box::new(then)), false));
        }
        let left = match commas {
            true => self.comma()?,
            false => self.bound(false)?,
        };
        if self.eat("|") {
            let right = self.pipe_in(commas)?;
            let one = left.one && right.one;
            return Ok(node(E::Pipe(Box::new(left), Box::new(right)), one));
        }
        Ok(left)
    }

    fn comma(&mut self) -> Result<Node, Wrong> {
        let first = self.bound(true)?;
        if !self.is(",") {
            return Ok(first);
        }
        let mut all = vec![first];
        while self.eat(",") {
            all.push(self.bound(true)?);
        }
        Ok(node(E::Comma(all), false))
    }

    /// `1 + 2 as $x | …`: the whole of `1 + 2` has the name, as jq reads it
    /// since 1.8.
    fn bound(&mut self, commas: bool) -> Result<Node, Wrong> {
        let from = self.alt()?;
        if !self.word("as") {
            return Ok(from);
        }
        // What is named holds for all that follows it.
        let (shape, names) = self.shape()?;
        self.need("|")?;
        let then = self.with(names, |p| p.pipe_in(commas))?;
        let one = from.one && then.one;
        Ok(node(
            E::As(Box::new(from), Box::new(shape), Box::new(then)),
            one,
        ))
    }

    fn alt(&mut self) -> Result<Node, Wrong> {
        let left = self.put()?;
        if self.is("?//") {
            return Err((
                self.at(),
                "`?//` is not read here: take the value apart with an `if`".into(),
            ));
        }
        if self.eat("//") {
            let right = self.deeper(Self::alt)?;
            let one = left.one && right.one;
            return Ok(node(E::Alt(Box::new(left), Box::new(right)), one));
        }
        Ok(left)
    }

    fn put(&mut self) -> Result<Node, Wrong> {
        let left = self.or()?;
        let how = match self.peek() {
            Some(Tok::Sign(s)) => match *s {
                "=" => Put::Set,
                "|=" => Put::Update,
                "//=" => Put::Alt,
                "+=" => Put::By(Op::Add),
                "-=" => Put::By(Op::Sub),
                "*=" => Put::By(Op::Mul),
                "/=" => Put::By(Op::Div),
                "%=" => Put::By(Op::Mod),
                _ => return Ok(left),
            },
            _ => return Ok(left),
        };
        self.i += 1;
        let right = self.or()?;
        if let Some(Tok::Sign(s)) = self.peek() {
            if ["=", "|=", "//=", "+=", "-=", "*=", "/=", "%="].contains(s) {
                return Err(self.wrong("`( )` around the first of two assignments"));
            }
        }
        let one = how == Put::Update || right.one;
        Ok(node(E::Put(how, Box::new(left), Box::new(right)), one))
    }

    fn or(&mut self) -> Result<Node, Wrong> {
        let (mut left, mut links) = (self.and()?, 0);
        while self.word("or") {
            self.link(&mut links)?;
            let right = self.and()?;
            let one = left.one && right.one;
            left = node(E::Or(Box::new(left), Box::new(right)), one);
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Node, Wrong> {
        let (mut left, mut links) = (self.compare()?, 0);
        while self.word("and") {
            self.link(&mut links)?;
            let right = self.compare()?;
            let one = left.one && right.one;
            left = node(E::And(Box::new(left), Box::new(right)), one);
        }
        Ok(left)
    }

    fn compare(&mut self) -> Result<Node, Wrong> {
        let left = self.sum()?;
        let Some(op) = self.op(&[
            ("==", Op::Eq),
            ("!=", Op::Ne),
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("<", Op::Lt),
            (">", Op::Gt),
        ]) else {
            return Ok(left);
        };
        let right = self.sum()?;
        Ok(two(op, left, right))
    }

    fn op(&mut self, of: &[(&str, Op)]) -> Option<Op> {
        let (_, op) = of.iter().find(|(s, _)| self.is(s))?;
        self.i += 1;
        Some(*op)
    }

    fn sum(&mut self) -> Result<Node, Wrong> {
        let (mut left, mut links) = (self.product()?, 0);
        while let Some(op) = self.op(&[("+", Op::Add), ("-", Op::Sub)]) {
            self.link(&mut links)?;
            let right = self.product()?;
            left = two(op, left, right);
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Node, Wrong> {
        let (mut left, mut links) = (self.sign()?, 0);
        while let Some(op) = self.op(&[("*", Op::Mul), ("/", Op::Div), ("%", Op::Mod)]) {
            self.link(&mut links)?;
            let right = self.sign()?;
            left = two(op, left, right);
        }
        Ok(left)
    }

    fn sign(&mut self) -> Result<Node, Wrong> {
        if self.eat("-") {
            let of = self.deeper(Self::sign)?;
            let one = of.one;
            return Ok(node(E::Neg(Box::new(of)), one));
        }
        self.postfix()
    }

    fn var(&mut self) -> Result<String, Wrong> {
        match self.peek() {
            Some(Tok::Var(n)) => {
                let n = n.clone();
                self.i += 1;
                Ok(n)
            }
            _ => Err(self.wrong("a name with its `$`")),
        }
    }

    fn shape(&mut self) -> Result<(Shape, Vec<Known>), Wrong> {
        let mut names = vec![];
        let shape = self.shape_in(&mut names)?;
        if self.is("?//") {
            return Err((
                self.at(),
                "`?//` is not read here: take the value apart with an `if`".into(),
            ));
        }
        Ok((shape, names))
    }

    fn shape_in(&mut self, names: &mut Vec<Known>) -> Result<Shape, Wrong> {
        if self.eat("[") {
            let mut parts = vec![self.deeper(|p| p.shape_in(names))?];
            while self.eat(",") {
                parts.push(self.deeper(|p| p.shape_in(names))?);
            }
            self.need("]")?;
            return Ok(Shape::List(parts));
        }
        if self.eat("{") {
            let mut parts = vec![];
            loop {
                let (key, whole) = match self.peek() {
                    Some(Tok::Var(_)) => {
                        let n = self.var()?;
                        names.push(Known::Var(n.clone()));
                        (node(E::Const(Val::from(n.as_str())), true), Some(n))
                    }
                    _ => {
                        let known = names.clone();
                        (self.with(known, |p| p.key())?, None)
                    }
                };
                let into = match self.eat(":") {
                    true => Some(self.deeper(|p| p.shape_in(names))?),
                    false if whole.is_some() => None,
                    false => return Err(self.wrong("`:`")),
                };
                parts.push((key, whole, into));
                if !self.eat(",") {
                    break;
                }
            }
            self.need("}")?;
            return Ok(Shape::Object(parts));
        }
        let name = self.var()?;
        names.push(Known::Var(name.clone()));
        Ok(Shape::Var(name))
    }

    /// The key of an object: a name, a text, or what is worked out in `( )`.
    fn key(&mut self) -> Result<Node, Wrong> {
        match self.peek().cloned() {
            Some(Tok::Name(n)) => {
                self.i += 1;
                Ok(node(E::Const(Val::from(n.as_str())), true))
            }
            Some(Tok::Text(bits)) => {
                self.i += 1;
                self.text(None, &bits)
            }
            Some(Tok::Num(_)) => Err(self.wrong("a key: a name, a text or `( )`")),
            _ if self.eat("(") => {
                let key = self.pipe()?;
                self.need(")")?;
                Ok(key)
            }
            _ => Err(self.wrong("a key: a name, a text or `( )`")),
        }
    }

    fn text(&mut self, format: Option<String>, bits: &[Bit]) -> Result<Node, Wrong> {
        if let ([Bit::Words(w)], _) = (bits, &format) {
            return Ok(node(E::Const(Val::from(w.as_str())), true));
        }
        let (mut pieces, mut one) = (vec![], true);
        for b in bits {
            pieces.push(match b {
                Bit::Words(w) => Piece::Words(w.clone()),
                Bit::Inside(toks, end) => {
                    let mut p = Parser {
                        toks: toks.clone(),
                        i: 0,
                        end: *end,
                        known: self.known.clone(),
                        kept: self.kept,
                        asked: self.asked.clone(),
                        deep: self.deep + 1,
                    };
                    let inside = p.pipe()?;
                    if p.peek().is_some() {
                        return Err(p.wrong("`)`"));
                    }
                    one &= inside.one;
                    Piece::Node(inside)
                }
            });
        }
        Ok(node(E::Text(format, pieces), one))
    }

    /// A term, and what is asked of it: `.a`, `[0]`, `[]`, `?`.
    fn postfix(&mut self) -> Result<Node, Wrong> {
        // `(.a.b)?` is about all that stands in the brackets, `.a.b?` about `b`.
        let mut whole = self.is("(");
        let (mut of, mut links) = (self.term()?, 0);
        loop {
            self.link(&mut links)?;
            whole = whole && self.is("?");
            match self.peek().cloned() {
                Some(Tok::Field(n)) => {
                    self.i += 1;
                    let one = of.one;
                    of = node(
                        E::At(Box::new(of), kid(E::Const(Val::from(n.as_str())), true)),
                        one,
                    );
                }
                Some(Tok::Sign(".")) => {
                    self.i += 1;
                    match self.peek().cloned() {
                        Some(Tok::Text(bits)) => {
                            self.i += 1;
                            let key = self.text(None, &bits)?;
                            let one = of.one && key.one;
                            of = node(E::At(Box::new(of), Box::new(key)), one);
                        }
                        Some(Tok::Sign("[")) => of = self.brackets(of)?,
                        _ => return Err(self.wrong("a name, a text or `[`")),
                    }
                }
                Some(Tok::Sign("[")) => of = self.brackets(of)?,
                Some(Tok::Sign("?")) => {
                    self.i += 1;
                    of = match of.e {
                        E::At(..) | E::Slice(..) | E::Each(_) if !whole => {
                            node(E::Opt(Box::new(of)), false)
                        }
                        _ => node(E::Try(Box::new(of), None), false),
                    };
                }
                _ => return Ok(of),
            }
        }
    }

    fn brackets(&mut self, of: Node) -> Result<Node, Wrong> {
        self.need("[")?;
        if self.eat("]") {
            return Ok(node(E::Each(Box::new(of)), false));
        }
        if self.eat(":") {
            let to = self.pipe()?;
            self.need("]")?;
            let one = of.one && to.one;
            return Ok(node(E::Slice(Box::new(of), None, Some(Box::new(to))), one));
        }
        let key = self.pipe()?;
        if self.eat(":") {
            let to = match self.is("]") {
                true => None,
                false => Some(Box::new(self.pipe()?)),
            };
            self.need("]")?;
            let one = of.one && key.one && to.as_ref().is_none_or(|t| t.one);
            return Ok(node(E::Slice(Box::new(of), Some(Box::new(key)), to), one));
        }
        self.need("]")?;
        let one = of.one && key.one;
        Ok(node(E::At(Box::new(of), Box::new(key)), one))
    }

    fn term(&mut self) -> Result<Node, Wrong> {
        let at = self.at();
        let Some(tok) = self.peek().cloned() else {
            return Err(self.wrong("a value"));
        };
        self.i += 1;
        Ok(match tok {
            Tok::Num(n) => node(E::Const(Val::Num(n)), true),
            Tok::Text(bits) => self.text(None, &bits)?,
            Tok::Format(f) => {
                if !super::FORMATS.contains(&f.as_str()) {
                    let near = crate::check::near(&f, super::FORMATS.into_iter());
                    return Err((at, format!("`@{f}` is no format of jq{near}")));
                }
                match self.peek().cloned() {
                    Some(Tok::Text(bits)) => {
                        self.i += 1;
                        self.text(Some(f), &bits)?
                    }
                    _ => node(E::Format(f), true),
                }
            }
            Tok::Field(n) => node(
                E::At(
                    kid(E::Same, true),
                    kid(E::Const(Val::from(n.as_str())), true),
                ),
                true,
            ),
            Tok::Var(n) => {
                if n == "__loc__" {
                    return Err((at, "`$__loc__` is not read here".into()));
                }
                if n == "ENV" {
                    return Err((at, reaches("$ENV")));
                }
                if !self.known.contains(&Known::Var(n.clone())) {
                    let known = self.known.iter().filter_map(|k| match k {
                        Known::Var(n) => Some(n.as_str()),
                        _ => None,
                    });
                    let near = crate::check::near(&n, known);
                    return Err((
                        at,
                        format!("nothing gives `${n}` a value{near}: what comes with the run is given beside the program, `.jq(r\"… ${n} …\", {n}: …)`"),
                    ));
                }
                node(E::Var(n), true)
            }
            Tok::Sign(".") => match self.peek().cloned() {
                Some(Tok::Text(bits)) => {
                    self.i += 1;
                    let key = self.text(None, &bits)?;
                    let one = key.one;
                    node(E::At(kid(E::Same, true), Box::new(key)), one)
                }
                _ => node(E::Same, true),
            },
            Tok::Sign("..") => node(E::Down, false),
            Tok::Sign("(") => {
                let inside = self.pipe()?;
                self.need(")")?;
                inside
            }
            Tok::Sign("[") => {
                if self.eat("]") {
                    return Ok(node(E::Array(None), true));
                }
                let inside = self.pipe()?;
                self.need("]")?;
                node(E::Array(Some(Box::new(inside))), true)
            }
            Tok::Sign("{") => self.object()?,
            Tok::Name(n) => match n.as_str() {
                "if" => self.choice()?,
                "try" => {
                    let body = self.deeper(Self::postfix)?;
                    let or = match self.word("catch") {
                        true => Some(Box::new(self.deeper(Self::postfix)?)),
                        false => None,
                    };
                    node(E::Try(Box::new(body), or), false)
                }
                "reduce" => self.fold(false)?,
                "foreach" => self.fold(true)?,
                "break" => {
                    let name = self.var()?;
                    if !self.known.contains(&Known::Label(name.clone())) {
                        return Err((at, format!("no `label ${name}` stands around it")));
                    }
                    node(E::Break(name), false)
                }
                "import" | "include" => {
                    return Err((
                        at,
                        "a program of jq is one text here, with no modules".into(),
                    ))
                }
                w if WORDS.contains(&w) => {
                    self.i -= 1;
                    return Err(self.wrong("a value"));
                }
                _ => self.call(n, at)?,
            },
            _ => {
                self.i -= 1;
                return Err(self.wrong("a value"));
            }
        })
    }

    fn choice(&mut self) -> Result<Node, Wrong> {
        let when = self.pipe()?;
        self.need_word("then")?;
        let then = self.pipe()?;
        let or = if self.word("elif") {
            Some(self.deeper(Self::choice)?)
        } else if self.word("else") {
            let or = self.pipe()?;
            self.need_word("end")?;
            Some(or)
        } else {
            self.need_word("end")?;
            None
        };
        let one = when.one && then.one && or.as_ref().is_none_or(|o| o.one);
        Ok(node(
            E::If(Box::new(when), Box::new(then), or.map(Box::new)),
            one,
        ))
    }

    fn fold(&mut self, gives: bool) -> Result<Node, Wrong> {
        let of = self.alt()?;
        self.need_word("as")?;
        let (shape, names) = self.shape()?;
        self.need("(")?;
        let init = self.pipe()?;
        self.need(";")?;
        let update = self.with(names.clone(), |p| p.pipe())?;
        let out = match gives && self.eat(";") {
            true => Some(self.with(names, |p| p.pipe())?),
            false => None,
        };
        self.need(")")?;
        let one = init.one && !gives;
        let fold = Box::new(Fold {
            of,
            shape,
            init,
            update,
            gives: out,
        });
        Ok(match gives {
            true => node(E::Foreach(fold), false),
            false => node(E::Reduce(fold), one),
        })
    }

    fn object(&mut self) -> Result<Node, Wrong> {
        let (mut fields, mut one) = (vec![], true);
        if self.eat("}") {
            return Ok(node(E::Object(fields), true));
        }
        loop {
            let at = self.at();
            let (key, alone) = match self.peek().cloned() {
                // `{$x}`
                Some(Tok::Var(n)) => {
                    let value = self.term()?;
                    match self.is(":") {
                        true => (value, None),
                        false => (node(E::Const(Val::from(n.as_str())), true), Some(value)),
                    }
                }
                Some(Tok::Format(f)) => {
                    let key = self.term()?;
                    if matches!(key.e, E::Format(_)) {
                        return Err((at, format!("`@{f}` stands before a text where it is a key")));
                    }
                    (key.clone(), Some(self.field(key)))
                }
                Some(Tok::Name(_) | Tok::Text(_)) => {
                    let key = self.key()?;
                    (key.clone(), Some(self.field(key)))
                }
                _ => (self.key()?, None),
            };
            let value = match (self.eat(":"), alone) {
                (true, _) => self.pipe_in(false)?,
                (false, Some(value)) => value,
                (false, None) => return Err(self.wrong("`:`")),
            };
            one &= key.one && value.one;
            fields.push((key, value));
            if !self.eat(",") || self.is("}") {
                break;
            }
        }
        self.need("}")?;
        Ok(node(E::Object(fields), one))
    }

    /// `{a}` is `{a: .a}`.
    fn field(&self, key: Node) -> Node {
        let one = key.one;
        node(E::At(kid(E::Same, true), Box::new(key)), one)
    }

    fn def(&mut self) -> Result<Def, Wrong> {
        self.need_word("def")?;
        let name = match self.peek().cloned() {
            Some(Tok::Name(n)) if !WORDS.contains(&n.as_str()) => n,
            _ => return Err(self.wrong("the name of a function")),
        };
        self.i += 1;
        let mut takes = vec![];
        if self.eat("(") {
            loop {
                takes.push(match self.peek().cloned() {
                    Some(Tok::Var(n)) => Param::Var(n, false),
                    Some(Tok::Name(n)) if !WORDS.contains(&n.as_str()) => Param::Way(n),
                    _ => return Err(self.wrong("the name of what it takes")),
                });
                self.i += 1;
                if !self.eat(";") {
                    break;
                }
            }
            self.need(")")?;
        }
        self.need(":")?;
        let mut known = vec![Known::Fun(name.clone(), takes.len())];
        for t in &takes {
            // `$x` is read as `x` too.
            known.push(Known::Fun(t.name().to_string(), 0));
            if let Param::Var(n, _) = t {
                known.push(Known::Var(n.clone()));
            }
        }
        let body = self.with(known, |p| p.pipe())?;
        self.need(";")?;
        for t in &mut takes {
            if let Param::Var(n, asked) = t {
                *asked = self.asked.borrow().contains(n);
            }
        }
        Ok(Def { name, takes, body })
    }

    fn call(&mut self, name: String, at: usize) -> Result<Node, Wrong> {
        let mut args = vec![];
        if self.eat("(") {
            loop {
                args.push(self.pipe()?);
                if !self.eat(";") {
                    break;
                }
            }
            self.need(")")?;
        }
        let n = args.len();
        if self.known.contains(&Known::Fun(name.clone(), n)) {
            if n == 0 {
                self.asked.borrow_mut().insert(name.clone());
            }
            let to = To::Near;
            return Ok(node(E::Call(Call { name, args, to }), false));
        }
        // The words that are values.
        let word = match (name.as_str(), n) {
            ("null", 0) => Some(Val::Null),
            ("true", 0) => Some(Val::Bool(true)),
            ("false", 0) => Some(Val::Bool(false)),
            _ => None,
        };
        if let Some(v) = word {
            return Ok(node(E::Const(v), true));
        }
        if let Some(at) = self.kept.get(&(name.clone(), n)) {
            let to = To::Kept(*at);
            return Ok(node(E::Call(Call { name, args, to }), false));
        }
        if let Some((_, _, plain)) = super::ENGINE.iter().find(|(e, k, _)| *e == name && *k == n) {
            let one = *plain && args.iter().all(|a| a.one);
            let to = To::Engine;
            return Ok(node(E::Call(Call { name, args, to }), one));
        }
        if super::REACHES.contains(&name.as_str()) {
            return Err((at, reaches(&name)));
        }
        let names = || {
            let near = self.known.iter().filter_map(|k| match k {
                Known::Fun(n, k) => Some((n.as_str(), *k)),
                _ => None,
            });
            let kept = self.kept.keys().map(|(n, k)| (n.as_str(), *k));
            let engine = super::ENGINE.iter().map(|(n, k, _)| (*n, *k));
            near.chain(kept)
                .chain(engine)
                .filter(|(n, _)| !n.starts_with('_'))
        };
        let mut takes: Vec<usize> = names().filter(|(k, _)| *k == name).map(|k| k.1).collect();
        takes.sort_unstable();
        takes.dedup();
        if !takes.is_empty() {
            let takes: Vec<String> = takes.iter().map(usize::to_string).collect();
            return Err((
                at,
                format!(
                    "`{name}` takes {}, and is given {n} (a `;` stands between them)",
                    takes.join(" or ")
                ),
            ));
        }
        let mut all: Vec<&str> = names().map(|k| k.0).collect();
        all.sort_unstable();
        let near = crate::check::near(&name, all.into_iter());
        Err((at, format!("jq has no function `{name}`{near}")))
    }
}

fn two(op: Op, left: Node, right: Node) -> Node {
    let one = left.one && right.one;
    node(E::Two(op, Box::new(left), Box::new(right)), one)
}

/// What is said of a word that reads something besides its input.
fn reaches(name: &str) -> String {
    let instead = match name {
        "now" | "localtime" | "strflocaltime" | "todate_now" => {
            ": give it the moment, `.jq(r\"… $now …\", now: now())`"
        }
        "env" | "$ENV" => {
            ": read the variable in a step of its own, `let place = env(\"PLACE\")`, and give it"
        }
        "halt" | "halt_error" => ": `error(\"…\")` ends the expression",
        "nan" | "infinite" => ": a number of the language is always one that can be written",
        _ => "",
    };
    format!("`{name}` is not read here{instead}. An expression gives the same value each time it is worked out")
}
