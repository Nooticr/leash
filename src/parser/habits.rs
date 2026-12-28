//! What someone who knows another language writes, and what Leash writes
//! instead.
//!
//! A step or a value that cannot be read is most often neither a slip of the
//! hand nor something Leash lacks: it is `while`, `x = x + 1`, `a and b`,
//! `xs[0]`. A list of the words that may stand there does not help whoever
//! wrote it. Each of these is answered with the form Leash has for the same
//! thing. `tests/habits.rs` holds each form said here to the compiler.

use super::*;
use crate::fault;

/// The first words of the other steps, which do something with what is kept.
pub(super) const KEPT: [&str; 14] = [
    "note", "add", "defer", "mark", "close", "hand", "refuse", "recall", "remember", "forget",
    "tell", "cancel", "propose", "notify",
];

/// `30m1h`: digits and units by turns, which are no one duration.
fn in_parts(d: &str) -> bool {
    let cut = |c: char| c.is_ascii_digit();
    d.split(cut)
        .filter(|w| !w.is_empty())
        .all(crate::span::unit)
}

/// `timeout 1d then release`: what a question does when nobody answered.
pub(super) fn nobody_answered(word: &str, after: &str) -> String {
    let more = match word {
        "release" => format!(". Given back by whoever took it and let it lie: `release after {after}`, a line of its own"),
        "else" | "escalate" | "ask" | "pass" => format!(". Asked of others as well: `else manager after {after}`; of others instead: `pass to manager after {after}`"),
        "return" | "retry" | "wait" | "continue" => format!(". To go on without an answer, which is `none` then: `ask owner -> ok: Text? {{ timeout {after} then skip }}`"),
        _ => String::new(),
    };
    format!("a question that nobody answers in time tells people, ends the run or goes on without: `timeout {after} then notify owner \"...\"`, `timeout {after} then abort`, `timeout {after} then skip`{more}")
}

/// The first words of the steps, for one that is a letter or two away.
pub(super) const STEPS: [&str; 33] = [
    "task", "call", "let", "say", "run", "ask", "for", "if", "match", "repeat", "parallel",
    "ensure", "return", "yield", "break", "continue", "wait", "emit", "spawn", "start", "follow",
    "fail", "workflow", "post", "hold", "race", "undo", "stop", "together", "connect", "listen",
    "stages", "go",
];

/// The first words of what a file declares, for the same.
const ITEMS: [&str; 30] = [
    "import",
    "let",
    "agent",
    "tools",
    "handlers",
    "use",
    "type",
    "enum",
    "rule",
    "fn",
    "trait",
    "impl",
    "task",
    "workflow",
    "main",
    "test",
    "eval",
    "policy",
    "team",
    "signal",
    "public",
    "private",
    "memory",
    "knowledge",
    "queue",
    "lock",
    "api",
    "notes",
    "webhook",
    "session",
];

/// How the rounds of a loop are played side by side.
pub(super) const PARALLEL: &str = "the rounds of a loop go side by side with `parallel` after what it goes over: `let notes = for x in xs parallel 4 { ... yield ... }`; `parallel { ... }` holds a few tasks";

/// A call of a gRPC service, which a tool names as another names its request.
pub(super) const RPC: &str = "a call of a gRPC service is written `rpc \"shop.v1.Orders/GetOrder\"`, where another tool has `get \"/path\"`: ";

/// `doc["name"]`.
pub(super) const A_KEY: &str = "a field of a record is `doc.name`, a value of a map `m.get(\"key\")`, and what a JSON text holds `json_at(text, \"a.b\")`";

/// `xs[0]`, as other languages take an item.
pub(super) const AN_INDEX: &str =
    "an item of a list is `xs.at(1)`, counted from 1, and a value of a map `m.get(\"key\")`";

/// The numbers from one to another, which others write with two dots.
pub(super) const A_RANGE: &str = "there is no `1..5`: `range(1, 5)` is the whole numbers from 1 to 5, both included, as in `for i in range(1, 5) { ... }`";

/// An arm of a `match`, or a side of an `if`, that does something.
pub(super) const AN_ARM: &str = "an arm that does something holds its steps between braces, and hands its value out with `yield`: `\"billing\" => { run bill(q) -> said  yield said }`";

/// An agent picked by a `match` where one is named.
pub(super) const AN_AGENT_CHOSEN: &str = "an agent is named here; one chosen as the run goes is a value first: `let who: Agent = match kind { \"hard\" => senior, else => junior }`, then `by: who`";

/// A brace of a text that holds no value.
pub(super) const A_BRACE: &str = "What stands between `{` and `}` in a text is a value; a brace meant as itself is written `\\{`, and in a raw text, `r\"...\"`, every one is";

/// The body of an `fn`, after an `=`.
#[cold]
pub(super) fn a_body(name: &str) -> String {
    format!("the body of `fn {name}` stands between braces with no `=` before them: `fn {name}(...) -> Type {{ let ...  value }}`; `= value` is for one on a line")
}

/// `let x: T = ...` in an `fn`.
#[cold]
pub(super) fn a_typed_let(name: &Tok, of: &str) -> String {
    let name = match name {
        Tok::Ident(n) => n.as_str(),
        _ => "x",
    };
    format!("inside {of} a `let` has no type written, it has its value's: `let {name} = ...`")
}

/// `x: T = race { ... }`.
#[cold]
pub(super) fn untyped(name: &str, step: &str) -> String {
    format!("what `{step}` gives has no type written, it has that of what is handed out with `yield`: `{name} = {step} {{ ... }}`")
}

/// The words other languages have for reading a value out of a text.
pub(super) fn reads(method: &str) -> bool {
    let known = [
        "parse",
        "parse_json",
        "parse_raw",
        "from_text",
        "from_str",
        "from_string",
        "from_dict",
        "from_yaml",
        "decode",
        "deserialize",
        "loads",
        "model_validate",
        "model_validate_json",
    ];
    known.contains(&method)
}

/// `List<Lead>.parse(text)`, `Lead.parse(text)`: a value read out of a text.
#[cold]
pub(super) fn read_as(of: &str, method: &Tok) -> Option<String> {
    match method {
        Tok::Ident(m) if reads(m) => Some(format!(
            "`{of}.{m}(...)`: a value of a type is read out of a JSON text with `{of}.from_json(text)` (`from_xml` for XML), and lists of them out of a table with `List<Lead>.from_csv(text)`"
        )),
        _ => None,
    }
}

/// Which agent does a task.
pub(super) const BY_WHOM: &str = "who does a task is said between its braces: `task draft -> reply: Text { by: writer  goal: \"...\" }`";

/// What a hook writes on the journal.
pub(super) const A_LOG: &str = "what a person is to read is `notify owner \"...\"`; `log` writes one word on the journal, `log done`, in a hook other than `on fail`";

const BEFORE_THE_STEP: &str = "what a step says of itself stands before it: `with metadata { desk: \"refunds\" } wait 2d` (a `task`, a `call` and a `run` say it between their braces too)";
const NO_COMMENT_BLOCK: &str =
    "there is no `/* ... */`: a comment begins with `//` and ends with its line";

/// How several runs are kept from doing the same thing at once.
const ONE_AT_A_TIME: &str = "to do something one run at a time, declare `lock account(id: Text)` at the top of a file, and put the steps in `hold account(id) { ... }`";

/// How a name nobody else has is made.
const AN_ID: &str = "an id nobody else has is made by a step of its own, `let id = uuid()`";

