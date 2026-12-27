//! Math the language does itself: exact, in whole numbers, and on dates.
//!
//! A program that handles money, quantities and due dates needs the same
//! few things every time: an amount read out of a text however it was
//! written ("1 060,00 €", "£1,340.00", "CHF 1'250.50"), a division rounded
//! the way accounts round, an amount written back with its decimals, and a
//! date some days after another. Written by hand in each program they are a
//! hundred lines, and a place for mistakes. Here they are functions of the
//! language, and the same ones back the `calc` tool every model task has.
//!
//! Amounts stay whole numbers: 18.50 EUR is 1850 cents, `scaled("18.50",
//! 2)`. Nothing is ever a float, so nothing is ever 0.1 short.

use crate::ast::Type;
use serde_json::Value;

/// Name, what it takes, what it gives, and what it does, in a line.
pub struct Function {
    pub name: &'static str,
    pub params: &'static [(&'static str, Kind)],
    pub gives: Kind,
    pub says: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Int,
    Text,
    MaybeInt,
    MaybeText,
    IntList,
    Rows,
    TextList,
    Bool,
    Money,
    MaybeMoney,
    /// Any value at all.
    Any,
}

impl Kind {
    pub fn ty(self) -> Type {
        match self {
            Kind::Int => Type::Int,
            Kind::Text => Type::Text,
            Kind::MaybeInt => Type::Optional(Box::new(Type::Int)),
            Kind::IntList => Type::List(Box::new(Type::Int)),
            Kind::MaybeText => Type::Optional(Box::new(Type::Text)),
            Kind::Rows => Type::List(Box::new(Type::List(Box::new(Type::Text)))),
            Kind::TextList => Type::List(Box::new(Type::Text)),
            Kind::Bool => Type::Bool,
            Kind::Money => Type::Money,
            Kind::MaybeMoney => Type::Optional(Box::new(Type::Money)),
            Kind::Any => Type::Param("T".into()),
        }
    }
}

use Kind::*;

