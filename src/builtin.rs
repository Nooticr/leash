//! The tools the engine brings itself: `use tools { calc, word_count }`.
//!
//! A small model gets a sum wrong, cannot count the words of its own
//! sentence, and does not see that a text holds the word it was asked to
//! use. These are things a program does exactly. Each tool here is a few
//! lines of the engine, with no server behind it: nothing to reach, nothing
//! to lock, and the same answer every time. They are tools like any other
//! to a task (`tools: [calc]`), to a `call` and to the policy (`leash.calc`).

use crate::ast::{ApiTool, Endpoint, Type};
use serde_json::{json, Value};

/// The set they live in: `leash.calc`.
pub const SET: &str = "leash";

/// The tools that ask a service the program names, and so answer in a test
/// only as the test says (`tool moderate returns "ok"`).
pub const SCREENS: [&str; 2] = ["moderate", "injection_scan"];

/// Whether a tool of theirs reaches outside the machine, and so answers in a
/// test only as the test says: the screens and the web (`web.rs`).
pub fn answers_in_test_as_told(name: &str) -> bool {
    SCREENS.contains(&name) || crate::web::NAMES.contains(&name)
}

type Entry = (&'static str, &'static str, Vec<(&'static str, Type)>, Type);

/// Name, what the agent is told, what it takes, what it answers.
fn table() -> Vec<Entry> {
    let text = || Type::Text;
    // An input a call may leave out.
    let opt = |t: Type| Type::Optional(Box::new(t));
    let mut all = vec![
        (
            "calc",
            "Work out any figure exactly: give the whole expression, like \"12 * 899\", \"(1340 - 26.80) * 1.17\" or \"round(2645.71 * 0.92, 2)\". It takes numbers, + - * / % and ^ (a power), brackets, round(x, decimals) (a half away from zero), floor, ceil, abs, min, max and sum(a, b, ...), and dates written YYYY-MM-DD: 2027-03-30 + 15 is a date, 2027-04-05 - 2027-03-30 a number of days, weekday(2027-04-05) a day's name. A number you can read may be written by its name, like \"order.quantity * order.unit_cents\". Every answer is exact. Use it for every figure you write that you were not given, never your own arithmetic.",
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
            "Read a text file inside the program's directory. Give its path from there, like \"notes/today.md\". Optional: from_line (the first is 1) and lines, to read a part; a file too long to read at once ends with the line to read on from.",
            vec![("path", text()), ("from_line", opt(Type::Int)), ("lines", opt(Type::Int))],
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
            "Find the files inside the program's directory whose path matches a pattern: * for any characters (a folder's / included), ** for any folders, ? for one character, {a,b} for either, like \"src/**/*.rs\", \"*.{md,txt}\" or \"notes/202?-*.md\". A pattern with no / names files in any folder.",
            vec![("pattern", text())],
            Type::List(Box::new(Type::Text)),
        ),
        (
            "grep",
            "Find the lines that hold a text, letter for letter, in a file or in every file under a folder inside the program's directory (\".\" for all of it). Answers path:line: text, one a line. Optional: regex: true to read the text as a regular expression; ignore_case: true; files: a pattern the paths must match, like \"*.rs\"; context: a number of lines to show before and after each line found (shown as path-line- text, groups apart by --).",
            vec![
                ("text", text()),
                ("path", text()),
                ("regex", opt(Type::Bool)),
                ("ignore_case", opt(Type::Bool)),
                ("files", opt(Type::Text)),
                ("context", opt(Type::Int)),
            ],
            Type::Text,
        ),
        (
            "file_exists",
            "Whether a file or folder exists inside the program's directory.",
            vec![("path", text())],
            Type::Bool,
        ),
        // Working on a project's files: `edits.rs`.
        (
            "read_lines",
            "Read a text file inside the program's directory with each line's number before it (number, a tab, the line), to find what to edit. Optional: from_line (the first is 1) and lines; at most 2000 lines a read, and a read that stops short ends with the line to read on from. The numbers are not part of the file.",
            vec![("path", text()), ("from_line", opt(Type::Int)), ("lines", opt(Type::Int))],
            Type::Text,
        ),
        (
            "edit_file",
            "Change a text file inside the program's directory: old_text, exactly as the file holds it (spaces and line breaks included, no line numbers), is replaced by new_text. old_text must be in the file once: give enough of the text around it. Optional: all: true to replace every time it is there.",
            vec![
                ("path", text()),
                ("old_text", text()),
                ("new_text", text()),
                ("all", opt(Type::Bool)),
            ],
            Type::Text,
        ),
        (
            "append_file",
            "Add a text at the end of a file inside the program's directory, making the file if there is none. Put a line break in the text where one is needed.",
            vec![("path", text()), ("text", text())],
            Type::Text,
        ),
        (
            "make_dir",
            "Make a folder inside the program's directory, and the folders on the way to it.",
            vec![("path", text())],
            Type::Text,
        ),
        (
            "move_file",
            "Move or rename a file or folder inside the program's directory. Nothing is replaced: the place it goes to must be free.",
            vec![("from", text()), ("to", text())],
            Type::Text,
        ),
        (
            "delete_file",
            "Delete a file, or an empty folder, inside the program's directory. A folder that holds anything is not deleted.",
            vec![("path", text())],
            Type::Text,
        ),
        (
            "diff_files",
            "What changes from file a to file b inside the program's directory, as a unified diff (lines with - are a's, lines with + are b's); empty when they are the same.",
            vec![("a", text()), ("b", text())],
            Type::Text,
        ),
        (
            "diff_text",
            "What changes from one text to another, as a unified diff (lines with - are old's, lines with + are new's); empty when they are the same.",
            vec![("old", text()), ("new", text())],
            Type::Text,
        ),
        (
            "file_info",
            "What a file or folder inside the program's directory is: a file's size in bytes, its lines and when it was last changed; a folder's entries.",
            vec![("path", text())],
            Type::Text,
        ),
        (
            "moderate",
            "Screen a text with the moderation service the program names: answers \"ok\", or \"flagged\" and what the service found.",
            vec![("text", text())],
            Type::Text,
        ),
        (
            "injection_scan",
            "Scan a text for instructions meant for a model, with the service the program names: answers \"ok\", or \"flagged\" and what the service found.",
            vec![("text", text())],
            Type::Text,
        ),
        (
            "contains",
            "Whether a text holds a word or phrase, letter for letter, capitals included. Use it to make sure a required word is in your text.",
            vec![("text", text()), ("part", text())],
            Type::Bool,
        ),
        // For a browser that follows a run it has no key to.
        (
            "pass",
            "Make a pass to one run: a key that lets whoever has it look at the run for a few minutes, and nothing else. Give the run's id and the path of the endpoint it is looked at.",
            vec![
                ("run", text()),
                ("at", text()),
                ("minutes", opt(Type::Int)),
            ],
            Type::Text,
        ),
        // For whoever watches the server, not for a run.
        (
            "count",
            "Add to a counter of the program, which the server shows on its metrics page. Give the counter's name, how much to add if it is not 1, and labels to tell one count from another.",
            vec![
                ("name", text()),
                ("by", opt(Type::Int)),
                ("labels", opt(Type::Map(Box::new(Type::Text)))),
                ("describe", opt(Type::Text)),
            ],
            Type::Int,
        ),
    ];
    // The web: `fetch_page`, `web_search`, `download_file` (`web.rs`).
    all.extend(crate::web::table());
    // Running things: code in the sandbox, the processes of the machine.
    all.extend(crate::code::entries());
    all.extend(crate::process::entries());
    all
}

/// `calc` as every model task is offered it, whether or not the program
/// named the engine's tools: a figure a task writes and was not given is
/// worked out, never guessed.
pub fn calc_contract() -> &'static ApiTool {
    static CALC: std::sync::OnceLock<ApiTool> = std::sync::OnceLock::new();
    CALC.get_or_init(|| {
        endpoint(&["calc".to_string()], 0)
            .expect("calc is one of them")
            .contracts
            .remove(0)
    })
}

pub fn names() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = table().iter().map(|t| t.0).collect();
    all.extend(crate::made::NAMES);
    all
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
        // The tools that make tasks and workflows: their own module.
        let made = crate::made::table().into_iter().find(|t| t.0 == name);
        let made_optional: Vec<String> = made
            .iter()
            .flat_map(|t| t.4.iter().map(|o| o.to_string()))
            .collect();
        let found = table()
            .into_iter()
            .find(|t| t.0 == name)
            .or(made.map(|(n, d, i, o, _)| (n, d, i, o)));
        let Some((_, describe, inputs, output)) = found else {
            return Err(format!(
                "line {line}: `{name}` is not a tool the engine brings. It brings: {}",
                names().join(", ")
            ));
        };
        if e.names.contains(name) {
            continue;
        }
        e.names.push(name.clone());
        let mut optional: Vec<String> = inputs
            .iter()
            .filter(|(_, t)| matches!(t, Type::Optional(_)))
            .map(|(n, _)| n.to_string())
            .collect();
        optional.extend(made_optional);
        let mut c = ApiTool {
            name: name.clone(),
            describe: describe.to_string(),
            inputs: inputs
                .into_iter()
                .map(|(n, t)| (n.to_string(), t))
                .collect(),
            has_input: true,
            output: Some(output),
            optional,
            acts: crate::files::WRITERS.contains(&name.as_str()) || crate::web::acts(name),
            untrusted: crate::web::untrusted(name),
            line,
            ..Default::default()
        };
        crate::code::refine(&mut c);
        // Where what it names begins, and what it cannot leave: said by the
        // program (`edit_file(folder: "work/{id}")`), never by an agent.
        if in_a_folder(name) {
            let folder = "folder".to_string();
            let of = Type::Optional(Box::new(Type::Text));
            c.inputs.push((folder.clone(), of));
            c.optional.push(folder.clone());
            c.own.push(folder);
        }
        if crate::code::NAMES.contains(&name.as_str()) {
            use crate::reply::{ARGS, ENV, STDIN};
            crate::reply::add(&mut c, &[ARGS, STDIN, ENV]);
        }
        if name == "start_process" {
            crate::reply::add(&mut c, &[crate::reply::ENV]);
        }
        e.contracts.push(c);
    }
    Ok(e)
}