/// How a number is drawn.
const A_NUMBER: &str =
    "a number is drawn by a step of its own, `let n = random(1, 6)`, both ends included";

/// How the time is read.
const THE_TIME: &str = "the moment a run has come to is read by a step of its own, `let at = now()`; `started` is the moment the run began, and `today` its day";

/// What a name of another language is called here, as a value: read after
/// "is read before anything produces it".
pub(crate) fn value(name: &str) -> Option<String> {
    let meant = |w: &str| Some(format!(" (did you mean `{w}`?)"));
    match name {
        "null" | "Null" | "NULL" | "nil" | "None" | "undefined" => meant("none"),
        "True" | "TRUE" => meant("true"),
        "False" | "FALSE" => meant("false"),
        "or" => Some(": `or` is written `||`".into()),
        "notified" => Some(": in a test, who was told stands beside it, `expect notified owner`, `expect !notified owner`".into()),
        "now" | "Date" | "datetime" | "DateTime" | "Instant" => Some(format!(": {THE_TIME}")),
        _ => None,
    }
}

/// The same for a call: read after "no rule, `fn` or shape of an enum has
/// that name".
pub(crate) fn called(name: &str) -> Option<String> {
    if matches!(name, "str" | "String" | "string") {
        return Some(": any value is written in a text as `\"{x}\"`".into());
    }
    if matches!(name, "events" | "history") {
        return Some(": what happens in a run is heard as it does, `on event task.done { note done += 1 }`, and the note is read".into());
    }
    // `Uuid::new_v4()`, `threading.Lock()`: by the last word too.
    let last = name.rsplit("::").next().unwrap_or(name);
    let first = name.split("::").next().unwrap_or(name);
    match (first, last) {
        ("uuid" | "Uuid" | "UUID" | "ulid", _)
        | (_, "uuid4" | "uuidv4" | "uuid7" | "uuidv7" | "randomUUID" | "nanoid" | "guid") => {
            return Some(format!(": {AN_ID}"))
        }
        (
            "random" | "Random" | "rand" | "Math",
            "random" | "randint" | "randrange" | "rand" | "nextInt",
        )
        | (_, "random" | "randint" | "randrange" | "nextInt") => {
            return Some(format!(": {A_NUMBER}"))
        }
        (_, "encrypt" | "decrypt" | "hmac" | "hmac_sha256" | "encrypted" | "verify_signature") => {
            return Some(
                ": a text is sealed for who holds a key by a step of its own, `let sealed = seal(text, key: BOX_KEY)`, and read again with `unseal`; `sign(text, key: BOX_KEY)` makes a mark (HMAC-SHA256, or a private key's), and `signed(text, mark, key: BOX_KEY)` checks one"
                    .into(),
            )
        }
        (_, "run_id" | "runId" | "workflow_id") => {
            return Some(
                ": the run's own id is read by a step of its own, `let me = run_id()`".into(),
            )
        }
        (_, "now" | "utcnow" | "timestamp" | "getTime" | "currentTimeMillis") => {
            return Some(format!(": {THE_TIME}"))
        }
        ("HashMap" | "Map" | "Dict" | "dict" | "BTreeMap", _) => {
            return Some(
                ": a map is written `Map {}`, or `Map { \"nord\": 1200 }` with what it holds"
                    .into(),
            )
        }
        ("HashSet" | "Set" | "set", _) => {
            return Some(": a set is a list that holds nothing twice, `xs.unique`".into())
        }
        ("Mutex" | "RwLock" | "RWLock" | "Lock" | "RLock" | "Semaphore", _) => {
            return Some(format!(": {ONE_AT_A_TIME}"))
        }
        _ => {}
    }
    let method = crate::members::named(name)?;
    Some(format!(": it is asked of the value, `x.{method}`"))
}

/// The same for a type: read after "is not declared".
pub(crate) fn a_type(name: &str) -> Option<String> {
    let meant = |w: &str| Some(format!(" (did you mean `{w}`?)"));
    match name {
        "String" | "string" | "str" | "Str" | "text" => meant("Text"),
        "Integer" | "integer" | "int" | "Number" | "number" | "Long" | "long" | "i32" | "i64"
        | "u32" | "u64" | "usize" => meant("Int"),
        "Boolean" | "boolean" | "bool" => meant("Bool"),
        "Array" | "array" | "Vec" | "list" => meant("List"),
        "Dict" | "dict" | "HashMap" | "BTreeMap" | "Record" | "map" => meant("Map"),
        "Set" | "HashSet" | "BTreeSet" | "set" => {
            Some(": a set is a list that holds nothing twice, `List<Text>` and `xs.unique`".into())
        }
        "Uuid" | "UUID" | "uuid" => {
            Some(": an id is a `Text`, made by a step of its own, `let id = uuid()`".into())
        }
        "Date" | "DateTime" | "Datetime" | "Timestamp" | "Instant" | "Time" | "Duration" => Some(
            ": a day is a `Text`, \"2027-01-02\", and so is a moment, \"2027-01-01T23:30:00Z\": `d.is_date`, `d.add_days(3)`, `a.days_until(b)`, `m.is_moment`, `a.minutes_until(b)`"
                .into(),
        ),
        "Mutex" | "RwLock" | "RWLock" | "Lock" | "RLock" | "Semaphore" => {
            Some(format!(": {ONE_AT_A_TIME}"))
        }
        "Channel" | "Sender" | "Receiver" => Some(
            ": a run tells others of something with a `signal`, and leaves them work in a `queue`"
                .into(),
        ),
        "Atomic" | "AtomicInt" | "AtomicU64" | "AtomicI64" | "AtomicInteger" | "Counter" => Some(
            ": a number several runs add to is a note, and `note sent += 1` counts every one"
                .into(),
        ),
        "url" | "URL" | "Uri" | "URI" => meant("Url"),
        "Float" | "float" | "Double" | "double" | "Decimal" | "decimal" | "f32" | "f64" => {
            Some(": a number that need not be whole is a `Number`, worked out in decimal (an amount of money is a `Money`)".into())
        }
        "Optional" | "Option" | "Maybe" => {
            Some(": a value that may be none has a `?` after its type, as in `Text?`".into())
        }
        _ => None,
    }
}