/// The functions of the language. `range`, `min` and `max` were the first.
pub const FUNCTIONS: &[Function] = &[
    Function { name: "range", params: &[("from", Int), ("to", Int)], gives: IntList, says: "the whole numbers from one to the other, both included" },
    Function { name: "min", params: &[("a", Int), ("b", Int)], gives: Int, says: "the smaller of two numbers" },
    Function { name: "max", params: &[("a", Int), ("b", Int)], gives: Int, says: "the larger of two numbers" },
    Function { name: "abs", params: &[("n", Int)], gives: Int, says: "a number without its sign" },
    Function { name: "pow", params: &[("n", Int), ("exponent", Int)], gives: Int, says: "a number multiplied by itself so many times" },
    Function { name: "div_round", params: &[("a", Int), ("b", Int)], gives: Int, says: "a divided by b, rounded to the nearest whole number, a half away from zero (as accounts round)" },
    Function { name: "scaled", params: &[("text", Text), ("places", Int)], gives: MaybeInt, says: "the number a text writes, times ten to the places: scaled(\"1 060,50 €\", 2) is 106050; none if it writes no number, or one with more decimals than that" },
    Function { name: "decimal", params: &[("n", Int), ("places", Int)], gives: Text, says: "a whole number written with so many decimals: decimal(106050, 2) is \"1060.50\"" },
    Function { name: "grouped", params: &[("n", Int), ("places", Int)], gives: Text, says: "the same, with a comma between thousands: grouped(106050, 2) is \"1,060.50\"" },
    Function { name: "money", params: &[("minor", Int), ("currency", Text)], gives: Money, says: "an amount of money from a count of its currency's smallest unit: money(1850, \"EUR\") is 18.50 EUR, money(1500, \"JPY\") is 1500 JPY; a currency that is not in ISO 4217 stops the run" },
    Function { name: "money_in", params: &[("text", Text), ("currency", Text)], gives: MaybeMoney, says: "the amount a text writes, however it is written, in a currency the program names: money_in(\"1 060,50 €\", \"EUR\") is 1060.50 EUR; none if it writes no amount, or one with more decimals than the currency has" },
    Function { name: "add_days", params: &[("date", Text), ("days", Int)], gives: Text, says: "the date (YYYY-MM-DD) so many days after another; before it, for a number below zero" },
    Function { name: "days_between", params: &[("from", Text), ("to", Text)], gives: Int, says: "how many days from one date (YYYY-MM-DD) to another; below zero when the second comes first" },
    Function { name: "weekday", params: &[("date", Text)], gives: Text, says: "the day of the week of a date (YYYY-MM-DD), in English: \"Monday\"" },
    Function { name: "date_in", params: &[("text", Text)], gives: MaybeText, says: "the first date a text writes, however it is written (\"8 mars 2027\", \"28 March 2027\", \"20.3.2027\", \"03/30/2027\", \"2027-03-08\"), as YYYY-MM-DD; none if it writes none, or only one that could be two dates (05/04/2027)" },
    Function { name: "padded", params: &[("n", Int), ("width", Int)], gives: Text, says: "a whole number written with zeros in front up to a width: padded(7, 3) is \"007\"" },
    Function { name: "json", params: &[("value", Any)], gives: Text, says: "any value written as JSON: a record as an object, a list as an array, a text quoted and escaped" },
    Function { name: "json_at", params: &[("text", Text), ("path", Text)], gives: MaybeText, says: "what a JSON text holds at a path of keys and places (from 1), dot between: json_at(rates, \"to_eur_per_100.USD\") is \"92\"; a text as it is, a number or a yes/no as written, an object or a list as JSON; none if there is nothing there or the text is no JSON" },
    Function { name: "csv_rows", params: &[("text", Text)], gives: Rows, says: "the rows of a CSV text under its header, each a list of its fields (quoted fields read whole, blank lines left out)" },
    Function { name: "csv_header", params: &[("text", Text)], gives: TextList, says: "the names in the first row of a CSV text" },
    Function { name: "labelled", params: &[("text", Text), ("label", Text)], gives: MaybeText, says: "what follows a label and its `:` (or `=`) on the first line that starts with them: labelled(email, \"Received\") reads \"Received: 2027-03-09\" as \"2027-03-09\", and not \"Received by: Ana\"; none if no line does" },
    // The program's people (`people: staff`), by whom each answers to.
    Function { name: "above", params: &[("who", Text)], gives: TextList, says: "whom one of the program's people answers to, by the `under` of each: their own boss first, then that one's, and so on; empty for whoever answers to nobody" },
    Function { name: "under", params: &[("who", Text)], gives: TextList, says: "everybody who answers to one of the program's people, those who do directly first" },
    // Files of the program's directory, read where they are needed.
    Function { name: "read", params: &[("path", Text)], gives: Text, says: "a file of the program's directory as text, given its path from there: a text file as it is, a PDF by the text it shows, a Word .docx by its paragraphs, a workbook (.xlsx, .ods) by the rows of its one sheet, as CSV" },
    Function { name: "read_as", params: &[("path", Text), ("letters", Text)], gives: Text, says: "the same, for a text that may not be in UTF-8: read_as(\"clients.csv\", \"windows-1252\") reads what Excel saved on Windows in Western Europe; one that is good UTF-8 is read as that" },
    Function { name: "sheet", params: &[("path", Text), ("name", Text)], gives: Text, says: "the rows of one sheet of a workbook (.xlsx, .ods), as CSV: `Client.from_csv(sheet(\"book.xlsx\", \"Clients\"))`" },
    Function { name: "sheets", params: &[("path", Text)], gives: TextList, says: "the names of the sheets of a workbook (.xlsx, .ods), in its order" },
    Function { name: "files", params: &[("pattern", Text)], gives: TextList, says: "the paths of the program's files that match a pattern, * for any characters: files(\"data/invoices/*\")" },
    Function { name: "file_exists", params: &[("path", Text)], gives: Bool, says: "whether a file or folder of the program's directory exists" },
    // `T.from_csv(text)`, `T.from_json(text)` and `T.from_xml(text)`, as the parser writes them.
    Function { name: "from_csv", params: &[("type", Text), ("text", Text)], gives: Any, says: "the rows of a CSV text as values of a type, each field from the column of its name: `OrderLine.from_csv(read(\"data/orders.csv\"))`" },
    Function { name: "from_json", params: &[("type", Text), ("text", Text)], gives: Any, says: "a JSON text as a value of a type: `Rates.from_json(json_at(text, \"to_eur_per_100\") ?? \"{}\")`" },
    Function { name: "from_xml", params: &[("type", Text), ("text", Text)], gives: Any, says: "an XML text as a value of a type, each field from the element or the attribute of its name: `Invoice.from_xml(read(\"in/invoice.xml\"))`" },
];

