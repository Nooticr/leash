//! How long something lasts: a `Duration`, written `90s`, `1h30m` or `2d`.
//!
//! It is held as a text, as a date is, so that a service, a file or a model
//! hands one in as it writes it: `90s`, or `PT1M30S` as ISO 8601 does. The
//! text stays as it was written; what is worked out is in milliseconds, and
//! written with the largest units first. A day is 24 hours. Months and years
//! have no length of their own and are no duration: `day.add_months(1)`.
//!
//! The types say which text is one, so an operator between two of them is
//! written again by the types pass (`MARK`), under a name that no program
//! can write.

use crate::ast::{Expr, File};
use crate::number::Num;
use serde_json::Value;

/// What stands before the name of an operator between durations.
pub const MARK: &str = "time:";

/// A duration written in the program, as a method of its text.
pub const WRITTEN: &str = "time:written";

/// The milliseconds of a duration that a step waits.
pub const MS: &str = "time:ms";

const UNITS: [(&str, i64); 5] = [
    ("d", 86_400_000),
    ("h", 3_600_000),
    ("m", 60_000),
    ("s", 1_000),
    ("ms", 1),
];

/// A duration written in the program, as an expression.
pub fn written(text: &str) -> Expr {
    let text = Expr::Lit(Value::from(text));
    Expr::Call(Box::new(text), WRITTEN.into(), vec![])
}

/// What a list of durations is asked that goes by how long each is, and
/// not by the text that writes it: marked by the types, as an operator is.
pub const OF_LIST: &[&str] = &[
    "sum",
    "sort",
    "min",
    "max",
    "average",
    "unique",
    "contains",
    "intersect",
    "minus",
    "union",
];