impl Parser<'_> {
    /// The error `message`, about the token being read.
    pub(super) fn stop<T>(&self, message: &str) -> PResult<T> {
        let t = &self.toks[self.pos];
        Err(fault::at(self.src, (t.start, t.end), self.line(), message))
    }

    /// `expected ...`, and what is there instead. When the file ends, or a
    /// bracket closes another than the last one opened, what is wrong is the
    /// one left open: it is what is said, and where.
    #[cold]
    #[inline(never)]
    pub(super) fn expected<T>(&self, expected: &str) -> PResult<T> {
        self.expected_in(expected, false)
    }

    /// The same where a bracket may be what is wrong (`within`): one opened
    /// on a line above and still open is said too.
    pub(super) fn expected_in<T>(&self, expected: &str, within: bool) -> PResult<T> {
        // `ensure n > 3 and n < 9`: what the clause may be followed by is not
        // what is missing.
        if matches!(self.peek(), Tok::Ident(w) if matches!(w.as_str(), "and" | "or" | "in" | "is"))
        {
            if let Some(meant) = self.after_value() {
                return self.stop(meant);
            }
        }
        let here = &self.toks[self.pos];
        // `main { ... }` is given a `return ""` before its `}`, which nobody
        // wrote: what is there is the brace.
        let tok = match &here.tok {
            Tok::Ident(_) | Tok::Str(_) if self.written() == "}" => &Tok::Sym("}"),
            t => t,
        };
        let found = match tok {
            Tok::Eof if self.in_text => format!("the end of `{{{}}}`", self.src),
            t => describe(t),
        };
        let closer = match *tok {
            Tok::Sym(c @ (")" | "]" | "}")) => Some(c),
            _ => None,
        };
        if closer.is_some() || matches!(tok, Tok::Eof) {
            let open = open_at(self.src, here.start);
            let ends = |t: &Token| closer.is_none_or(|c| closes(&t.tok) == Some(c));
            let last = open.last();
            if let (Some(c), false) = (closer, open.iter().any(ends)) {
                return self.stop(&format!(
                    "this `{c}` closes nothing: whatever was opened above it is closed already"
                ));
            }
            if let Some(o) = last.filter(|o| closer.is_none() || !ends(o)) {
                return Err(fault::at(
                    self.src,
                    (o.start, o.end),
                    o.line + self.line_off,
                    &format!(
                        "this {} is never closed ({expected}, found {found})",
                        describe(&o.tok)
                    ),
                ));
            }
        }
        let still = open_at(self.src, here.start)
            .pop()
            .filter(|o| within && closes(&o.tok) != Some("}") && o.line < here.line)
            .map(|o| {
                format!(
                    " (the {} of line {} is still open)",
                    describe(&o.tok),
                    o.line
                )
            })
            .unwrap_or_default();
        self.stop(&format!("{expected}, found {found}{still}"))
    }

    /// Whether a value ended just before the token being read, on its line:
    /// that token was meant to go on with it.
    fn after_a_value(&self) -> bool {
        self.value_end == self.pos
            && self.pos > 0
            && self.toks[self.pos - 1].line == self.toks[self.pos].line
    }

    /// Whether a step stands where a value was expected: `task b by ...`,
    /// `run bill(q)`. A value of one of these names may be followed by the
    /// name the next arm of a `match` gives, `other => ...`.
    pub(super) fn a_step_begins(&self) -> bool {
        matches!(self.peek(), Tok::Ident(w) if STEPS.contains(&w.as_str()) && !matches!(w.as_str(), "if" | "match" | "for" | "workflow" | "let"))
            && matches!(self.peek_n(1), Tok::Ident(_) | Tok::Str(_))
            && self.toks[self.pos].line == self.toks[self.pos + 1].line
            && !matches!(self.peek_n(1), Tok::Ident(w) if w == "if")
            && !matches!(self.peek_n(2), Tok::Sym("=>" | "|"))
            && !(matches!(self.peek_n(1), Tok::Ident(_))
                && matches!(self.peek_n(2), Tok::Ident(w) if w == "if"))
    }

    /// What was meant by the token after a value, where the value cannot go
    /// on with it.
    #[cold]
    #[inline(never)]
    pub(super) fn after_value(&self) -> Option<&'static str> {
        if !self.after_a_value() {
            return None;
        }
        let last_of_line = self
            .toks
            .get(self.pos + 1)
            .is_none_or(|t| t.line > self.toks[self.pos].line);
        Some(match self.peek() {
            Tok::Ident(w) => match w.as_str() {
                "and" => "`and` is written `&&`",
                "or" => "`or` is written `||`",
                "is" => "two values are compared with `==`",
                "in" if matches!(self.peek_n(1), Tok::Int(_) | Tok::Dec(_)) => {
                    "whether a number lies between two others is `3 <= n && n <= 300`"
                }
                "in" => "whether a list or a text holds a value is `xs.contains(x)`",
                "then" | "do" => "what is done stands between braces, `{ ... }`",
                "with" if matches!(self.peek_n(1), Tok::Sym("{")) => {
                    "a record with one field changed is written out from it: `Lead { ...lead, score: 3 }`"
                }
                _ => return None,
            },
            Tok::Sym("=") => "two values are compared with `==`; `=` gives a name its value",
            Tok::Sym("==" | "!=" | "<" | ">" | "<=" | ">=") => {
                "one comparison at a time: `0 < n && n < 10`"
            }
            Tok::Sym("?") => {
                "there is no `a ? b : c`: an `if` gives a value, `if late { \"soon\" } else { \"now\" }`"
            }
            Tok::Sym("!") => {
                "what may be none is read with `x ?? other`, `x?.field`, or where it is known to be there: `if x.exists { x.field } else { ... }`"
            }
            Tok::Sym("[") if matches!(self.peek_n(1), Tok::Str(_)) => A_KEY,
            Tok::Sym("[") => AN_INDEX,
            Tok::Sym(":") if last_of_line => "what is done stands between braces, `{ ... }`",
            _ => return None,
        })
    }

    /// Where a value was expected and something else is there.
    #[cold]
    #[inline(never)]
    pub(super) fn no_value<T>(&self) -> PResult<T> {
        let before = self.pos.checked_sub(1).map(|i| &self.toks[i].tok);
        let meant = match (before, self.peek()) {
            (Some(Tok::Sym("+")), Tok::Sym("+")) => {
                "there is no `++`: a name keeps its value, and `let next = n + 1` names another"
            }
            (Some(Tok::Sym("*")), Tok::Sym("*")) => "there is no `**`: a power is `n.pow(2)`",
            (Some(Tok::Sym("/")), Tok::Sym("*")) => NO_COMMENT_BLOCK,
            (Some(Tok::Sym("=" | "==" | "!=")), Tok::Sym("=")) => {
                "two values are compared with `==` or `!=`, and no third `=`"
            }
            (_, Tok::Sym("|" | "||")) => {
                "what is made of each item is written `x => ...`, as in `xs.map(x => x + 1)`"
            }
            (_, Tok::Sym("->")) => {
                "what is made of each item is written with `=>`, as in `xs.map(x => x + 1)`"
            }
            (_, Tok::Dur(d)) if in_parts(d) => {
                "a duration has its larger units first, and each once: `1h30m`, `2d12h`, `1m30s`"
            }
            _ => return self.expected_in("expected a value", true),
        };
        self.stop(meant)
    }

    /// The workflow a `run` names. `run bank.settle(id)`: a dot is of a value.
    pub(super) fn workflow_name(&mut self) -> PResult<String> {
        let name = self.ident()?;
        let (Tok::Sym("." | "/"), Tok::Ident(then)) = (self.peek(), self.peek_n(1)) else {
            return Ok(name);
        };
        let why = format!(
            "a workflow of another file is named with `::` after the name of its module: `{name}::{then}(...)`"
        );
        self.stop(&why)
    }

    /// `run b() -> x on fail { skip }`: read as it stands, that would be what
    /// the whole workflow does when something fails.
    pub(super) fn of_that_step(&self, last: Option<&Step>) -> Option<String> {
        let before = self.pos.checked_sub(1).map(|i| &self.toks[i])?;
        if matches!(before.tok, Tok::Sym("}")) || before.line != self.toks[self.pos].line {
            return None;
        }
        let written = match last? {
            Step::Run(r) if r.line == self.line() => {
                format!("run {}(...) -> {}", r.target, r.out_name)
            }
            Step::Call(c) if c.line == self.line() => match c.out_name.as_str() {
                out if !out.contains('·') && !out.is_empty() && out != "_" => {
                    let ty = crate::expr::type_name(&c.out_type);
                    let ty = ty.trim_end_matches('?');
                    format!("call {}(...) -> {out}: {ty}?", c.tool)
                }
                _ => format!("call {}(...)", c.tool),
            },
            _ => return None,
        };
        Some(format!(
            "what a step does when it fails stands in braces after it: `{written} {{ on fail {{ skip }} }}`. An `on fail` on a line of its own is the whole workflow's"
        ))
    }

    /// `parallel` or `race`, when the braces this stands in are its first.
    fn directly_in(&self) -> Option<&'static str> {
        let mut deep = 0;
        let open = (0..self.pos).rev().find(|i| {
            match self.toks[*i].tok {
                Tok::Sym("}") => deep += 1,
                Tok::Sym("{") if deep == 0 => return true,
                Tok::Sym("{") => deep -= 1,
                _ => {}
            }
            false
        })?;
        let word = |i: usize, w: &str| matches!(&self.toks[i].tok, Tok::Ident(x) if x == w);
        let before = open.checked_sub(1)?;
        ["parallel", "race"].into_iter().find(|w| word(before, w))
    }

    /// Where a step was expected and something else is there.
    #[cold]
    #[inline(never)]
    pub(super) fn no_step<T>(&self) -> PResult<T> {
        if let Some(meant) = self.after_value() {
            return self.stop(meant);
        }
        if let Some(meant) = self.a_step_as_a_value() {
            return self.stop(&meant);
        }
        let next = self.peek_n(1);
        let w = match self.peek() {
            Tok::Ident(_) => self.written(),
            Tok::Sym("/") if matches!(next, Tok::Sym("*")) => return self.stop(NO_COMMENT_BLOCK),
            Tok::Sym(",") => return self.stop("no `,` stands between two steps: one to a line"),
            // `say f"n is {n}"`
            Tok::Str(_) if self.a_letter_before() => return self.stop(
                "a text takes no letter before it: `\"n is {n}\"` holds the value of `n` as it is",
            ),
            Tok::Str(_) | Tok::Int(_) => {
                return self.stop(
                    "a value is not a step: `say \"...\"` writes it, `let name = ...` names it",
                )
            }
            Tok::Eof | Tok::Sym("}" | ")" | "]") => return self.expected("expected a step"),
            // `wait 2d { metadata: { ... } }`
            Tok::Sym("{") if matches!(next, Tok::Ident(w) if w == "metadata") => {
                return self.stop(BEFORE_THE_STEP)
            }
            // `for x in xs { ... } -> all`
            Tok::Sym("->")
                if self.pos > 0 && matches!(self.toks[self.pos - 1].tok, Tok::Sym("}")) =>
            {
                return self.name_first()
            }
            _ => return self.expected(&a_step()),
        };
        let meant: String = match w {
            "metadata" if matches!(next, Tok::Sym("{" | ":")) => BEFORE_THE_STEP.into(),
            // `kind: "a" | "b" = task ...`, `n: Int = 3`
            _ if matches!(next, Tok::Sym(":"))
                && matches!(self.peek_n(2), Tok::Ident(_) | Tok::Str(_))
                && !STEPS.contains(&w) =>
            {
                self.a_typed_name(w)
            }
            // `x = stages draft { ... }`, `x = listen until ... { ... }`.
            _ if matches!(next, Tok::Sym("="))
                && matches!(self.peek_n(2), Tok::Ident(k) if k == "stages") =>
            {
                format!("after `stages` stand its first (`from draft`), how many are played in all (`at most 12`), and the braces: `{w} = {}`", super::STAGES)
            }
            _ if matches!(next, Tok::Sym("="))
                && matches!(self.peek_n(2), Tok::Ident(k) if k == "listen") =>
            {
                format!("after `listen` stand `from now`, its times (`timeout 7d`, `quiet 1h`), and the braces, in which the kinds of signal and the `until` that ends it are written: `{w} = listen timeout 7d {{ on order -> o {{ ... }}  until {w}.len >= 3 }}`")
            }
            // `parallel { a { ... } b { ... } }`
            _ if (matches!(next, Tok::Sym("{"))
                || matches!((next, self.peek_n(2)), (Tok::Sym(":"), Tok::Sym("{"))))
                && !STEPS.contains(&w)
                && self.directly_in().is_some() =>
            {
                match self.directly_in() {
                    Some("race") => "each way of a `race` is in braces of its own, with `or` between them, and has no name: `race { ... } or { ... }`; what the first to end gives has one: `x = race { ... yield a } or { ... yield b }`".into(),
                    _ => {
                        let other = if w == "other" { "third" } else { "other" };
                        format!("each branch of a `parallel` is in braces of its own, with `and` between them, and its name stands before them: `parallel {w} {{ ... }} and {other} {{ ... }}`")
                    }
                }
            }
            // Whatever the word, it names a value, or something declared.
            _ if matches!(next, Tok::Sym("=")) && !STEPS.contains(&w) => format!(
                "`{w} = ...` is no step: a name is made by `let {w} = ...`, once, and is never given another value"
            ),
            _ if matches!(next, Tok::Sym("(")) && self.declared_as().is_some() => self.a_call(w),
            // `note seen push x`, `note left -= 1`
            "note" if matches!(next, Tok::Ident(_)) => {
                "a note is written with `=`, `+=` or `-=`: `note runs += 1`, `note left -= 1`, `note seen += name` (one more in a list)".into()
            }
            "while" | "until" | "loop" | "do" => format!(
                "there is no `{w}`: `repeat until <condition> {{ ... }}` goes round until it holds, `for x in xs {{ ... }}` goes over a list"
            ),
            "limit" | "allow" | "deny" | "gate" => format!(
                "`{w}` is a line of a policy, which stands at the top of a file: `policy {{ limit turns 80 }}` for the whole program, `policy for writer {{ limit turns 80  deny tools mail.send }}` for one agent. A task has the tools it names in its `tools: [...]`, and no other"
            ),
            "schedule" => "a schedule says when with `cron`, `every`, `after` or `at`, among the first lines of its workflow: `schedule cron \"30 23 * * *\" zone \"Europe/Paris\" as owner`, `schedule every 6h as owner`, `schedule at \"2027-01-04T09:00\" as owner`".into(),
            "timeout" if self.a_wait_of_require() => "a workflow's `require` is about what it is given, and is looked at before it begins: a run waits with a step, `wait until <condition> timeout 3d` (`else wait timeout 3d` is of a task's `require`)".into(),
            "timeout" | "within" => "how long the steps may take together, waiting included, is said around them: `try within 30m { ... } on fail { abort }`, or by who runs the workflow, `run it(...) -> r { within: 30m  on fail { abort } }`. `budget { time: 12h }` is how long its agents and calls may be at work; a task and a call have a `within:` of their own, a question and a wait a `timeout`".into(),
            "foreach" => "a list is gone over with `for x in xs { ... }`".into(),
            "switch" | "case" | "when" => format!(
                "there is no `{w}`: `match kind {{ \"a\" => {{ ... }}, _ => {{ ... }} }}` chooses by a value"
            ),
            "elif" | "elsif" | "elseif" => format!("`{w}` is written `else if`"),
            "try" => "`try` is followed by its steps and by what is done when they fail: `paid = try { ... } on fail { retry 2 backoff 5s  skip }`".into(),
            "catch" | "except" | "rescue" | "finally" => format!(
                "there is no `{w}`: what a failure leads to is written in the `on fail {{ ... }}` of a task, a call, a `run`, a whole workflow, or several steps at once (`paid = try {{ ... }} on fail {{ retry 2  skip }}`, and then `if paid == none {{ ... work(paid).failure ... }}`), and what puts a step right in the `undo {{ ... }}` after it"
            ),
            "transaction" | "atomic" | "atomically" => format!(
                "there is no `{w}`: `together {{ close jobs j done  add bills b  emit billed(b) }}` keeps and says all of it, or nothing"
            ),
            "listen" => "`listen` is followed by how long it goes on, and by what it hears: `listen timeout 7d { on order -> o { ... }  until signal closed -> c }`; one signal is `wait for signal order timeout 3d -> o`".into(),
            "stages" => format!("`stages` are written between braces, each under its name: `{}`; how many are played in all stands before them, `stages at most 12 {{ ... }}`", super::STAGES),
            "go" | "goto" | "jump" => format!("a run goes on at a step that has a name with `go to`, inside `stages`: `{}`", super::STAGES),
            "stage" | "state" | "states" | "node" | "nodes" | "graph" | "transition"
                if matches!(next, Tok::Ident(_) | Tok::Str(_) | Tok::Sym("{")) =>
            {
                format!("there is no `{w}`: steps a run goes between, forwards or back, stand under names in `stages`: `{}`", super::STAGES)
            }
            "proceed" => format!("`proceed` is the step itself, once, among the steps of an `around` and in no block of them (whether they stand around a step at all is said by its `when`): `{}`", super::AROUND),
            "middleware" | "interceptor" | "intercept" | "extension" | "extend" | "wrap" | "decorate"
            | "aspect"
                if matches!(next, Tok::Ident(_) | Tok::Str(_) | Tok::Sym("{")) =>
            {
                format!("there is no `{w}`: steps of your own, before and after each step of a kind, stand in an `around`: `{}`", super::AROUND)
            }
            "together" => "`together` is followed by its steps: `together { close jobs j done  add bills b  emit billed(b) }`: all of it is kept and said, or nothing".into(),
            "rollback" | "compensate" | "revert" => format!(
                "there is no `{w}`: what puts a step right is written after it, `undo {{ ... }}`, and is played, last first, when the run fails or is cancelled"
            ),
            "throw" | "raise" | "panic" => {
                format!("there is no `{w}`: `fail \"why\"` ends the run, or the `try` it stands in, and says why; `fail \"why\" as validation code \"no_stock\"` says which failure it is, for whoever deals with it")
            }
            "assert" | "require" => {
                format!("`{w}` is no step: `ensure n > 0 else \"n is over zero\"` holds a run to a condition")
            }
            "print" | "println" | "printf" | "puts" | "echo" | "log" => {
                format!("`{w}` is no step: `say \"...\"` writes a line")
            }
            "sleep" | "delay" => format!("there is no `{w}`: `wait 5s`, `wait 5m`, `wait 2h` or `wait 3d`"),
            "approve" | "confirm" => format!(
                "`{w}` is no step: a person is asked for a yes, `ask owner -> paid: Approval {{ label: \"Pay it?\" }}`, and the steps below it are played if they give it"
            ),
            "prompt" | "generate" | "llm" | "invoke" | "chat" => format!(
                "there is no `{w}`: an agent works at a `task`, `task answer -> reply: Text {{ by: helper  goal: \"...\"  ensure reply.len > 0 else \"it says something\" }}`"
            ),
            "send" | "publish" | "broadcast" | "signal" => format!(
                "there is no `{w}`: `emit order_paid(id)` says a signal, `notify owner \"...\"` tells a person, and `call send(...) -> sent: Text` uses a tool"
            ),
            "say" if matches!(next, Tok::Sym("(")) => {
                "`say` takes no brackets: `say \"...\"`".into()
            }
            "notify" => "`notify` names a role, and what it is told in quotes: `notify owner \"The order is out\"`".into(),
            "retry" | "abort" | "escalate" | "backoff" => {
                format!("`{w}` is no step, but an action of an `on fail {{ ... }}`")
            }
            "notes" | "memory" | "queue" | "session"
                if matches!(next, Tok::Ident(_) | Tok::Sym("{")) =>
            {
                format!(
                    "`{w}` is declared at the top of a file, outside `main` and every workflow{}",
                    match w {
                        "notes" => " (`notes case per run { shut: Bool = false }`, for a run's own); the notes of one workflow stand among its first lines, `notes { runs: Int = 0 }`",
                        _ => "",
                    }
                )
            }
            "fn" | "type" | "enum" | "rule" | "trait" | "impl" | "test" | "eval" | "policy" => {
                format!("`{w}` is declared at the top of a file, outside `main` and every workflow")
            }
            "def" | "function" | "func" | "fun" => {
                format!("there is no `{w}`: an `fn` is declared at the top of a file, outside `main` and every workflow")
            }
            "var" | "val" | "const" | "mut" => {
                format!("there is no `{w}`: `let name = ...` gives a name its value, once")
            }
            "let" => match next {
                Tok::Ident(m) if matches!(m.as_str(), "mut" | "var" | "const") => {
                    format!("there is no `let {m}`: a name is given its value once, and never another")
                }
                Tok::Ident(n) => format!(
                    "`let` gives a name its value where it makes it: `let {n} = ...`"
                ),
                _ => "`let` is followed by a name: `let name = ...`".into(),
            },
            "parallel" if matches!(next, Tok::Ident(k) if k != "for") => {
                "what goes side by side stands in a block: `parallel { if ... { ... }  call ... }`, `parallel { a  b } and { c }`".into()
            }
            "parallel" => PARALLEL.into(),
            "lock" | "mutex" | "acquire" | "synchronized" => ONE_AT_A_TIME.into(),
            "unlock" | "release" => format!(
                "there is no `{w}`: a lock is let go of where the block of its `hold` ends, whichever way it ends"
            ),
            // `remember loans { who: who ... }`, as an item is added to a queue.
            "remember" | "recall" | "forget"
                if matches!(next, Tok::Ident(m) if self.is_memory(m)) =>
            {
                let Tok::Ident(m) = next else {
                    unreachable!()
                };
                let whole = match w {
                    "remember" => format!("remember {m}(id) {{ state: \"open\" }}"),
                    "recall" => format!("recall {m}(id) -> known"),
                    _ => format!("forget {m}(id)"),
                };
                format!("`{w}` says of whom, in brackets: `{whole}`, `id` being what `{m}` is kept by")
            }
            // `take jobs limit 1 -> job`
            "take" | "pop" | "dequeue" | "pull" => {
                let (q, item) = match next {
                    Tok::Ident(q) if self.is_queue(q) => (q.as_str(), "item"),
                    _ => ("jobs", "job"),
                };
                format!(
                    "there is no `{w}`: a loop takes what is ready in a queue, `for {item} in {q}.ready limit 1 {{ ... }}`"
                )
            }
            "uuid" => format!("`uuid()` gives a value: {AN_ID}"),
            // A step begun as it should be, and written another way.
            // `call bank.charge(...)`: the policy speaks of a tool that way.
            "call" => match (next, self.peek_n(2), self.peek_n(3)) {
                (Tok::Ident(set), Tok::Sym("."), Tok::Ident(tool)) => format!(
                    "a step calls a tool by its own name: `call {tool}(...)`. `{set}.{tool}` is how a policy speaks of it"
                ),
                _ => "`call` is written `call tool(input: value) -> name: Type`".into(),
            },
            "cancel" | "tell" if matches!(next, Tok::Ident(_)) => {
                let Tok::Ident(of) = next else { unreachable!() };
                format!(
                    "`{w}` says which run of `{of}`, by what its `one per` names: `{w} {of}(id) \"...\"`"
                )
            }
            "recall" => "`recall` says what it looks for, and names it: `recall cases where cases.open top 20 -> found`, `recall cases(id) -> one`, or `recall cases top 100 -> last`".into(),
            "agent" | "by" if matches!((next, self.peek_n(2)), (Tok::Sym(":"), Tok::Ident(k)) if matches!(k.as_str(), "match" | "if")) => AN_AGENT_CHOSEN.into(),
            "fail" => "`fail` says why: `fail \"no stock of {sku}\"`, `fail \"no stock\" as validation code \"out_of_stock\"`, or hands on a failure, `fail work(paid).failure`".into(),
            "wait" => "`wait` is given a time, `wait 5m` or `wait n * 30s`, a moment, `wait until day`, or a signal, `wait for signal answered timeout 3d -> answer`".into(),
            "emit" => "`emit` is written `emit signal(value)`".into(),
            "spawn" => "`spawn` is written `spawn workflow(value) -> name`".into(),
            "start" => "`start` is written `start workflow(value) -> job`, and `await job -> name` takes what it gives".into(),
            _ => match next {
                Tok::Sym("+=") => self.no_change(w),
                Tok::Sym("-" | "*" | "/" | "+")
                    if matches!(self.peek_n(2), Tok::Sym("=" | "+" | "-")) =>
                {
                    self.no_change(w)
                }
                Tok::Sym("(") => self.a_call(w),
                Tok::Sym(".") => format!(
                    "a value is not a step: `say` writes it, and `let name = {w}...` names what it gives"
                ),
                Tok::Ident(item)
                    if w == "add"
                        && matches!(self.peek_n(2), Tok::Ident(t) if t == "to")
                        && matches!(self.peek_n(3), Tok::Ident(q) if self.is_queue(q)) =>
                {
                    let Tok::Ident(q) = self.peek_n(3) else {
                        unreachable!()
                    };
                    format!("the queue comes first, then the item: `add {q} {item}`")
                }
                Tok::Ident(q)
                    if ["add", "defer", "mark", "close", "hand", "refuse"].contains(&w)
                        && matches!(self.peek_n(2), Tok::Ident(_)) =>
                {
                    format!(
                        "there is no queue `{q}`: `{w}` does something with an item of a queue, which the file declares, `queue {q}: Item by id`"
                    )
                }
                _ if STEPS.contains(&w) => return self.expected(&a_step()),
                _ if self.after_a_value() => return self.expected(&a_step()),
                _ => return self.expected(&format!("{}{}", a_step(), slip(w, &STEPS))),
            },
        };
        self.stop(&meant)
    }

    /// `let c = ask clerk "..."`, read just after the word: a step names what
    /// it gives by itself.
    pub(super) fn a_step_as_a_value(&self) -> Option<String> {
        let before = |n: usize| self.pos.checked_sub(n).map(|i| &self.toks[i].tok);
        let (Some(Tok::Ident(step)), Some(Tok::Sym("=")), Some(Tok::Ident(name))) =
            (before(1), before(2), before(3))
        else {
            return None;
        };
        let Tok::Ident(of) = self.peek() else {
            return None;
        };
        let whole = match step.as_str() {
            "ask" => {
                let label = match self.peek_n(1) {
                    Tok::Str(_) => {
                        let t = &self.toks[self.pos + 1];
                        &self.src[t.start..t.end]
                    }
                    _ => "\"...\"",
                };
                format!("ask {of} -> {name}: Text {{ label: {label} }}")
            }
            "call" => format!("call {of}(...) -> {name}: Text"),
            "wait" if of == "for" => match self.peek_n(2) {
                Tok::Ident(signal) if signal != "in" => {
                    format!("wait for signal {signal} timeout 2d -> {name}")
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(format!(
            "a step names what it gives at its own end, with no `let`: `{whole}`"
        ))
    }

    /// `ask clerk "Which colour?"`: what is asked is a setting of the question.
    #[cold]
    #[inline(never)]
    pub(super) fn a_question(&self, role: &str) -> String {
        let label = match (self.peek(), self.peek_n(1)) {
            (Tok::Str(_), _) => self.written(),
            (_, Tok::Str(_)) => {
                let t = &self.toks[self.pos + 1];
                &self.src[t.start..t.end]
            }
            _ => "\"...\"",
        };
        format!("what is asked is the question's `label`, and the answer has a name and a type: `ask {role} -> answer: Text {{ label: {label} }}`")
    }

    /// `f"..."`: whether a name of one letter touches the text being read.
    fn a_letter_before(&self) -> bool {
        self.pos > 0 && {
            let before = &self.toks[self.pos - 1];
            before.end == self.toks[self.pos].start && before.end == before.start + 1
        }
    }

    /// `name: Type = ...` where no task is given the name.
    #[cold]
    #[inline(never)]
    fn a_typed_name(&self, w: &str) -> String {
        if matches!(
            (self.peek_n(2), self.peek_n(3)),
            (Tok::Str(_), Tok::Sym("|"))
        ) {
            return format!(
                "one of a few texts is a type with a name, declared at the top of a file: `type Kind = \"new\" | \"known\"`, then `{w}: Kind = task ...` or `let {w}: Kind = ...`"
            );
        }
        let mut n = 3;
        while n < 40 && !matches!(self.peek_n(n), Tok::Sym("=" | "{" | "}" | ":") | Tok::Eof) {
            n += 1;
        }
        if matches!(self.peek_n(n), Tok::Sym("=")) {
            let Tok::Ident(ty) = self.peek_n(2) else {
                return a_step();
            };
            if let Tok::Ident(k) = self.peek_n(n + 1) {
                if matches!(
                    k.as_str(),
                    "race" | "for" | "repeat" | "if" | "match" | "try" | "hold"
                ) {
                    return untyped(w, k);
                }
            }
            return format!(
                "a value is named with `let`: `let {w}: {ty} = ...` (without it, `{w}: {ty} = task ...` names what a task hands in)"
            );
        }
        let known = match w {
            "id" | "name" | "fn" | "function" => ": it is known by the name after `workflow`",
            _ => "",
        };
        format!("`{w}:` is no setting of a workflow, and no step{known}")
    }

    /// A setting of a task under the name another tool gives it.
    #[cold]
    #[inline(never)]
    pub(super) fn a_setting_meant(&self) -> Option<String> {
        let Tok::Ident(w) = self.peek() else {
            return None;
        };
        if !matches!(self.peek_n(1), Tok::Sym(":")) {
            return None;
        }
        let meant = match w.as_str() {
            "instructions" | "instruction" | "description" | "ask" | "question" | "message"
            | "input" => "what a model is asked is the task's `goal: \"...\"`",
            "agent" | "agents" | "performed_by" => "a task names who does it with `by: writer`",
            "model" | "temperature" | "max_tokens" | "provider" => {
                "the model and how it is asked are settings of an `agent`, which the task names: `by: writer`"
            }
            "output" | "output_schema" | "schema" | "response_format" | "returns" | "expected_output" => {
                "what a task hands in stands after its name: `task draft -> reply: Reply { ... }`"
            }
            "retry" | "retries" | "max_retries" => {
                "a task is tried again from its `on fail { retry 2 }`"
            }
            "guardrail" | "guardrails" | "validate" | "check" | "assert" => {
                "an answer is held to a condition with `ensure reply.words < 80 else \"under 80 words\"`"
            }
            "tool" => "the tools of a task are `tools: [search, fetch]`",
            "handoff" | "hand_off" | "transfer_to" | "transfer" => {
                "whom it may go to while it is done is `handoffs: [billing, tech] up to 4`"
            }
            "participants" | "group" | "talk" | "debate" => {
                "agents that say their words, the task's own agent leading, are `speakers: [critic, writer] up to 10`, and a role among them is a person"
            }
            "moderator" | "chair" | "manager" | "leader" | "led" => {
                "the task's own agent leads those who speak in it; a person does with `speakers: [critic, writer] up to 10 led by editor`, where `editor` is a role"
            }
            _ => return None,
        };
        Some(format!("there is no `{w}:` in a task: {meant}"))
    }

    /// `repeat { ... }`, `repeat 3 times { ... }`: how many times, or until
    /// when, is said first.
    #[cold]
    #[inline(never)]
    pub(super) fn no_end<T>(&self) -> PResult<T> {
        match self.peek() {
            Tok::Int(n) => self.stop(&format!(
                "to do something {n} times: `for i in range(1, {n}) {{ ... }}`; `repeat up to {n} until done {{ ... }}` goes round until a condition holds, {n} times at the most"
            )),
            Tok::Ident(w) if w == "while" => self.stop(
                "`repeat` goes round until something holds, not while it does: `repeat until done { ... }`",
            ),
            Tok::Sym("{") => self.stop(
                "a `repeat` says when it ends: `repeat until done { ... }`, where `done` is named in it; with a ceiling, `repeat up to 5 until done { ... }`",
            ),
            _ => self.expected("expected `until`"),
        }
    }

    fn no_change(&self, name: &str) -> String {
        format!("`{name}` keeps the value it was given: `let next = {name} + 1` names another")
    }

    /// `say (a + b).join(", ")`: the brackets are a part of the value said,
    /// and not around all of it, as a function's would be.
    pub(super) fn said_of_brackets(&self) -> bool {
        let mut depth = 0;
        for t in &self.toks[self.pos + 1..] {
            match t.tok {
                Tok::Sym("(") => depth += 1,
                Tok::Sym(")") => depth -= 1,
                Tok::Eof => return false,
                _ => {}
            }
            if depth == 0 {
                let n = self.toks.iter().position(|x| std::ptr::eq(x, t));
                let after = n.and_then(|n| self.toks.get(n + 1)).map(|t| &t.tok);
                return matches!(after, Some(Tok::Sym("." | "+" | "-" | "*" | "/" | "??")));
            }
        }
        false
    }

    /// The type of a value whose first word says it: `"a"`, `3`, `["a"]`.
    pub(super) fn plainly_a(&self) -> Option<&'static str> {
        let of = |t: &Tok| match t {
            Tok::Str(_) => Some("Text"),
            Tok::Int(_) => Some("Int"),
            Tok::Dec(_) => Some("Number"),
            Tok::Ident(w) if w == "true" || w == "false" => Some("Bool"),
            _ => None,
        };
        match (self.peek(), of(self.peek_n(1))) {
            (Tok::Sym("["), Some("Text")) => Some("List<Text>"),
            (Tok::Sym("["), Some("Int")) => Some("List<Int>"),
            (Tok::Sym("["), Some("Number")) => Some("List<Number>"),
            // A number with a unit (`3d`, `5 USD`) is of another type.
            (Tok::Int(_), _) if matches!(self.peek_n(1), Tok::Ident(w) if w.chars().all(char::is_uppercase)) => {
                None
            }
            (t, _) => of(t),
        }
    }

    /// The token being read, as the source writes it: in a module, a name is
    /// read by its full path.
    pub(super) fn written(&self) -> &str {
        let t = &self.toks[self.pos];
        &self.src[t.start..t.end]
    }

    /// The first thing a workflow of this file says it takes.
    pub(super) fn first_input(&self, name: &str) -> Option<&str> {
        self.toks.windows(4).find_map(|t| {
            let [kind, of, open, first] = t else {
                return None;
            };
            let is = |t: &Tok, w: &str| matches!(t, Tok::Ident(k) if k == w);
            let one = (is(&kind.tok, "workflow") || is(&kind.tok, "tool")) && is(&of.tok, name);
            match (&open.tok, &first.tok) {
                (Tok::Sym("("), Tok::Ident(input)) if one => Some(input.as_str()),
                _ => None,
            }
        })
    }

    /// The word this file declares the name being read with (`task`, `fn`).
    fn declared_as(&self) -> Option<&str> {
        self.toks
            .windows(2)
            .find_map(|t| match (&t[0].tok, &t[1].tok) {
                (Tok::Ident(k), n)
                    if n == self.peek()
                        && matches!(k.as_str(), "task" | "workflow" | "fn" | "rule") =>
                {
                    Some(k.as_str())
                }
                _ => None,
            })
    }

    /// `welcome(name)` on a line of its own: how what it names is played.
    fn a_call(&self, name: &str) -> String {
        match self.declared_as() {
            Some("task" | "workflow") => {
                format!("`{name}(...)` is played by `run`: `run {name}(...) -> result`")
            }
            Some(_) => {
                format!("`{name}(...)` gives a value, and is not a step: `let result = {name}(...)`")
            }
            None => format!("`{name}(...)` is not a step: `run {name}(...) -> result` plays a task or a workflow, `call {name}(...) -> result: Type` a tool, and `let result = {name}(...)` names what an `fn` gives"),
        }
    }

    /// `require paid else wait timeout 3d`, read up to the `timeout`.
    fn a_wait_of_require(&self) -> bool {
        let before = |n: usize| self.pos.checked_sub(n).map(|i| &self.toks[i].tok);
        matches!(before(1), Some(Tok::Ident(w)) if w == "wait")
            && matches!(before(2), Some(Tok::Ident(w)) if w == "else")
    }

    /// Refuses a word that stands for no value where one is read: how what
    /// it was written for is said, or that the line above is not finished.
    /// Only words no program can name something with: `function` and `lambda`
    /// may be an `fn` of its own. It answers with nothing larger than an
    /// error: it is asked at each value of a value, on whatever stack is left.
    #[inline(never)]
    pub(super) fn a_value_can_begin(&self) -> PResult<()> {
        let Tok::Ident(w) = self.peek() else {
            return Ok(());
        };
        let next = self.peek_n(1);
        match w.as_str() {
            "not" => self.stop("`not` is written `!`, as in `!done`"),
            "and" => self.stop("`and` is written `&&`"),
            "fn" if matches!(next, Tok::Sym("(")) => self.no_lambda(w),
            "return" | "yield" | "let" | "else" => self.no_value(),
            // `let x =`, and `say "hello"` on the next line.
            _ if crate::names::NOT_A_VALUE.contains(&w.as_str())
                && self.pos > 0
                && self.toks[self.pos - 1].line < self.toks[self.pos].line
                && self.toks[(self.pos + 1).min(self.toks.len() - 1)].line
                    == self.toks[self.pos].line
                && matches!(next, Tok::Ident(_) | Tok::Str(_)) =>
            {
                self.no_value()
            }
            _ => Ok(()),
        }
    }

    /// `fn(x) { x + 1 }`, `lambda x: x + 1`: what is made of each item.
    pub(super) fn no_lambda<T>(&self, word: &str) -> PResult<T> {
        self.stop(&format!(
            "`{word}` stands for no value: what is made of each item is written `x => ...`, as in `xs.map(x => x + 1)`"
        ))
    }

    /// What a block hands on, given a name where a task's result has its own.
    #[cold]
    #[inline(never)]
    pub(super) fn name_first<T>(&self) -> PResult<T> {
        self.stop("what a block hands on is named before it: `all = for x in xs { ... }`, `best = repeat up to 3 until ... { ... }`")
    }

    /// Where a file was to declare something and something else is there.
    #[cold]
    #[inline(never)]
    pub(super) fn no_item<T>(&self) -> PResult<T> {
        const EXPECTED: &str = "expected a declaration: `use`, `import`, `let`, `type`, `enum`, `trait`, `impl`, `fn`, `rule`, `agent`, `team`, `people`, `tools`, `api`, `handlers`, `signal`, `webhook`, `events`, `failures`, `queue`, `memory`, `notes`, `knowledge`, `lock`, `policy`, `task`, `workflow`, `main`, `test`, `eval`, `program`, `package` or `zone`";
        let w = match self.peek() {
            Tok::Ident(_) => self.written(),
            Tok::Sym("/") if matches!(self.peek_n(1), Tok::Sym("*")) => {
                return self.stop(NO_COMMENT_BLOCK)
            }
            _ => return self.expected(EXPECTED),
        };
        let meant = match w {
            "def" | "function" | "func" | "fun" => {
                format!("`{w}` is written `fn`: `fn twice(n: Int) -> Int {{ n * 2 }}`")
            }
            "class" | "struct" | "interface" | "record" => format!(
                "`{w}` is written `type`: `type Lead {{ name: Text }}`, with its methods in `impl Lead {{ ... }}`"
            ),
            "var" | "val" | "const" => format!(
                "there is no `{w}`: a value for the whole file is an `fn` that takes nothing, `fn most() -> Int {{ 30 }}`"
            ),
            // `signal lit: Light from "kafka://host/topic"`
            "from" if matches!(self.peek_n(1), Tok::Str(_)) => "what comes from elsewhere is sent to the server, which says the signal: `POST /signals`, or a workflow with a `route` or a `webhook` that says `emit` of it. A program reads no broker's topic itself: what does (a small bridge, or the broker's own push to an address) sends each message on".into(),
            "from" | "include" | "require" | "using" => format!(
                "there is no `{w}`: every `.leash` file of the program's folder is read with it, and what `tasks/email.leash` makes public is `tasks::email::send`"
            ),
            "pub" | "export" => format!("`{w}` is written `public`"),
            "signal" => "a signal is named by a word, and says what it carries: `signal message_received: Message`".into(),
            "queue" => "a queue says what its items are and by which of their fields: `queue jobs: Job by id`, `Job` being a `type`".into(),
            "memory" => "a memory says what it holds and by which of its fields: `memory cases: Case by id`, `Case` being a `type`".into(),
            "expose" => "`expose` stands inside the workflow it opens: `workflow hello(name: Text) -> Text { expose \"/hello\" as owner { describe: \"...\" }  ... }`".into(),
            "route" => "`route` stands inside the workflow it opens: `workflow hello(name: Text) -> Text { route get \"/hello/{name}\" as owner { open: yes }  ... }`".into(),
            "page" => "a page is what a workflow's `expose` or `route` shows: `workflow hello(name: Text) -> Text { expose \"/hello\" as owner { page: yes }  ... }`".into(),
            "access" | "limits" | "shows" | "one" => format!(
                "`{w}` is a setting of a workflow, and stands among its first lines: `main {{ {w} ... }}`"
            ),
            "schedule" | "every" | "on" => format!(
                "`{w}` stands inside the workflow it begins, among its first lines: `main {{ {w} ... }}`"
            ),
            "tool" | "mcp" => "a tool stands in a set, which says where it is reached: `tools shop { url: SHOP_URL  tool refund(id: Text) -> Text once \"Gives money back\" }`".into(),
            "swarm" | "crew" | "handoff" | "handoffs" | "speakers" | "supervisor" | "group" => format!(
                "there is no `{w}`: agents that do a task together are named in it, `handoffs: [billing, tech]` where whoever has it goes on with it, `speakers: [critic, writer]` where the task's own agent leads a talk, or a person does, `led by editor`"
            ),
            "team" if matches!(self.peek_n(1), Tok::Ident(_)) => "a program has one `team`, and it has no name: `team { goal: \"...\"  metric begun: Int = 0 }`".into(),
            "grpc" | "service" | "client" | "rest" | "http" => format!(
                "`{w}` is written `api`: a service that is asked over HTTP or gRPC, and the tools it gives: `api shop {{ url: SHOP_URL  key: SHOP_KEY  tool stock(id: Text) -> Int get \"/stock/{{id}}\" \"What is left\" }}` (`leash tools add` writes one from its `.proto` or its OpenAPI document)"
            ),
            "mutex" | "rwlock" | "semaphore" => format!(
                "`{w}` is written `lock`: `lock account(id: Text)`, or `lock gpu at most 2`, held in a workflow by `hold account(id) {{ ... }}`"
            ),
            _ if STEPS.contains(&w) && !ITEMS.contains(&w) => format!(
                "`{w}` is a step, and stands in a workflow: `main {{ {w} ... }}`. If it does, a `}}` above closed the workflow too soon"
            ),
            _ if matches!(self.peek_n(1), Tok::Sym("(")) && !ITEMS.contains(&w) => format!(
                "`{w}(...)` is a workflow or a function, and says which: `workflow {w}(name: Text) -> Text {{ ... }}`, `fn {w}(n: Int) -> Int {{ ... }}`. Only `main(...)` stands alone"
            ),
            _ => return self.expected(&format!("{EXPECTED}{}", slip(w, &ITEMS))),
        };
        self.stop(&meant)
    }
}

fn a_step() -> String {
    "expected a step (`task`, `call`, `let`, `say`, `run`, `ask`, `for`, `if`, `repeat`, `parallel`, `ensure`, `return`, ...)".into()
}

/// " (did you mean `return`?)", for a word long enough that a letter or two
/// apart is no chance.
fn slip(word: &str, known: &[&str]) -> String {
    if word.chars().count() < 4 {
        return String::new();
    }
    crate::check::near(word, known.iter().copied())
}

fn closes(open: &Tok) -> Option<&'static str> {
    match open {
        Tok::Sym("(") => Some(")"),
        Tok::Sym("[") => Some("]"),
        Tok::Sym("{") => Some("}"),
        _ => None,
    }
}