/// The functions that read the program's files, each with the engine's
/// file tool that does it.
pub fn reads_files(name: &str) -> Option<&'static str> {
    match name {
        "read" => Some("read"),
        "read_as" => Some("read_as"),
        "sheet" => Some("sheet"),
        "sheets" => Some("sheets"),
        "files" => Some("find_files"),
        "file_exists" => Some("file_exists"),
        _ => None,
    }
}

pub fn function(name: &str) -> Option<&'static Function> {
    FUNCTIONS.iter().find(|f| f.name == name)
}

/// The first three may not be the name of a `fn` or a rule; the others,
/// which came later, give way to a program's own of the same name.
pub fn reserved(name: &str) -> bool {
    matches!(name, "range" | "min" | "max")
}

/// A function of the language, given its values (held to its types).
pub fn call(name: &str, args: &[Value]) -> Result<Value, String> {
    let f = function(name).ok_or_else(|| format!("no function `{name}`"))?;
    if args.len() != f.params.len() {
        return Err(format!(
            "`{name}` takes {}, got {} value(s)",
            f.params
                .iter()
                .map(|p| p.0)
                .collect::<Vec<_>>()
                .join(" and "),
            args.len()
        ));
    }
    let int = |i: usize| {
        args[i].as_i64().ok_or_else(|| {
            format!(
                "`{name}`: `{}` is a whole number, not {}",
                f.params[i].0, args[i]
            )
        })
    };
    let text = |i: usize| {
        args[i]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("`{name}`: `{}` is a text, not {}", f.params[i].0, args[i]))
    };
    let big = || format!("`{name}`: the number is too large");
    Ok(match name {
        "min" => Value::from(int(0)?.min(int(1)?)),
        "max" => Value::from(int(0)?.max(int(1)?)),
        "range" => {
            let (a, b) = (int(0)?, int(1)?);
            // A plan stays finite, and readable.
            if b.saturating_sub(a) >= 10_000 {
                return Err(format!("`range({a}, {b})` is more than 10000 numbers"));
            }
            Value::Array((a..=b).map(Value::from).collect())
        }
        "abs" => Value::from(int(0)?.checked_abs().ok_or_else(big)?),
        "money" => crate::money::Money::new(int(0)?, &text(1)?)?.value(),
        "money_in" => {
            let currency = text(1)?;
            let places = crate::money::decimals(&currency)
                .ok_or_else(|| crate::money::unknown(&currency))?;
            match call("scaled", &[args[0].clone(), Value::from(places)])?.as_i64() {
                Some(n) => crate::money::Money::new(n, &currency)?.value(),
                None => Value::Null,
            }
        }
        "pow" => {
            let (n, e) = (int(0)?, int(1)?);
            let e =
                u32::try_from(e).map_err(|_| format!("`pow`: the exponent {e} is below zero"))?;
            Value::from(n.checked_pow(e).ok_or_else(big)?)
        }
        "div_round" => {
            let (a, b) = (int(0)?, int(1)?);
            Value::from(
                div_round(a as i128, b as i128)
                    .and_then(|v| i64::try_from(v).ok())
                    .ok_or_else(|| {
                        if b == 0 {
                            format!("div_round({a}, 0): nothing can be divided by zero")
                        } else {
                            big()
                        }
                    })?,
            )
        }
        "scaled" => match scaled(&text(0)?, int(1)?) {
            Some(v) => Value::from(v),
            None => Value::Null,
        },
        "decimal" => Value::String(decimal(int(0)?, places(int(1)?)?, false)),
        "grouped" => Value::String(decimal(int(0)?, places(int(1)?)?, true)),
        "add_days" => {
            let d = day_number(&text(0)?).ok_or_else(|| not_a_date(name, &args[0]))?;
            Value::String(iso(d.checked_add(int(1)?).ok_or_else(big)?))
        }
        "days_between" => {
            let a = day_number(&text(0)?).ok_or_else(|| not_a_date(name, &args[0]))?;
            let b = day_number(&text(1)?).ok_or_else(|| not_a_date(name, &args[1]))?;
            Value::from(b - a)
        }
        "weekday" => {
            let d = day_number(&text(0)?).ok_or_else(|| not_a_date(name, &args[0]))?;
            Value::String(weekday(d).to_string())
        }
        "date_in" => date_in(&text(0)?).map(Value::String).unwrap_or(Value::Null),
        "padded" => {
            let (n, w) = (int(0)?, int(1)?);
            let w = usize::try_from(w)
                .ok()
                .filter(|w| *w <= 40)
                .ok_or_else(|| format!("`padded`: a width of {w}: between 0 and 40"))?;
            let digits = n.unsigned_abs().to_string();
            Value::String(format!(
                "{}{digits:0>w$}",
                if n < 0 { "-" } else { "" },
                w = w.saturating_sub(usize::from(n < 0))
            ))
        }
        "json" => Value::String(serde_json::to_string_pretty(&args[0]).unwrap_or_default()),
        "json_at" => {
            let Ok(mut at) = serde_json::from_str::<Value>(&text(0)?) else {
                return Ok(Value::Null);
            };
            for key in text(1)?.split('.').filter(|k| !k.is_empty()) {
                at = match (&at, key.parse::<usize>()) {
                    (Value::Array(a), Ok(i)) if i >= 1 => {
                        a.get(i - 1).cloned().unwrap_or(Value::Null)
                    }
                    (Value::Object(m), _) => m.get(key).cloned().unwrap_or(Value::Null),
                    _ => Value::Null,
                };
            }
            match at {
                Value::Null => Value::Null,
                Value::String(t) => Value::String(t),
                Value::Number(_) | Value::Bool(_) => Value::String(at.to_string()),
                other => Value::String(other.to_string()),
            }
        }
        "csv_rows" => {
            let rows = csv(&text(0)?);
            Value::Array(
                rows.into_iter()
                    .skip(1)
                    .map(|r| Value::Array(r.into_iter().map(Value::String).collect()))
                    .collect(),
            )
        }
        "csv_header" => Value::Array(
            csv(&text(0)?)
                .into_iter()
                .next()
                .unwrap_or_default()
                .into_iter()
                .map(Value::String)
                .collect(),
        ),
        "labelled" => {
            let (t, label) = (text(0)?, text(1)?);
            let label = label.trim().trim_end_matches(':');
            t.lines()
                .map(str::trim_start)
                .find_map(|l| {
                    // The whole label, then `:` or `=`: "Received date: x"
                    // is not labelled "Received".
                    let rest = l.strip_prefix(label)?.trim_start();
                    let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('='))?;
                    Some(rest.trim().to_string())
                })
                .map(Value::String)
                .unwrap_or(Value::Null)
        }
        _ => return Err(format!("no function `{name}`")),
    })
}