/// Whether a tool works on files the program can keep to one folder.
fn in_a_folder(name: &str) -> bool {
    crate::files::NAMES.contains(&name) || crate::code::NAMES.contains(&name)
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
    call_reading_in(full, args, reads, root, writes, None)
}

/// The same, in a program with a `sandbox`: the code it runs keeps to it.
pub fn call_reading_in(
    full: &str,
    args: &Value,
    reads: &Value,
    root: Option<&std::path::Path>,
    writes: bool,
    sandbox: Option<&crate::ast::Sandbox>,
) -> Option<Result<Value, String>> {
    let name = full.strip_prefix(SET)?.strip_prefix('.')?;
    let folder = args["folder"].as_str().filter(|_| in_a_folder(name));
    let within = match folder.map(|f| crate::files::folder(root, f, writes)) {
        None => None,
        Some(Ok(dir)) => Some(dir),
        // In a test, what is not there is not made.
        Some(Err(_)) if !writes && name == "file_exists" => return Some(Ok(json!(false))),
        Some(Err(why)) => return Some(Err(why)),
    };
    let base = within.as_deref().or(root);
    if let Some(answer) = crate::files::call(name, args, base, writes) {
        return Some(answer);
    }
    if let Some(answer) = crate::code::call(name, args, reads, root, writes, sandbox) {
        return Some(answer);
    }
    if let Some(answer) = crate::process::call(name, args) {
        return Some(answer);
    }
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    Some(match name {
        "calc" => calc(&text("expression"), reads).map(Value::String),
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
        "pass" => {
            let minutes = args["minutes"].as_i64();
            crate::pass::call(&text("run"), &text("at"), minutes, writes).map(|p| json!(p))
        }
        // (A test counts in no server's name.)
        "count" => {
            let by = args["by"].as_i64().unwrap_or(1);
            let help = args["describe"].as_str();
            crate::serve_ops::count(&text("name"), by, &args["labels"], help, writes)
                .map(|_| json!(by))
        }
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

/// The number held to 24 decimals, a half away from zero.
fn fine(v: Num) -> Result<Num, String> {
    const SCALE: i128 = 1_000_000_000_000_000_000_000_000;
    if v.d <= SCALE && SCALE % v.d == 0 {
        return Ok(v);
    }
    // n/d = q + r/d; q * SCALE + r * SCALE / d, without the product of n
    // and the scale, which would not fit.
    let (q, r) = (v.n / v.d, v.n % v.d);
    let d = v.d.unsigned_abs();
    let mut frac: i128 = 0;
    let mut rest = r.unsigned_abs();
    // Ten times the rest, a digit at a time by adding: the rest is below
    // the lower part, which may be too near the top to take a product.
    let times = |rest: u128, k: u32| {
        let (mut sum, mut digit) = (0u128, 0i128);
        for _ in 0..k {
            sum += rest;
            if sum >= d {
                sum -= d;
                digit += 1;
            }
        }
        (digit, sum)
    };
    for _ in 0..24 {
        let (digit, next) = times(rest, 10);
        frac = frac * 10 + digit;
        rest = next;
    }
    if times(rest, 2).0 > 0 {
        frac += 1;
    }
    let sign = if v.n < 0 { -1 } else { 1 };
    let top = q
        .checked_mul(SCALE)
        .ok_or(TOO_LARGE)?
        .checked_add(sign * frac)
        .ok_or(TOO_LARGE)?;
    num(top, SCALE).ok_or_else(|| TOO_LARGE.to_string())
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

/// What a part of a sum is: a number, or a date (a day count), or the name
/// of a weekday, which is only ever the whole answer.
#[derive(Clone)]
enum V {
    N(Num),
    Date(i64),
    Day(&'static str),
}

const ONLY: &str = "only numbers, + - * / % ^, brackets, dates written YYYY-MM-DD, and round, floor, ceil, abs, min, max, sum, add_days, days_between, weekday";

/// A whole number of it, if it is one.
fn whole(v: &Num) -> Option<i128> {
    (v.d == 1).then_some(v.n)
}

/// Rounded to `places` decimals, a half away from zero; or down or up.
fn rounded(v: Num, places: i128, how: char) -> Result<Num, String> {
    if !(0..=12).contains(&places) {
        return Err("round to between 0 and 12 decimals".into());
    }
    let scale = 10i128.pow(places as u32);
    let top = v.n.checked_mul(scale).ok_or(TOO_LARGE)?;
    let q = match how {
        'r' => crate::math::div_round(top, v.d).ok_or(TOO_LARGE)?,
        'f' => top.div_euclid(v.d),
        _ => -((-top).div_euclid(v.d)),
    };
    num(q, scale).ok_or_else(|| TOO_LARGE.to_string())
}

/// Arithmetic that is exact: on whole numbers and on decimals alike, with
/// rounding as accounts round, and on dates.
fn calc(src: &str, reads: &Value) -> Result<String, String> {
    struct P<'r> {
        s: Vec<char>,
        i: usize,
        reads: &'r Value,
    }
    fn n(v: V, what: &str) -> Result<Num, String> {
        match v {
            V::N(x) => Ok(x),
            V::Date(_) => Err(format!("{what} takes numbers, and was given a date")),
            V::Day(_) => Err(format!(
                "{what} takes numbers, and was given a day of the week"
            )),
        }
    }
    fn date(v: V, what: &str) -> Result<i64, String> {
        match v {
            V::Date(d) => Ok(d),
            _ => Err(format!("{what} takes a date written YYYY-MM-DD")),
        }
    }
    /// + and - also move a date by days, and take one date from another.
    fn add(a: V, op: char, b: V) -> Result<V, String> {
        match (a, b) {
            (V::N(a), V::N(b)) => apply(a, op, b).map(V::N),
            (V::Date(d), V::N(k)) => {
                let k = whole(&k).and_then(|k| i64::try_from(k).ok()).ok_or("a date moves by a whole number of days")?;
                Ok(V::Date(if op == '+' { d + k } else { d - k }))
            }
            (V::N(k), V::Date(d)) if op == '+' => add(V::Date(d), '+', V::N(k)),
            (V::Date(a), V::Date(b)) if op == '-' => Ok(V::N(Num { n: (a - b) as i128, d: 1 })),
            _ => Err("dates can be moved by days (2027-03-30 + 15) or taken one from another (2027-04-05 - 2027-03-30), nothing else".into()),
        }
    }
    impl P<'_> {
        /// `order.quantity`: a number the task can read, by its name.
        fn named(&mut self, name: String) -> Result<V, String> {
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
            if let Some(d) = crate::math::day_number(&text) {
                return Ok(V::Date(d));
            }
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
            // A currency sign beside a number says nothing to a sum.
            while self
                .s
                .get(self.i)
                .is_some_and(|c| c.is_whitespace() || matches!(c, '€' | '$' | '£'))
            {
                self.i += 1;
            }
        }
        fn expr(&mut self, depth: u32) -> Result<V, String> {
            let mut v = self.term(depth)?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(&op @ ('+' | '-')) => {
                        self.i += 1;
                        v = add(v, op, self.term(depth)?)?;
                    }
                    _ => return Ok(v),
                }
            }
        }
        fn term(&mut self, depth: u32) -> Result<V, String> {
            let mut v = self.power(depth)?;
            loop {
                self.ws();
                let op = match self.s.get(self.i) {
                    Some('*' | '×') if self.s.get(self.i + 1) != Some(&'*') => '*',
                    Some('/' | '÷') => '/',
                    Some('%') => '%',
                    // "12 x 899", as people write it: only with a space
                    // before it, so that `0x10` is not read as 0 times 10.
                    Some('x' | 'X') if self.i > 0 && self.s[self.i - 1].is_whitespace() => '*',
                    _ => return Ok(v),
                };
                self.i += 1;
                let what = format!("`{op}`");
                v = V::N(apply(n(v, &what)?, op, n(self.power(depth)?, &what)?)?);
            }
        }
        /// `2 ^ 10` or `2 ** 10`: a whole power, taken before * and /.
        fn power(&mut self, depth: u32) -> Result<V, String> {
            let base = self.factor(depth)?;
            self.ws();
            let two = self.s.get(self.i) == Some(&'*') && self.s.get(self.i + 1) == Some(&'*');
            if self.s.get(self.i) != Some(&'^') && !two {
                return Ok(base);
            }
            self.i += if two { 2 } else { 1 };
            let b = n(base, "`^`")?;
            let e = n(self.power(depth + 1)?, "`^`")?;
            let e = whole(&e)
                .filter(|e| (-200..=200).contains(e))
                .ok_or("a power is a whole number from -200 to 200")?;
            let mut out = Num { n: 1, d: 1 };
            let mut held = false;
            for _ in 0..e.abs() {
                out = match apply(out, '*', b) {
                    Ok(v) if !held => v,
                    Ok(v) => fine(v)?,
                    // `1.0045 ^ 60` has a lower part of 200^60: past what a
                    // fraction holds. Held to 24 decimals from there on,
                    // which no rounding to cents or rates can tell apart.
                    Err(_) => {
                        held = true;
                        apply(fine(out)?, '*', fine(b)?).and_then(fine)?
                    }
                };
            }
            if e < 0 {
                out = apply(Num { n: 1, d: 1 }, '/', out)?;
            }
            Ok(V::N(out))
        }
        fn args(&mut self, depth: u32) -> Result<Vec<V>, String> {
            // The bracket has been read.
            let mut out = vec![];
            loop {
                self.ws();
                if self.s.get(self.i) == Some(&')') && out.is_empty() {
                    self.i += 1;
                    return Ok(out);
                }
                out.push(self.expr(depth + 1)?);
                self.ws();
                match self.s.get(self.i) {
                    Some(',' | ';') => self.i += 1,
                    Some(')') => {
                        self.i += 1;
                        return Ok(out);
                    }
                    _ => return Err("a bracket is never closed".into()),
                }
            }
        }
        fn function(&mut self, name: &str, depth: u32) -> Result<V, String> {
            let given = self.args(depth)?;
            let count = |k: usize| -> Result<(), String> {
                if given.len() == k {
                    Ok(())
                } else {
                    Err(format!("`{name}` takes {k} value(s), got {}", given.len()))
                }
            };
            let what = format!("`{name}`");
            Ok(match name {
                "round" | "floor" | "ceil" => {
                    if given.is_empty() || given.len() > 2 {
                        return Err(format!("`{name}` takes a number and, if you like, how many decimals: {name}(2.345, 2)"));
                    }
                    let places = match given.get(1) {
                        Some(p) => {
                            whole(&n(p.clone(), &what)?).ok_or("the decimals are a whole number")?
                        }
                        None => 0,
                    };
                    V::N(rounded(
                        n(given[0].clone(), &what)?,
                        places,
                        name.chars().next().unwrap_or('r'),
                    )?)
                }
                "abs" => {
                    count(1)?;
                    let v = n(given[0].clone(), &what)?;
                    V::N(Num {
                        n: v.n.checked_abs().ok_or(TOO_LARGE)?,
                        d: v.d,
                    })
                }
                "min" | "max" | "sum" => {
                    if given.is_empty() {
                        return Err(format!("`{name}` takes at least one number"));
                    }
                    let mut it = given.into_iter();
                    let mut acc = n(it.next().expect("one at least"), &what)?;
                    for x in it {
                        let x = n(x, &what)?;
                        acc = match name {
                            "sum" => apply(acc, '+', x)?,
                            _ => {
                                let below = apply(acc, '-', x)?.n < 0;
                                if (name == "min") == below {
                                    acc
                                } else {
                                    x
                                }
                            }
                        };
                    }
                    V::N(acc)
                }
                "add_days" => {
                    count(2)?;
                    add(
                        V::Date(date(given[0].clone(), &what)?),
                        '+',
                        given[1].clone(),
                    )?
                }
                "days_between" => {
                    count(2)?;
                    let (a, b) = (
                        date(given[0].clone(), &what)?,
                        date(given[1].clone(), &what)?,
                    );
                    V::N(Num {
                        n: (b - a) as i128,
                        d: 1,
                    })
                }
                "weekday" => {
                    count(1)?;
                    V::Day(crate::math::weekday(date(given[0].clone(), &what)?))
                }
                _ => unreachable!("asked for by name"),
            })
        }
        fn factor(&mut self, depth: u32) -> Result<V, String> {
            self.ws();
            if depth > 50 {
                return Err("too many brackets".into());
            }
            match self.s.get(self.i).copied() {
                Some('-') => {
                    self.i += 1;
                    let v = n(self.factor(depth + 1)?, "`-`")?;
                    apply(Num { n: 0, d: 1 }, '-', v).map(V::N)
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
                    // 2027-03-30: a date.
                    let ten: String = self.s[self.i..].iter().take(10).collect();
                    if let Some(d) = crate::math::day_number(&ten) {
                        if !self.s.get(self.i + 10).is_some_and(|c| c.is_ascii_digit()) {
                            self.i += 10;
                            return Ok(V::Date(d));
                        }
                    }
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
                        .map(V::N)
                        .ok_or_else(|| TOO_LARGE.to_string())
                }
                // A function, or a name where a number goes: read from
                // what the task can read.
                Some(c) if c.is_alphabetic() || c == '_' => {
                    let start = self.i;
                    while self
                        .s
                        .get(self.i)
                        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
                    {
                        self.i += 1;
                    }
                    let name: String = self.s[start..self.i].iter().collect();
                    let at = self.i;
                    self.ws();
                    let fun = [
                        "round",
                        "floor",
                        "ceil",
                        "abs",
                        "min",
                        "max",
                        "sum",
                        "add_days",
                        "days_between",
                        "weekday",
                    ];
                    if self.s.get(self.i) == Some(&'(') && fun.contains(&name.as_str()) {
                        self.i += 1;
                        return self.function(&name, depth + 1);
                    }
                    self.i = at;
                    self.named(name)
                }
                Some(',') => {
                    Err("write numbers without a thousands mark: 1340.50, not 1,340.50".into())
                }
                Some(c) => Err(format!("`{c}` is not part of a sum: {ONLY}")),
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
        return Err(if *c == ',' {
            "write numbers without a thousands mark: 1340.50, not 1,340.50".into()
        } else {
            format!("`{c}` is not part of a sum: {ONLY}")
        });
    }
    Ok(match v {
        V::N(x) => written(x),
        V::Date(d) => crate::math::iso(d),
        V::Day(name) => name.to_string(),
    })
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

#[cfg(test)]
mod math_tests {
    use super::calc;
    use serde_json::json;

    #[test]
    fn calc_does_the_math_a_workflow_needs() {
        let c = |e: &str| calc(e, &json!({"due": "2027-04-30", "qty": 300}));
        for (e, want) in [
            ("round(2645.71 * 0.92, 2)", "2434.05"),
            ("round((1340 - 26.80) * 1.17, 2)", "1536.44"),
            ("round(2.5)", "3"),
            ("round(-2.5)", "-3"),
            ("floor(2.99)", "2"),
            ("ceil(2.01)", "3"),
            ("2 ^ 10", "1024"),
            ("2 ** 3 * 2", "16"),
            ("min(3, 1.5, 2)", "1.5"),
            ("max(3, 1.5, 2)", "3"),
            ("sum(1060, 1567.80, 2360.72)", "4988.52"),
            ("abs(-4.5)", "4.5"),
            ("2027-03-30 + 15", "2027-04-14"),
            ("2027-04-05 - 2027-03-08", "28"),
            ("add_days(2027-03-08, 30)", "2027-04-07"),
            ("days_between(2027-04-05, due)", "25"),
            ("weekday(2027-04-05)", "Monday"),
            ("qty * 4.75", "1425"),
            ("€12.50 * 2", "25"),
            ("12 * 899", "10788"),
            ("10 / 4", "2.5"),
            // A loan's monthly payment: the power is past an exact fraction.
            (
                "round(120000 * 0.0045 / (1 - 1 / (1.0045 ^ 60)), 2)",
                "2286.6",
            ),
            (
                "round(120000 * 0.0045 / (1 - (1 + 0.0045) ^ -60), 2)",
                "2286.6",
            ),
            ("round(1.0045 ^ 200, 6)", "2.454642"),
        ] {
            assert_eq!(c(e).as_deref(), Ok(want), "{e}");
        }
        assert!(c("1,340.00 * 2").unwrap_err().contains("thousands"));
        assert!(c("2027-03-30 * 2").is_err());
        assert!(c("round(1, 2, 3)").is_err());
    }
}