/// The brackets left open where the text is read up to `until`, the last
/// one opened at the end. Where the text itself ends there, that one is the
/// brace someone forgot: one below which a `}` stands further left than the
/// line that opened it closed the brace above it instead. The text is read
/// again, for the parser takes tokens out of its own and puts some in.
fn open_at(src: &str, until: usize) -> Vec<Token> {
    let Ok(toks) = lex(src) else {
        return vec![];
    };
    let margin = |t: &Token| {
        let row = &src[src[..t.start].rfind('\n').map_or(0, |i| i + 1)..];
        row.len() - row.trim_start_matches([' ', '\t']).len()
    };
    let mut open: Vec<Token> = vec![];
    let mut forgotten: Option<Token> = None;
    let mut row = 0;
    for t in toks.iter().take_while(|t| t.start < until) {
        if closes(&t.tok).is_some() {
            open.push(t.clone());
        } else if let Some(last) = open.last().filter(|o| closes(&o.tok) == sym_of(&t.tok)) {
            if t.line > row && margin(t) < margin(last) && forgotten.is_none() {
                forgotten = Some(last.clone());
            }
            open.pop();
        }
        row = t.line;
    }
    if until >= src.len() && !open.is_empty() {
        open.extend(forgotten);
    }
    open
}

fn sym_of(t: &Tok) -> Option<&'static str> {
    match t {
        Tok::Sym(s) => Some(s),
        _ => None,
    }
}