fn not_a_date(name: &str, v: &Value) -> String {
    format!("`{name}`: {v} is not a date written YYYY-MM-DD")
}

fn places(p: i64) -> Result<usize, String> {
    if (0..=12).contains(&p) {
        Ok(p as usize)
    } else {
        Err(format!("{p} decimals: between 0 and 12"))
    }
}

/// a / b to the nearest whole number, a half away from zero.
pub fn div_round(a: i128, b: i128) -> Option<i128> {
    if b == 0 {
        return None;
    }
    let (q, r) = (a / b, a % b);
    // Twice what is left against what was divided by: past half, or half.
    if r.checked_abs()?.checked_mul(2)? >= b.checked_abs()? {
        if (a < 0) == (b < 0) {
            q.checked_add(1)
        } else {
            q.checked_sub(1)
        }
    } else {
        Some(q)
    }
}

/// 106050 with 2 places: "1060.50", or "1,060.50" grouped.
pub fn decimal(n: i64, places: usize, grouped: bool) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let digits = n.unsigned_abs().to_string();
    let digits = format!("{digits:0>width$}", width = places + 1);
    let (whole, part) = digits.split_at(digits.len() - places);
    let whole = if grouped {
        let mut out = String::new();
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out
    } else {
        whole.to_string()
    };
    if places == 0 {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{part}")
    }
}