/// `waits.sum`, `waits.contains(90s)`: `name`, without its mark, of a list
/// of durations.
pub fn of_list(name: &str, list: &Value, args: &[Value]) -> Result<Value, String> {
    let empty = vec![];
    let items = list.as_array().unwrap_or(&empty);
    let each = |all: &[Value]| all.iter().map(ms).collect::<Result<Vec<i64>, _>>();
    let own = each(items)?;
    let far = "the durations together come to more than can be counted";
    let sum = || {
        own.iter()
            .try_fold(0i64, |all, x| all.checked_add(*x))
            .ok_or(far)
    };
    let other = || match args.first() {
        Some(Value::Array(all)) => each(all),
        Some(one) => Ok(vec![ms(one)?]),
        None => Ok(vec![]),
    };
    let kept = |keep: &dyn Fn(usize) -> bool| -> Value {
        let some = items.iter().enumerate().filter(|(i, _)| keep(*i));
        some.map(|(_, x)| x.clone()).collect()
    };
    let text = |ms: Option<i64>| ms.map_or(Value::Null, |ms| Value::from(shown(ms)));
    Ok(match name {
        "sum" => Value::from(shown(sum()?)),
        "average" if own.is_empty() => Value::Null,
        "average" => Value::from(shown(sum()? / own.len() as i64)),
        "min" => text(own.iter().min().copied()),
        "max" => text(own.iter().max().copied()),
        "sort" => {
            let mut all: Vec<_> = own.iter().zip(items).collect();
            all.sort_by_key(|(ms, _)| **ms);
            all.into_iter().map(|(_, x)| x.clone()).collect()
        }
        "contains" => Value::Bool(other()?.iter().any(|x| own.contains(x))),
        "unique" => kept(&|i| !own[..i].contains(&own[i])),
        "intersect" => {
            let other = other()?;
            kept(&|i| other.contains(&own[i]))
        }
        "minus" => {
            let other = other()?;
            kept(&|i| !other.contains(&own[i]))
        }
        _ => {
            let mut all = items.clone();
            all.extend(
                args.first()
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
            return of_list("unique", &Value::Array(all), &[]);
        }
    })
}

/// The least and the most that `timeout:` takes in a set of tools and in an
/// agent, and `quiet:` and `rest:` in both.
const TIMEOUT: (i64, i64) = (10, 3_650 * 86_400_000);
const QUIET: (i64, i64) = (1_000, 86_400_000);
/// The same of `poll:`, for an agent of another program.
pub(crate) const POLL: (i64, i64) = (100, 3_600_000);

/// Puts what a `fn` says where a set of tools or an agent names it,
/// `timeout: patience()`: a time that several of them share is written
/// once. Such a `fn` takes nothing and is one duration written out, as a
/// setting is read before any run.
pub fn settle(file: &mut File) -> Vec<String> {
    let mut errs = vec![];
    let fns = std::mem::take(&mut file.fns);
    let mut put = |at: &mut String,
                   what: &str,
                   of: &str,
                   line: usize,
                   (least, most): (i64, i64)| {
        let Some(name) = at.strip_suffix("()").map(str::to_string) else {
            return;
        };
        let said = |why: String| format!("line {line}: {of}: `{what}: {name}()`: {why}");
        let Some(d) = fns.iter().find(|d| d.name == name && d.method.is_none()) else {
            let near = crate::check::near(&name, fns.iter().map(|d| d.name.as_str()));
            return errs.push(said(format!(
                "no `fn {name}`{near}: `fn {name}() -> Duration {{ 90s }}`"
            )));
        };
        let text = match &d.body.value {
            Expr::Call(text, how, _)
                if how == WRITTEN && d.params.is_empty() && d.body.lets.is_empty() =>
            {
                match &**text {
                    Expr::Lit(v) => v.as_str(),
                    _ => None,
                }
            }
            _ => None,
        };
        match text {
            Some(t) if own(t).is_some_and(|ms| (least..=most).contains(&ms)) => *at = t.to_string(),
            Some(t) => errs.push(said(format!(
                "it is {t}, and `{what}` takes {} to {}",
                shown(least),
                shown(most)
            ))),
            None => errs.push(said(format!(
                "a setting is read before any run, so the `fn` is one duration written out: `fn {name}() -> Duration {{ 90s }}`"
            ))),
        }
    };
    for e in &mut file.tools {
        let of = format!("`{}`", e.name);
        if let Some(t) = &mut e.timeout {
            put(t, "timeout", &of, e.line, TIMEOUT);
        }
        if let Some(t) = &mut e.quiet {
            put(t, "quiet", &of, e.line, QUIET);
        }
        if let Some(t) = &mut e.poll {
            put(t, "poll", &of, e.line, POLL);
        }
        if let Some(r) = &mut e.rest {
            put(&mut r.long, "rest", &of, e.line, QUIET);
        }
    }
    for a in &mut file.agents {
        let of = format!("agent `{}`", a.name);
        if let Some(t) = &mut a.timeout {
            // (An agent's own bounds are held to with the rest of it.)
            put(t, "timeout", &of, a.line, (0, TIMEOUT.1));
        }
        if let Some(t) = &mut a.quiet {
            put(t, "quiet", &of, a.line, QUIET);
        }
        if let Some(t) = &mut a.poll {
            put(t, "poll", &of, a.line, POLL);
        }
        if let Some(r) = &mut a.rest {
            put(&mut r.long, "rest", &of, a.line, QUIET);
        }
    }
    for s in &mut file.screens {
        if let Some(t) = &mut s.timeout {
            put(t, "timeout", &format!("`{}`", s.which), s.line, TIMEOUT);
        }
    }
    if let Some(s) = &mut file.sandbox {
        if let Some(t) = &mut s.timeout {
            put(t, "timeout", "`sandbox`", s.line, (1_000, 600_000));
        }
    }
    file.fns = fns;
    errs
}

/// Whether a word of a program is a unit of time.
pub fn unit(word: &str) -> bool {
    UNITS.iter().any(|(u, _)| *u == word)
}

/// `90s`, `1h30m`, `1s500ms` in milliseconds: each unit once, the largest
/// first.
pub fn own(text: &str) -> Option<i64> {
    let (mut left, mut total) = (text, 0i64);
    let mut from = 0;
    while !left.is_empty() {
        let digits = left.len() - left.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let n: i64 = left[..digits].parse().ok()?;
        left = &left[digits..];
        let letters = left.len() - left.trim_start_matches(|c: char| c.is_alphabetic()).len();
        let at = UNITS.iter().position(|(u, _)| *u == &left[..letters])?;
        if at < from {
            return None;
        }
        from = at + 1;
        left = &left[letters..];
        total = total.checked_add(n.checked_mul(UNITS[at].1)?)?;
    }
    (from > 0).then_some(total)
}

/// `PT1H30M`, `P2DT12H`, `P1W`, `PT0.5S`, in milliseconds. One of years or
/// of months has no length of its own.
fn iso(text: &str) -> Option<i64> {
    let text = text.strip_prefix('P')?;
    let (days, time) = match text.split_once('T') {
        Some((d, t)) if !t.is_empty() => (d, t),
        Some(_) => return None,
        None => (text, ""),
    };
    let mut total = 0i64;
    let mut any = false;
    for (mut left, units) in [
        (days, &[('W', 604_800_000i64), ('D', 86_400_000)][..]),
        (time, &[('H', 3_600_000), ('M', 60_000), ('S', 1_000)][..]),
    ] {
        let mut from = 0;
        while !left.is_empty() {
            let end = left.find(|c: char| c.is_ascii_alphabetic())?;
            let letter = left[end..].chars().next()?;
            let at = units.iter().position(|(u, _)| *u == letter)?;
            // A part of one may be written in the last alone.
            let last = left.len() == end + 1 && (time.is_empty() || units.len() == 3);
            let n = left[..end].replace(',', ".");
            if at < from || (n.contains('.') && !last) || n.starts_with('-') {
                return None;
            }
            from = at + 1;
            let ms = Num::parse(&n)?.times(&Num::parse(&units[at].1.to_string())?);
            total = total.checked_add(i64::try_from(ms.ok()?.floor()).ok()?)?;
            left = &left[end + 1..];
            any = true;
        }
    }
    any.then_some(total)
}

/// A duration as a text writes it, in milliseconds; below zero with a `-`
/// before it.
pub fn read(text: &str) -> Option<i64> {
    let text = text.trim();
    match text.strip_prefix('-') {
        Some(t) => own(t)
            .or_else(|| iso(t))
            .or_else(|| seconds(t))
            .map(|ms| -ms),
        None => (own(text).or_else(|| iso(text))).or_else(|| seconds(text)),
    }
}

/// `1.500s`, as gRPC writes one in JSON.
fn seconds(text: &str) -> Option<i64> {
    let n = text.strip_suffix('s')?;
    let plain = n.contains('.') && n.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let ms = Num::parse(n).filter(|_| plain)?.times(&Num::parse("1000")?);
    i64::try_from(ms.ok()?.floor()).ok()
}

/// The same, written so: `90s`, `1.5s`.
pub fn as_seconds(ms: i64) -> String {
    let all = ms.unsigned_abs();
    let part = match all % 1_000 {
        0 => String::new(),
        n => format!(".{n:03}"),
    };
    format!("{}{}{part}s", if ms < 0 { "-" } else { "" }, all / 1_000)
}

/// The milliseconds of a value that is held to be a duration.
pub fn ms(v: &Value) -> Result<i64, String> {
    let text = v.as_str().unwrap_or_default();
    read(text).ok_or_else(|| match v {
        Value::Null => "a duration is none here".into(),
        _ => wrong(&crate::expr::text(v)),
    })
}

/// What is said of a text that is no duration.
pub fn wrong(text: &str) -> String {
    let why = match text.strip_prefix('P') {
        Some(t) if t.split('T').next().is_some_and(|d| d.contains(['Y', 'M'])) => {
            ": a month and a year have no length of their own"
        }
        _ => "",
    };
    format!("`{text}` is no duration{why}: one is written `90s`, `1h30m`, `2d`, or `PT90S`")
}

/// `1d2h30m`: the largest units first, and none that is nothing.
pub fn shown(ms: i64) -> String {
    if ms == 0 {
        return "0s".into();
    }
    let mut left = ms.unsigned_abs();
    let mut out = String::from(if ms < 0 { "-" } else { "" });
    for (name, long) in UNITS {
        let long = long.unsigned_abs();
        if left >= long {
            out.push_str(&format!("{}{name}", left / long));
            left %= long;
        }
    }
    out
}

/// `P1DT2H30M`, as ISO 8601 writes it.
pub fn as_iso(ms: i64) -> String {
    if ms == 0 {
        return "PT0S".into();
    }
    let all = ms.unsigned_abs();
    let (days, rest) = (all / 86_400_000, all % 86_400_000);
    let (h, m) = (rest / 3_600_000, rest / 60_000 % 60);
    let (s, thousandths) = (rest / 1_000 % 60, rest % 1_000);
    let mut out = String::from(if ms < 0 { "-P" } else { "P" });
    let mut put = |n: u64, unit: &str| {
        if n > 0 {
            out.push_str(&format!("{n}{unit}"));
        }
    };
    put(days, "D");
    if rest > 0 {
        out.push('T');
        let mut put = |n: u64, unit: &str| {
            if n > 0 {
                out.push_str(&format!("{n}{unit}"));
            }
        };
        put(h, "H");
        put(m, "M");
        if thousandths > 0 {
            let part = format!("{thousandths:03}");
            out.push_str(&format!("{s}.{}S", part.trim_end_matches('0')));
        } else {
            put(s, "S");
        }
    }
    out
}

/// So many of a unit, as a number that need not be whole.
pub fn counted(ms: i64, unit: &str) -> Result<Value, String> {
    let one = UNITS
        .iter()
        .find(|(u, _)| *u == unit)
        .map_or(1, |(_, n)| *n);
    let num = |n: i64| Num::parse(&n.to_string()).ok_or("the duration is too long");
    num(ms)?.over(&num(one)?).map(|n| n.value())
}

/// The operator an operator between durations is written as, once the types
/// have said that it is one.
pub fn marked(op: &str) -> &'static str {
    match op {
        "+" => "time:+",
        "-" => "time:-",
        "*" => "time:*",
        "/" => "time:/",
        "<" => "time:<",
        ">" => "time:>",
        "<=" => "time:<=",
        ">=" => "time:>=",
        "==" => "time:==",
        "!=" => "time:!=",
        _ => unreachable!("`{op}` is not one of two durations"),
    }
}