/// The number a text writes, times ten to `places`, exactly.
///
/// Read as people write amounts: a currency sign or code around it is left
/// aside, and spaces, apostrophes and the thousands mark are not digits.
/// Of a comma and a dot, the last one written is the decimal mark; one
/// alone is the decimal mark unless exactly three digits follow it (then it
/// groups thousands: "1,340" is one thousand three hundred and forty, and
/// "12,90" is twelve and ninety hundredths; "0.125" is a decimal). A number with more decimals
/// than `places` is none: it would be rounded, and that is the program's to
/// say, with `div_round`.
pub fn scaled(text: &str, places: i64) -> Option<i64> {
    let places = usize::try_from(places).ok().filter(|p| *p <= 12)?;
    // The first run that can be a number: digits, and the marks between them.
    let chars: Vec<char> = text.chars().collect();
    let start = chars.iter().position(|c| c.is_ascii_digit())?;
    let negative = chars[..start]
        .iter()
        .rev()
        .find(|c| !c.is_whitespace() && !matches!(c, '€' | '$' | '£'))
        .is_some_and(|c| *c == '-' || *c == '−');
    let mut run = String::new();
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        let next_digit = chars.get(i + 1).is_some_and(|c| c.is_ascii_digit());
        if c.is_ascii_digit() || (matches!(c, '.' | ',' | '\'' | '’') && next_digit) {
            run.push(c);
        } else if (c == ' ' || c == '\u{a0}' || c == '\u{202f}') && next_digit {
            // "1 060,00": a space between groups of three.
            let after: String = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if after.len() == 3 {
                run.push('\'');
            } else {
                break;
            }
        } else {
            break;
        }
        i += 1;
    }
    let marks: Vec<(usize, char)> = run
        .char_indices()
        .filter(|(_, c)| matches!(c, '.' | ','))
        .collect();
    let decimal_at = match marks.last() {
        None => None,
        Some(&(at, c)) => {
            let others_differ = marks.iter().any(|(_, o)| *o != c);
            let same_count = marks.iter().filter(|(_, o)| *o == c).count();
            let after = run[at + 1..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if others_differ {
                Some(at)
            } else if same_count > 1 || (after == 3 && !run.starts_with('0')) {
                // "1,340,000" or "1.340": marks between thousands ("0.125"
                // is not one: no number starts a group with 0).
                None
            } else {
                Some(at)
            }
        }
    };
    let (whole, part): (String, String) = match decimal_at {
        Some(at) => (
            run[..at].chars().filter(|c| c.is_ascii_digit()).collect(),
            run[at + 1..]
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect(),
        ),
        None => (
            run.chars().filter(|c| c.is_ascii_digit()).collect(),
            String::new(),
        ),
    };
    let part = part.trim_end_matches('0');
    if part.len() > places {
        return None;
    }
    let digits = format!("{whole}{part:0<places$}");
    let v: i64 = digits.parse().ok()?;
    Some(if negative { -v } else { v })
}

/// What stands between the fields of a CSV text: a comma, a semicolon (Excel's,
/// where the comma is in the numbers) or a tab, the one its first line that is
/// not blank has most of outside quotes; the comma, of two alike. Excel may
/// say it on a line before the others, `sep=;`, which is not one of them.
pub fn csv_parts(text: &str) -> (char, &str) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if let Some(rest) = text
        .get(4..)
        .filter(|_| text[..4].eq_ignore_ascii_case("sep="))
    {
        let mut rest = rest.chars();
        if let Some(sep) = rest.next().filter(|c| !matches!(c, '\r' | '\n' | '"')) {
            let after = rest.as_str();
            let after = after.strip_prefix('\r').unwrap_or(after);
            if after.is_empty() || after.starts_with('\n') {
                return (sep, after);
            }
        }
    }
    let (mut quoted, mut seen) = (false, [0usize; 3]);
    let kinds = [',', ';', '\t'];
    for c in text.trim_start_matches(['\r', '\n']).chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            c if !quoted => {
                if let Some(i) = kinds.iter().position(|k| *k == c) {
                    seen[i] += 1;
                }
            }
            _ => {}
        }
    }
    let most = (1..3).fold(0, |a, b| if seen[b] > seen[a] { b } else { a });
    (kinds[most], text)
}

/// The fields of each line of a CSV text: a comma between them, or what
/// `csv_parts` finds, a field in double quotes read whole (`""` in it is one
/// quote), blank lines left out.
pub fn csv(text: &str) -> Vec<Vec<String>> {
    let (sep, text) = csv_parts(text);
    let mut rows = vec![];
    let (mut row, mut field, mut quoted, mut was_quoted) = (vec![], String::new(), false, false);
    let mut chars = text.chars().peekable();
    let end_row = |row: &mut Vec<String>,
                   field: &mut String,
                   rows: &mut Vec<Vec<String>>,
                   was_quoted: bool| {
        row.push(if was_quoted {
            std::mem::take(field)
        } else {
            std::mem::take(field).trim().to_string()
        });
        let r = std::mem::take(row);
        if !(r.len() == 1 && r[0].is_empty()) {
            rows.push(r);
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.trim().is_empty() => {
                field.clear();
                quoted = true;
                was_quoted = true;
            }
            c if c == sep && !quoted => {
                row.push(if was_quoted {
                    std::mem::take(&mut field)
                } else {
                    std::mem::take(&mut field).trim().to_string()
                });
                was_quoted = false;
            }
            '\n' if !quoted => {
                end_row(&mut row, &mut field, &mut rows, was_quoted);
                was_quoted = false;
            }
            '\r' if !quoted => {}
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        end_row(&mut row, &mut field, &mut rows, was_quoted);
    }
    rows
}

/// The month a word names, in English, French, German, Spanish, Italian
/// or Finnish, whole or cut to its first three letters.
fn month_named(w: &str) -> Option<i64> {
    let w = w.to_lowercase();
    let w = w.trim_end_matches(['.', ',']);
    const NAMES: [&[&str]; 12] = [
        &[
            "january", "janvier", "januar", "enero", "gennaio", "tammikuu", "jänner",
        ],
        &[
            "february", "février", "fevrier", "februar", "febrero", "febbraio", "helmikuu",
        ],
        &["march", "mars", "märz", "maerz", "marzo", "maaliskuu"],
        &["april", "avril", "abril", "aprile", "huhtikuu"],
        &["may", "mai", "mayo", "maggio", "toukokuu"],
        &["june", "juin", "juni", "junio", "giugno", "kesäkuu"],
        &["july", "juillet", "juli", "julio", "luglio", "heinäkuu"],
        &["august", "août", "aout", "agosto", "elokuu"],
        &[
            "september",
            "septembre",
            "septiembre",
            "settembre",
            "syyskuu",
        ],
        &[
            "october", "octobre", "oktober", "octubre", "ottobre", "lokakuu",
        ],
        &["november", "novembre", "noviembre", "marraskuu"],
        &[
            "december",
            "décembre",
            "decembre",
            "dezember",
            "diciembre",
            "dicembre",
            "joulukuu",
        ],
    ];
    for (i, names) in NAMES.iter().enumerate() {
        for n in *names {
            // Finnish months take endings ("maaliskuuta").
            if w == *n
                || (w.len() >= 3 && n.starts_with(w))
                || (n.ends_with("kuu") && w.starts_with(n))
            {
                return Some(i as i64 + 1);
            }
        }
    }
    None
}

fn civil(y: i64, m: i64, d: i64) -> Option<i64> {
    ((1..=12).contains(&m) && d >= 1 && d <= month_days(y, m)).then(|| days_from_civil(y, m, d))
}

/// The first date a text writes, however it is written, as YYYY-MM-DD.
pub fn date_in(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | ';'))
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_end_matches(['.', ':']).to_string())
        .collect();
    let num = |w: &str| -> Option<i64> {
        let w = w.trim_end_matches('.');
        let w = ["st", "nd", "rd", "th", "er"]
            .iter()
            .find_map(|s| w.strip_suffix(s))
            .unwrap_or(w);
        (w.len() <= 4 && !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
            .then(|| w.parse().ok())
            .flatten()
    };
    let year = |w: &str| num(w).filter(|y| (1000..=9999).contains(y));
    for (i, w) in words.iter().enumerate() {
        // A moment, `2027-03-08T14:05:00Z` (what `started` holds): its day.
        let w = match w.split_once('T') {
            Some((day, time))
                if day.len() == 10 && time.starts_with(|c: char| c.is_ascii_digit()) =>
            {
                day
            }
            _ => w.as_str(),
        };
        // 2027-03-08, 20.3.2027, 03/30/2027, 2027/03/08
        for sep in ['-', '.', '/'] {
            let parts: Vec<&str> = w.split(sep).collect();
            if parts.len() != 3
                || parts
                    .iter()
                    .any(|p| p.is_empty() || p.len() > 4 || !p.chars().all(|c| c.is_ascii_digit()))
            {
                continue;
            }
            let n: Vec<i64> = parts.iter().filter_map(|p| p.parse().ok()).collect();
            if parts[0].len() == 4 {
                if let Some(d) = civil(n[0], n[1], n[2]) {
                    return Some(iso(d));
                }
            } else if parts[2].len() == 4 {
                let (a, b, y) = (n[0], n[1], n[2]);
                let day_first = civil(y, b, a);
                let month_first = civil(y, a, b);
                let pick = match (sep, day_first, month_first) {
                    (_, Some(d), None) | (_, None, Some(d)) => Some(d),
                    (_, Some(d), Some(_)) if a == b => Some(d),
                    // 20.3.2027: a dot is written day first.
                    ('.', Some(d), Some(_)) => Some(d),
                    _ => None,
                };
                if let Some(d) = pick {
                    return Some(iso(d));
                }
            }
        }
        // 8 mars 2027, 1. April 2027, March 28, 2027, 28th of March 2027
        if let Some(m) = month_named(w) {
            let before = i.checked_sub(1).and_then(|j| num(&words[j]));
            let before = before.or_else(|| {
                (i >= 2 && matches!(words[i - 1].to_lowercase().as_str(), "of" | "de"))
                    .then(|| num(&words[i - 2]))
                    .flatten()
            });
            let after = words.get(i + 1).and_then(|x| num(x));
            // 15 de mayo de 2027: the year, too, may come after a "de".
            let connector = |j: usize| {
                words
                    .get(j)
                    .is_some_and(|w| matches!(w.to_lowercase().as_str(), "de" | "del" | "of"))
            };
            let year_next = words.get(i + 1).and_then(|x| year(x)).or_else(|| {
                connector(i + 1)
                    .then(|| words.get(i + 2).and_then(|x| year(x)))
                    .flatten()
            });
            let (day, y) = match (
                before,
                after,
                year_next,
                words.get(i + 2).and_then(|x| year(x)),
            ) {
                (Some(d), _, Some(y), _) if d <= 31 => (d, y),
                (_, Some(d), _, Some(y)) if d <= 31 => (d, y),
                _ => continue,
            };
            if let Some(d) = civil(y, m, day) {
                return Some(iso(d));
            }
        }
    }
    None
}