/// `a op b`, of which one at least is a duration.
pub fn worked(op: &str, a: &Value, b: &Value) -> Result<Value, String> {
    let op = op.strip_prefix(MARK).unwrap_or(op);
    if matches!(op, "==" | "!=") {
        let same = match (a.is_null(), b.is_null()) {
            (false, false) => ms(a)? == ms(b)?,
            (x, y) => x == y,
        };
        return Ok(Value::Bool(same == (op == "==")));
    }
    let far = || {
        format!(
            "{} {op} {} is too long a time",
            crate::expr::text(a),
            crate::expr::text(b)
        )
    };
    let made = |ms: Option<i64>| ms.map(|ms| Value::String(shown(ms))).ok_or_else(far);
    // A number times one, either way round, and one cut in so many parts:
    // to the thousandth of a second, a half away from zero.
    let at = |d: &Value, by: &Value, over: bool| {
        let d = Num::parse(&ms(d)?.to_string()).ok_or_else(far)?;
        let by = Num::read(by)?;
        let n = if over { d.over(&by)? } else { d.times(&by)? };
        made(n.rounded(0)?.to_string().parse().ok())
    };
    match (op, a, b) {
        ("*", a, Value::Number(_)) => return at(a, b, false),
        ("*", Value::Number(_), b) => return at(b, a, false),
        ("/", a, Value::Number(_)) => return at(a, b, true),
        _ => {}
    }
    let (x, y) = (ms(a)?, ms(b)?);
    Ok(match op {
        "+" => made(x.checked_add(y))?,
        "-" => made(x.checked_sub(y))?,
        "<" => Value::Bool(x < y),
        ">" => Value::Bool(x > y),
        "<=" => Value::Bool(x <= y),
        ">=" => Value::Bool(x >= y),
        "/" => {
            let num = |n: i64| Num::parse(&n.to_string()).ok_or_else(far);
            num(x)?.over(&num(y)?)?.value()
        }
        _ => return Err(format!("`{op}` is not of two durations")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_duration_is_read_as_programs_and_services_write_it() {
        for (text, ms) in [
            ("90s", 90_000),
            ("1m30s", 90_000),
            ("1h30m", 5_400_000),
            ("2d", 172_800_000),
            ("1s500ms", 1_500),
            ("0s", 0),
            ("-5m", -300_000),
            ("PT1M30S", 90_000),
            ("P2DT12H", 216_000_000),
            ("P1W", 604_800_000),
            ("PT0.5S", 500),
            ("PT1,5M", 90_000),
            ("-PT5M", -300_000),
            ("PT36H", 129_600_000),
        ] {
            assert_eq!(read(text), Some(ms), "{text}");
        }
        for text in [
            "",
            "90",
            "s",
            "30s1m",
            "1m1m",
            "1.5h",
            "5 m",
            "P",
            "PT",
            "P1M",
            "P1Y",
            "PT1S1M",
            "P1DT",
            "PT1.5H30M",
            "1w",
            "99999999999999999d",
            "PT-5M",
            "ten minutes",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        assert!(wrong("P1M").contains("no length of their own"));
        assert!(!wrong("PT1X").contains("no length"));
    }

    #[test]
    fn it_is_written_with_the_largest_units_first() {
        for (ms, said, iso) in [
            (0, "0s", "PT0S"),
            (90_000, "1m30s", "PT1M30S"),
            (172_800_000, "2d", "P2D"),
            (95_400_500, "1d2h30m500ms", "P1DT2H30M0.5S"),
            (-1_250, "-1s250ms", "-PT1.25S"),
        ] {
            assert_eq!((&*shown(ms), &*as_iso(ms)), (said, iso));
            assert_eq!((read(said), read(iso)), (Some(ms), Some(ms)));
        }
    }

    #[test]
    fn durations_are_worked_out() {
        for (a, op, b, made) in [
            (json!("90s"), "+", json!("PT30S"), json!("2m")),
            (json!("1m"), "-", json!("90s"), json!("-30s")),
            (json!("10m"), "*", json!(3), json!("30m")),
            (json!(1.5), "*", json!("1h"), json!("1h30m")),
            (json!("1s"), "/", json!(3), json!("333ms")),
            (json!("1h"), "/", json!("40m"), json!(1.5)),
            (json!("60s"), "==", json!("1m"), json!(true)),
            (json!("60s"), "!=", json!(null), json!(true)),
            (json!("61s"), "<=", json!("1m"), json!(false)),
        ] {
            assert_eq!(worked(marked(op), &a, &b), Ok(made), "{a} {op} {b}");
        }
        assert!(worked("time:/", &json!("1h"), &json!(0)).is_err());
        assert!(worked("time:+", &json!("1h"), &json!("soon")).is_err());
    }
}