/// Days since 1970-01-01 of a date written YYYY-MM-DD, if it is one.
pub fn day_number(t: &str) -> Option<i64> {
    let t = t.trim();
    let b = t.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (
        t[..4].parse().ok()?,
        t[5..7].parse().ok()?,
        t[8..].parse().ok()?,
    );
    if !(1..=12).contains(&m) || d < 1 || d > month_days(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Howard Hinnant's day count: exact for any year of the calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day number, written YYYY-MM-DD.
pub fn iso(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn weekday(z: i64) -> &'static str {
    // 1970-01-01 was a Thursday.
    [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ][z.rem_euclid(7) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn amounts_are_read_however_they_are_written() {
        for (t, want) in [
            ("1 060,00 €", Some(106000)),
            ("£1,340.00", Some(134000)),
            ("CHF 1'250.50", Some(125050)),
            ("12,90 €", Some(1290)),
            ("1.060,00", Some(106000)),
            ("$4.75", Some(475)),
            ("1,340", Some(134000)),
            ("total: 2645.71 USD", Some(264571)),
            ("-120.00", Some(-12000)),
            ("1.5", Some(150)),
            ("12.345", Some(1234500)),
            ("0.125", None),
            ("12.3456", None),
            ("no number", None),
            ("7", Some(700)),
        ] {
            assert_eq!(scaled(t, 2), want, "{t}");
        }
        assert_eq!(scaled("1.5", 1), Some(15));
        assert_eq!(scaled("2", 0), Some(2));
    }

    #[test]
    fn division_rounds_as_accounts_do() {
        assert_eq!(div_round(5, 2), Some(3));
        assert_eq!(div_round(-5, 2), Some(-3));
        assert_eq!(div_round(7, 3), Some(2));
        assert_eq!(div_round(1_536_444, 10), Some(153644));
        assert_eq!(div_round(1, 0), None);
    }

    #[test]
    fn amounts_are_written_back_with_their_decimals() {
        assert_eq!(decimal(106050, 2, false), "1060.50");
        assert_eq!(decimal(106050, 2, true), "1,060.50");
        assert_eq!(decimal(5, 2, true), "0.05");
        assert_eq!(decimal(-123456789, 2, true), "-1,234,567.89");
        assert_eq!(decimal(42, 0, true), "42");
    }

    #[test]
    fn dates_are_read_however_they_are_written() {
        for (t, want) in [
            ("Date : 8 mars 2027", Some("2027-03-08")),
            ("Invoice date: 28 March 2027", Some("2027-03-28")),
            ("Päivämäärä / Date: 20.3.2027", Some("2027-03-20")),
            ("Date: 03/30/2027", Some("2027-03-30")),
            ("Date: 27/03/2027", Some("2027-03-27")),
            ("Datum: 1. April 2027", Some("2027-04-01")),
            ("Émise le : 31 mars 2027", Some("2027-03-31")),
            ("Facture CL-2027-118 du 15/03/2027", Some("2027-03-15")),
            ("on March 5th, 2027", Some("2027-03-05")),
            ("Received: 2027-03-09", Some("2027-03-09")),
            ("Recibido: 15 de mayo de 2027", Some("2027-05-15")),
            ("the 2nd of June of 2027", Some("2027-06-02")),
            ("05/04/2027", None),
            ("no date here", None),
        ] {
            assert_eq!(date_in(t).as_deref(), want, "{t}");
        }
    }

    #[test]
    fn data_files_are_read_and_values_written_as_json() {
        let rows = call(
            "csv_rows",
            &[json!("po,item,qty\nPO-1,BX-40,40\n\n\"PO-2\",\"a, b\",3\n")],
        )
        .unwrap();
        assert_eq!(
            rows,
            json!([["PO-1", "BX-40", "40"], ["PO-2", "a, b", "3"]])
        );
        assert_eq!(
            call("csv_header", &[json!("po,item\n1,2")]).unwrap(),
            json!(["po", "item"])
        );
        let rates =
            json!(r#"{"date": "2027-04-01", "to_eur_per_100": {"USD": 92}, "list": [5, 6]}"#);
        assert_eq!(
            call("json_at", &[rates.clone(), json!("to_eur_per_100.USD")]).unwrap(),
            json!("92")
        );
        assert_eq!(
            call("json_at", &[rates.clone(), json!("list.2")]).unwrap(),
            json!("6")
        );
        assert_eq!(
            call("json_at", &[rates, json!("nothing")]).unwrap(),
            Value::Null
        );
        assert_eq!(
            call("json", &[json!({"memo": "a \"b\"\nc"})]).unwrap(),
            json!("{\n  \"memo\": \"a \\\"b\\\"\\nc\"\n}")
        );
        assert_eq!(call("padded", &[json!(7), json!(3)]).unwrap(), json!("007"));
        let mail = json!("From: a@b.example\nReceived: 2027-03-09\nSubject: x");
        assert_eq!(
            call("labelled", &[mail.clone(), json!("Received")]).unwrap(),
            json!("2027-03-09")
        );
        assert_eq!(call("labelled", &[mail, json!("Cc")]).unwrap(), Value::Null);
    }

    #[test]
    fn dates_count_days_across_months_and_years() {
        assert_eq!(
            call("add_days", &[json!("2027-03-30"), json!(15)]).unwrap(),
            json!("2027-04-14")
        );
        assert_eq!(
            call("add_days", &[json!("2024-02-28"), json!(1)]).unwrap(),
            json!("2024-02-29")
        );
        assert_eq!(
            call("add_days", &[json!("2026-12-31"), json!(1)]).unwrap(),
            json!("2027-01-01")
        );
        assert_eq!(
            call("days_between", &[json!("2027-03-08"), json!("2027-04-05")]).unwrap(),
            json!(28)
        );
        assert_eq!(
            call("weekday", &[json!("2027-04-05")]).unwrap(),
            json!("Monday")
        );
        assert!(call("add_days", &[json!("2027-02-30"), json!(1)]).is_err());
    }
}
