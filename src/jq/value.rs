//! What jq does with values: looks into them, changes them, compares them,
//! writes them out.

use super::parse::Op;
use super::play::{fail, Stop};
use crate::number::Num;
use crate::shared::{Fields, List, Val, ROOM};
use base64::Engine;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use std::cmp::Ordering;
use std::fmt::Write;

pub type V = Result<Val, Stop>;

/// The longest list that is made by naming a place of it.
const LONG: i64 = 10_000_000;

pub fn kind(v: &Val) -> &'static str {
    match v {
        Val::Null => "null",
        Val::Bool(_) => "boolean",
        Val::Num(_) => "number",
        Val::Text(_) => "string",
        Val::List(_) => "array",
        Val::Object(_) => "object",
    }
}

/// The value as JSON, cut where it is long.
pub fn brief(v: &Val) -> String {
    let all = match v.room() > 4_000 && !matches!(v, Val::Text(_)) {
        true => return "…".into(),
        false => json(v),
    };
    match all.char_indices().nth(40) {
        Some((i, _)) => format!("{}…", &all[..i]),
        None => all,
    }
}

/// `string ("a")`
pub fn said(v: &Val) -> String {
    format!("{} ({})", kind(v), brief(v))
}

pub fn truth(v: &Val) -> bool {
    !matches!(v, Val::Null | Val::Bool(false))
}

/// How many values may stand inside one another.
pub const NESTED: u32 = 1_000;

/// A value that was made: small enough to be written out one day.
pub fn held(v: Val) -> V {
    if v.room() > ROOM {
        return Err(Stop::Over(format!(
            "a jq program made a value of more than {} million bytes",
            ROOM >> 20
        )));
    }
    match v.nested() > NESTED {
        true => fail("a value with more than 1000 others inside one another is not made"),
        false => Ok(v),
    }
}

fn count(what: &str) -> Result<(), Stop> {
    crate::stackless::step_of(what).map_err(Stop::Over)
}

fn number(v: &Val) -> Result<Num, Stop> {
    match v {
        Val::Num(n) => match Num::of(n) {
            Some(n) => Ok(n),
            None => fail(format!("{n} is beyond the numbers of the language")),
        },
        other => fail(format!("{} number required", said(other))),
    }
}

fn made(n: Result<Num, String>) -> V {
    match n {
        Ok(n) => Ok(Val::Num(n.number())),
        Err(why) => fail(why),
    }
}

/// What the machine's own numbers gave, to the digits that are kept.
fn real(x: f64) -> V {
    match Num::parse(&format!("{x:.14e}")).filter(|_| x.is_finite()) {
        Some(n) => Ok(Val::Num(n.number())),
        None => fail("the result is no number of the language: it is without end, or too large"),
    }
}

fn float(v: &Val) -> Result<f64, Stop> {
    match v {
        Val::Num(n) => Ok(n.as_f64().unwrap_or(0.0)),
        other => fail(format!("{} number required", said(other))),
    }
}

/// A count: `limit(3; …)`. A part of one more is one more, as in jq.
pub fn whole(v: &Val, what: &str) -> Result<i64, Stop> {
    match v {
        Val::Num(_) => Ok(up(&number(v)?)),
        other => fail(format!("`{what}` takes a number, not {}", said(other))),
    }
}

fn down(n: &Num) -> i64 {
    n.floor().clamp(i64::MIN.into(), i64::MAX.into()) as i64
}

fn up(n: &Num) -> i64 {
    down(&n.negated()).saturating_neg()
}

pub fn negated(v: &Val) -> V {
    match v {
        Val::Num(n) => match n.as_i64().and_then(i64::checked_neg) {
            Some(i) => Ok(Val::from(i)),
            None => made(Ok(number(v)?.negated())),
        },
        other => fail(format!("{} cannot be negated", said(other))),
    }
}

/// How two values stand to one another: none, false, true, numbers, texts,
/// lists, objects.
pub fn order(a: &Val, b: &Val) -> Ordering {
    let rank = |v: &Val| match v {
        Val::Null => 0,
        Val::Bool(false) => 1,
        Val::Bool(true) => 2,
        Val::Num(_) => 3,
        Val::Text(_) => 4,
        Val::List(_) => 5,
        Val::Object(_) => 6,
    };
    match (a, b) {
        (Val::Num(x), Val::Num(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => match (Num::of(x), Num::of(y)) {
                (Some(x), Some(y)) => x.order(&y),
                _ => {
                    let (x, y) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
                    x.total_cmp(&y)
                }
            },
        },
        (Val::Text(x), Val::Text(y)) => x.cmp(y),
        (Val::List(x), Val::List(y)) => x
            .iter()
            .zip(y.iter())
            .map(|(x, y)| order(x, y))
            .find(|o| o.is_ne())
            .unwrap_or_else(|| x.len().cmp(&y.len())),
        (Val::Object(x), Val::Object(y)) => {
            let sorted = |f: &Fields| {
                let mut keys: Vec<String> = f.keys().cloned().collect();
                keys.sort_unstable();
                keys
            };
            let (mine, theirs) = (sorted(x.fields()), sorted(y.fields()));
            mine.cmp(&theirs).then_with(|| {
                let mut each = mine.iter().map(|k| match (x.get(k), y.get(k)) {
                    (Some(x), Some(y)) => order(x, y),
                    _ => Ordering::Equal,
                });
                each.find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
            })
        }
        _ => rank(a).cmp(&rank(b)),
    }
}

fn text_over(bytes: usize) -> Result<(), Stop> {
    crate::shared::room_for(bytes).map_err(Stop::Over)
}

/// `a + b`, `a < b`…
pub fn two(op: Op, a: Val, b: Val) -> V {
    let compared = |o: fn(Ordering) -> bool| Ok(Val::Bool(o(order(&a, &b))));
    match op {
        Op::Eq => return compared(Ordering::is_eq),
        Op::Ne => return compared(Ordering::is_ne),
        Op::Lt => return compared(Ordering::is_lt),
        Op::Le => return compared(Ordering::is_le),
        Op::Gt => return compared(Ordering::is_gt),
        Op::Ge => return compared(Ordering::is_ge),
        _ => {}
    }
    if let (Val::Num(x), Val::Num(y)) = (&a, &b) {
        return counted(op, x, y, &a, &b);
    }
    match (op, a, b) {
        (Op::Add, Val::Null, v) | (Op::Add, v, Val::Null) => Ok(v),
        (Op::Add, Val::Text(mut a), Val::Text(b)) => {
            text_over(a.len() + b.len())?;
            // One that nobody else has grows where it stands.
            std::sync::Arc::make_mut(&mut a).push_str(&b);
            Ok(Val::Text(a))
        }
        (Op::Add, Val::List(a), Val::List(b)) => held(Val::List(a.and(&b))),
        (Op::Add, Val::Object(a), Val::Object(b)) => {
            let mut all = Val::Object(a);
            for (k, v) in b.fields() {
                all = put(all, k, v.clone());
            }
            held(all)
        }
        (Op::Sub, Val::List(a), Val::List(b)) => {
            let mut left = vec![];
            for x in a.iter() {
                let mut gone = false;
                for y in b.iter() {
                    count("jq -")?;
                    gone |= order(x, y).is_eq();
                }
                if !gone {
                    left.push(x.clone());
                }
            }
            Ok(Val::from(left))
        }
        (Op::Mul, Val::Text(t), n @ Val::Num(_)) | (Op::Mul, n @ Val::Num(_), Val::Text(t)) => {
            let n = number(&n)?;
            if n.sign() < 0 {
                return Ok(Val::Null);
            }
            let n = usize::try_from(down(&n)).unwrap_or(usize::MAX);
            text_over(t.len().saturating_mul(n))?;
            Ok(Val::from(t.repeat(n)))
        }
        (Op::Mul, a @ Val::Object(_), b @ Val::Object(_)) => held(merged(a, &b)?),
        (Op::Div, Val::Text(a), Val::Text(b)) => Ok(cut(&a, &b)),
        (op, a, b) => fail(format!(
            "{} and {} cannot be {}",
            said(&a),
            said(&b),
            match op {
                Op::Add => "added",
                Op::Sub => "subtracted",
                Op::Mul => "multiplied",
                _ => "divided",
            }
        )),
    }
}

fn counted(op: Op, x: &serde_json::Number, y: &serde_json::Number, a: &Val, b: &Val) -> V {
    let zero = || {
        fail(format!(
            "{} and {} cannot be divided because the divisor is zero",
            said(a),
            said(b)
        ))
    };
    if let (Some(x), Some(y)) = (x.as_i64(), y.as_i64()) {
        let exact = match op {
            Op::Add => x.checked_add(y),
            Op::Sub => x.checked_sub(y),
            Op::Mul => x.checked_mul(y),
            Op::Div if y != 0 && x.checked_rem(y) == Some(0) => x.checked_div(y),
            _ => None,
        };
        if let Some(n) = exact {
            return Ok(Val::from(n));
        }
    }
    let (x, y) = (number(a)?, number(b)?);
    match op {
        Op::Add => made(x.plus(&y)),
        Op::Sub => made(x.minus(&y)),
        Op::Mul => made(x.times(&y)),
        Op::Div if y.sign() == 0 => zero(),
        Op::Div => made(x.over(&y)),
        _ => {
            // Of whole numbers: what follows the point is left out first.
            let cut = |n: &Num| if n.sign() < 0 { up(n) } else { down(n) };
            match cut(&y) {
                0 => zero(),
                by => Ok(Val::from(cut(&x).wrapping_rem(by))),
            }
        }
    }
}

/// `a * b` of two objects: an object under the same key of both is made of
/// the two, whatever else is under it is the second's.
fn merged(a: Val, b: &Val) -> V {
    let Val::Object(b) = b else {
        return Ok(b.clone());
    };
    let mut all = a;
    for (k, theirs) in b.fields() {
        count("jq *")?;
        let mine = lent(&mut all, k);
        let v = match (mine, theirs) {
            (Some(mine @ Val::Object(_)), Val::Object(_)) => merged(mine, theirs)?,
            _ => theirs.clone(),
        };
        all = put(all, k, v);
    }
    Ok(all)
}

fn put(of: Val, key: &str, v: Val) -> Val {
    match of {
        Val::Object(o) => Val::with(o, key, Some(v)),
        _ => Val::object([(key.to_string(), v)].into_iter().collect()),
    }
}

fn lent(of: &mut Val, key: &str) -> Option<Val> {
    match of {
        Val::Object(o) => Val::lent(o, key),
        _ => None,
    }
}

/// A text cut wherever another stands in it.
fn cut(t: &str, by: &str) -> Val {
    Val::List(match (t.is_empty(), by.is_empty()) {
        (true, _) => List::default(),
        (_, true) => t.chars().map(|c| Val::from(c.to_string())).collect(),
        _ => t.split(by).map(Val::from).collect(),
    })
}

/// `{"start": 1, "end": 3}`, the key of `.[1:3]`.
pub fn slice_key(from: &Val, to: &Val) -> Val {
    let fields = [("start", from), ("end", to)];
    let fields = fields.map(|(k, v)| (k.to_string(), v.clone()));
    Val::object(fields.into_iter().collect())
}

/// The places a slice of something so long goes from and to.
fn bounds(key: &Val, len: usize) -> Result<Option<(usize, usize)>, Stop> {
    let Val::Object(o) = key else {
        return Ok(None);
    };
    let (Some(from), Some(to)) = (o.get("start"), o.get("end")) else {
        return fail("Start and end indices of an array slice must be numbers");
    };
    let len = len as i64;
    let place = |v: &Val, none: i64, to: fn(&Num) -> i64| -> Result<i64, Stop> {
        if v.is_null() {
            return Ok(none);
        }
        let Val::Num(_) = v else {
            return fail("Start and end indices of an array slice must be numbers");
        };
        let n = to(&number(v)?);
        let n = if n < 0 { n.saturating_add(len) } else { n };
        Ok(n.clamp(0, len))
    };
    let (from, to) = (place(from, 0, down)?, place(to, len, up)?);
    Ok(Some((from as usize, from.max(to) as usize)))
}

pub fn wrong_key(v: &Val, key: &Val) -> Stop {
    let why = format!("Cannot index {} with {}", kind(v), said(key));
    Stop::Fail(Val::from(why))
}

/// So many characters of a text from a place.
fn part_of(t: &str, from: usize, to: usize) -> &str {
    let at = |n: usize| t.char_indices().nth(n).map_or(t.len(), |c| c.0);
    match t.is_ascii() {
        true => &t[from.min(t.len())..to.min(t.len())],
        false => &t[at(from)..at(to)],
    }
}

/// What stands in a value under a key: a name, a place counted from 0, a
/// slice.
pub fn get(v: &Val, key: &Val) -> V {
    Ok(match (v, key) {
        (Val::Object(o), Val::Text(k)) => o.get(k).cloned().unwrap_or(Val::Null),
        (Val::List(l), Val::Num(_)) => {
            let i = down(&number(key)?);
            let i = if i < 0 { i + l.len() as i64 } else { i };
            let found = usize::try_from(i).ok().and_then(|i| l.get(i));
            found.cloned().unwrap_or(Val::Null)
        }
        (Val::Null, Val::Text(_) | Val::Num(_) | Val::Object(_)) => Val::Null,
        (Val::List(l), Val::Object(_)) => match bounds(key, l.len())? {
            Some((from, to)) => Val::List(l.part(from, to - from)),
            None => Val::Null,
        },
        (Val::Text(t), Val::Object(_)) => match bounds(key, t.chars().count())? {
            Some((from, to)) => Val::from(part_of(t, from, to)),
            None => Val::Null,
        },
        (Val::List(_), Val::List(_)) => indices(v, key)?,
        _ => return Err(wrong_key(v, key)),
    })
}

pub fn path(v: &Val) -> Result<Vec<Val>, Stop> {
    match v {
        Val::List(l) => Ok(l.iter().cloned().collect()),
        _ => fail("Path must be specified as an array"),
    }
}

pub fn get_path(v: &Val, path: &[Val]) -> V {
    let mut at = v.clone();
    for key in path {
        if at.is_null() {
            return Ok(Val::Null);
        }
        at = get(&at, key)?;
    }
    Ok(at)
}

/// The value with another at the end of a path, made on the way where there
/// is nothing.
pub fn set_path(mut v: Val, path: &[Val], new: Val) -> V {
    let Some((key, rest)) = path.split_first() else {
        return Ok(new);
    };
    if rest.is_empty() {
        return set(v, key, new);
    }
    let inside = match (&mut v, key) {
        (of @ Val::Object(_), Val::Text(k)) => lent(of, k).unwrap_or(Val::Null),
        _ => get(&v, key)?,
    };
    // A place that cannot be is said before what would stand in it.
    let new = set_path(inside, rest, new)?;
    set(v, key, new)
}

fn set(v: Val, key: &Val, new: Val) -> V {
    held(match (v, key) {
        (v @ (Val::Object(_) | Val::Null), Val::Text(k)) => put(v, k, new),
        (v @ (Val::List(_) | Val::Null), Val::Num(_)) => {
            let l = match v {
                Val::List(l) => l,
                _ => List::default(),
            };
            let i = down(&number(key)?);
            let i = if i < 0 { i + l.len() as i64 } else { i };
            if i < 0 {
                return fail("Out of bounds negative array index");
            }
            if i > LONG {
                return fail("Array index too large");
            }
            let i = i as usize;
            let short = i.saturating_sub(l.len());
            let before = match short {
                0 => l.part(0, i),
                _ => l.and(&vec![Val::Null; short].into()),
            };
            let one: List = vec![new].into();
            Val::List(before.and(&one).and(&l.part(i + 1, usize::MAX)))
        }
        (v @ (Val::List(_) | Val::Null), Val::Object(_)) => {
            let l = match v {
                Val::List(l) => l,
                _ => List::default(),
            };
            let Val::List(new) = new else {
                return fail("A slice of an array can only be assigned another array");
            };
            let (from, to) = bounds(key, l.len())?.unwrap_or((0, 0));
            Val::List(l.part(0, from).and(&new).and(&l.part(to, usize::MAX)))
        }
        (v, key) => return Err(wrong_key(&v, key)),
    })
}

/// The value without what stands at each of the paths.
pub fn del_paths(v: Val, mut paths: Vec<Vec<Val>>) -> V {
    paths.sort_by(|a, b| {
        let mut each = a.iter().zip(b).map(|(a, b)| order(a, b));
        let first = each.find(|o| o.is_ne());
        first.unwrap_or_else(|| a.len().cmp(&b.len()))
    });
    match paths.first() {
        None => Ok(v),
        Some(first) if first.is_empty() => Ok(Val::Null),
        _ => without(v, &paths, 0),
    }
}

/// The same, of paths in order that are alike up to here.
fn without(mut v: Val, paths: &[Vec<Val>], from: usize) -> V {
    let mut gone = vec![];
    for alike in paths.chunk_by(|a, b| order(&a[from], &b[from]).is_eq()) {
        count("jq del")?;
        let key = &alike[0][from];
        // The shortest is the first: what goes whole takes the rest with it.
        if alike[0].len() == from + 1 {
            gone.push(key);
            continue;
        }
        if get(&v, key)?.is_null() {
            continue;
        }
        let inside = match (&mut v, key) {
            (of @ Val::Object(_), Val::Text(k)) => lent(of, k).unwrap_or(Val::Null),
            _ => get(&v, key)?,
        };
        v = set(v, key, without(inside, alike, from + 1)?)?;
    }
    if gone.is_empty() || v.is_null() {
        return Ok(v);
    }
    match v {
        Val::Object(mut o) => {
            for key in gone {
                let Val::Text(k) = key else {
                    return fail(format!("Cannot delete {} field of object", kind(key)));
                };
                if o.get(k).is_some() {
                    if let Val::Object(left) = Val::with(o.clone(), k, None) {
                        o = left;
                    }
                }
            }
            Ok(Val::Object(o))
        }
        // All at once: what goes does not move the place of what goes after.
        Val::List(l) => {
            let mut stays = vec![true; l.len()];
            for key in gone {
                match (key, bounds(key, l.len())?) {
                    (_, Some((from, to))) => stays[from..to].fill(false),
                    (Val::Num(_), None) => {
                        let i = down(&number(key)?);
                        let i = if i < 0 { i + l.len() as i64 } else { i };
                        if let Some(place) = usize::try_from(i).ok().and_then(|i| stays.get_mut(i))
                        {
                            *place = false;
                        }
                    }
                    _ => return fail(format!("Cannot delete {} element of array", kind(key))),
                }
            }
            let left = l.iter().zip(&stays).filter(|x| *x.1);
            Ok(Val::List(left.map(|x| x.0.clone()).collect()))
        }
        v => fail(format!("Cannot delete fields from {}", kind(&v))),
    }
}

/// The places another stands at: a text in a text, a list in a list, an item
/// in a list.
fn indices(v: &Val, of: &Val) -> V {
    let mut out = vec![];
    match (v, of) {
        (Val::Null, Val::List(_)) => return Ok(Val::Null),
        (Val::Text(t), Val::Text(of)) if !of.is_empty() => {
            let (mut from, mut chars) = (0, 0);
            while let Some(i) = t[from..].find(of.as_str()) {
                count("jq indices")?;
                chars += t[from..from + i].chars().count();
                out.push(Val::from(chars));
                // The next may begin inside this one.
                let one = t[from + i..].chars().next().map_or(1, char::len_utf8);
                (from, chars) = (from + i + one, chars + 1);
            }
        }
        (Val::Text(_), Val::Text(_)) => {}
        (Val::List(l), Val::List(of)) => {
            let last = (l.len() + 1).saturating_sub(of.len().max(1));
            for i in 0..if of.is_empty() { 0 } else { last } {
                let mut same = true;
                for (x, y) in l.part(i, of.len()).iter().zip(of.iter()) {
                    count("jq indices")?;
                    same &= order(x, y).is_eq();
                    if !same {
                        break;
                    }
                }
                if same {
                    out.push(Val::from(i));
                }
            }
        }
        (Val::List(l), of) => {
            for (i, x) in l.iter().enumerate() {
                if order(x, of).is_eq() {
                    out.push(Val::from(i));
                }
            }
        }
        _ => return get(v, of),
    }
    Ok(Val::from(out))
}

fn contains(a: &Val, b: &Val) -> Result<bool, Stop> {
    count("jq contains")?;
    Ok(match (a, b) {
        (Val::Object(a), Val::Object(b)) => {
            for (k, y) in b.fields() {
                match a.get(k) {
                    Some(x) if kind(x) == kind(y) && contains(x, y)? => {}
                    _ => return Ok(false),
                }
            }
            true
        }
        (Val::List(a), Val::List(b)) => {
            for y in b.iter() {
                let mut found = false;
                for x in a.iter() {
                    if kind(x) == kind(y) && contains(x, y)? {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Ok(false);
                }
            }
            true
        }
        (Val::Text(a), Val::Text(b)) => a.contains(b.as_str()),
        _ if kind(a) == kind(b) => order(a, b).is_eq(),
        _ => {
            return fail(format!(
                "{} and {} cannot have their containment checked",
                said(a),
                said(b)
            ))
        }
    })
}

/// As JSON, a number written as the language writes it.
pub fn json(v: &Val) -> String {
    fn write(v: &Val, out: &mut String) {
        match v {
            Val::Null => out.push_str("null"),
            Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Val::Num(n) => {
                let n = Num::of(n).map_or(n.clone(), |n| n.number());
                let _ = write!(out, "{n}");
            }
            Val::Text(s) => quoted(s, out),
            Val::List(l) => {
                out.push('[');
                for (i, x) in l.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(x, out);
                }
                out.push(']');
            }
            Val::Object(o) => {
                out.push('{');
                for (i, (k, x)) in o.fields().iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    quoted(k, out);
                    out.push(':');
                    write(x, out);
                }
                out.push('}');
            }
        }
    }
    fn quoted(s: &str, out: &mut String) {
        out.push_str(&serde_json::Value::from(s).to_string());
    }
    let mut out = String::new();
    write(v, &mut out);
    out
}

/// The text it is, or else its JSON.
fn text(v: &Val) -> String {
    match v {
        Val::Text(s) => s.to_string(),
        other => json(other),
    }
}

/// `@csv`, `@base64`…
pub fn format(name: &str, v: &Val) -> Result<String, Stop> {
    let row = |by: &str, one: fn(&Val) -> Option<String>| match v {
        Val::List(l) => {
            let mut cells = vec![];
            for x in l.iter() {
                match one(x) {
                    Some(cell) => cells.push(cell),
                    None => return fail(format!("{} is not valid in a csv row", said(x))),
                }
            }
            Ok(cells.join(by))
        }
        _ => fail(format!(
            "{} cannot be {name}-formatted, only an array can be",
            said(v)
        )),
    };
    let coded = |keep: &dyn Fn(u8) -> bool| {
        text(v).bytes().fold(String::new(), |mut out, b| {
            let _ = match keep(b) {
                true => write!(out, "{}", char::from(b)),
                false => write!(out, "%{b:02X}"),
            };
            out
        })
    };
    Ok(match name {
        "text" => text(v),
        "json" => json(v),
        "csv" => row(",", |v| match v {
            Val::Text(s) => Some(format!("\"{}\"", s.replace('"', "\"\""))),
            Val::Null => Some(String::new()),
            Val::Bool(_) | Val::Num(_) => Some(json(v)),
            _ => None,
        })?,
        "tsv" => row("\t", |v| match v {
            Val::Text(s) => Some(
                s.replace('\\', "\\\\")
                    .replace('\t', "\\t")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r"),
            ),
            Val::Null => Some(String::new()),
            Val::Bool(_) | Val::Num(_) => Some(json(v)),
            _ => None,
        })?,
        "html" => text(v)
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\'', "&apos;")
            .replace('"', "&quot;"),
        "uri" => coded(&|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b)),
        "urid" => match crate::members::url_decode(&text(v).replace('+', "%2B")) {
            Some(t) => t,
            None => return fail(format!("{} is not a valid uri encoding", said(v))),
        },
        "sh" => {
            let one = |v: &Val| match v {
                Val::Text(s) => Ok(format!("'{}'", s.replace('\'', "'\\''"))),
                Val::List(_) | Val::Object(_) => {
                    fail(format!("{} can not be escaped for shell", said(v)))
                }
                other => Ok(json(other)),
            };
            match v {
                Val::List(l) => {
                    let all: Result<Vec<_>, _> = l.iter().map(one).collect();
                    all?.join(" ")
                }
                other => one(other)?,
            }
        }
        "base64" => base64::engine::general_purpose::STANDARD.encode(text(v)),
        "base64d" => {
            let t = text(v);
            let bare = t.trim_end_matches('=');
            match base64::engine::general_purpose::STANDARD_NO_PAD.decode(bare) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(_) => return fail(format!("{} is not valid base64 data", said(v))),
            }
        }
        "base32" => base32(text(v).as_bytes()),
        "base32d" => match from_base32(&text(v)) {
            Some(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            None => return fail(format!("{} is not valid base32 data", said(v))),
        },
        _ => return fail(format!("{name} is not a valid format")),
    })
}

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    for five in bytes.chunks(5) {
        let mut all = [0u8; 8];
        all[3..3 + five.len()].copy_from_slice(five);
        let n = u64::from_be_bytes(all);
        for i in 0..8 {
            let c = BASE32[(n >> (35 - 5 * i) & 31) as usize];
            let there = i * 5 < five.len() * 8;
            out.push(if there { char::from(c) } else { '=' });
        }
    }
    out
}

fn from_base32(t: &str) -> Option<Vec<u8>> {
    let (mut out, mut held, mut bits) = (vec![], 0u32, 0);
    for c in t.trim_end_matches('=').bytes() {
        let n = BASE32.iter().position(|b| *b == c)? as u32;
        (held, bits) = (held << 5 | n, bits + 5);
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// `range(from; to; by)`
pub fn range(
    from: &Val,
    to: &Val,
    by: &Val,
    out: &mut dyn FnMut(Val) -> Result<(), Stop>,
) -> Result<(), Stop> {
    let all = [from, to, by];
    if all.iter().any(|v| !matches!(v, Val::Num(_))) {
        return fail("Range bounds must be numeric");
    }
    if let [Some(mut at), Some(to), Some(by)] = all.map(Val::as_i64) {
        while (by > 0 && at < to) || (by < 0 && at > to) {
            count("jq range")?;
            out(Val::from(at))?;
            match at.checked_add(by) {
                Some(next) => at = next,
                None => return Ok(()),
            }
        }
        return Ok(());
    }
    let (mut at, to, by) = (number(from)?, number(to)?, number(by)?);
    let goes = by.sign();
    while (goes > 0 && at.order(&to).is_lt()) || (goes < 0 && at.order(&to).is_gt()) {
        count("jq range")?;
        out(Val::Num(at.number()))?;
        let next = at.plus(&by).map_err(|why| Stop::Fail(Val::from(why)))?;
        if next.order(&at).is_eq() {
            return fail("`range` goes by a step too small to count with");
        }
        at = next;
    }
    Ok(())
}

fn list<'v>(v: &'v Val, what: &str) -> Result<&'v List, Stop> {
    match v {
        Val::List(l) => Ok(l),
        _ => fail(format!(
            "{} cannot be {what}, as it is not an array",
            said(v)
        )),
    }
}

/// A list by what was worked out for each of its items: in order, in groups,
/// the least, the most.
fn by(v: &Val, keys: &Val, what: &str) -> V {
    let named = match what {
        "group" => "grouped",
        _ => "sorted",
    };
    let (items, keys) = (list(v, named)?, list(keys, named)?);
    let mut all: Vec<(&Val, &Val)> = keys.iter().zip(items.iter()).collect();
    Ok(match what {
        "min" | "max" => {
            let mut best: Option<(&Val, &Val)> = None;
            for x in all {
                let less = best.is_some_and(|b| order(x.0, b.0).is_lt());
                if best.is_none() || less == (what == "min") {
                    best = Some(x);
                }
            }
            best.map_or(Val::Null, |b| b.1.clone())
        }
        _ => {
            all.sort_by(|a, b| order(a.0, b.0));
            if what == "sort" {
                return Ok(Val::List(all.iter().map(|x| x.1.clone()).collect()));
            }
            let groups = all.chunk_by(|a, b| order(a.0, b.0).is_eq());
            let group = |g: &[(&Val, &Val)]| Val::List(g.iter().map(|x| x.1.clone()).collect());
            Val::List(groups.map(group).collect())
        }
    })
}

fn flat(l: &List, depth: i64, out: &mut Vec<Val>) {
    for x in l.iter() {
        match x {
            Val::List(inside) if depth > 0 => flat(inside, depth - 1, out),
            _ => out.push(x.clone()),
        }
    }
}

/// A pattern, as its flags say it is read, and whether every place is
/// wanted, and whether an empty one is.
fn pattern(v: &Val, re: &Val, flags: &Val) -> Result<(regex::Regex, bool, bool), Stop> {
    let not_text = |v: &Val| {
        fail(format!(
            "{} cannot be matched, as it is not a string",
            said(v)
        ))
    };
    if !matches!(v, Val::Text(_)) {
        return not_text(v);
    }
    // `test(["a", "gi"])`
    let (re, flags) = match re {
        Val::List(l) if l.len() > 1 => (l.get(0).unwrap_or(re), l.get(1).unwrap_or(flags)),
        Val::List(l) if l.len() == 1 => (l.get(0).unwrap_or(re), flags),
        _ => (re, flags),
    };
    let Val::Text(re) = re else {
        return not_text(re);
    };
    let flags = match flags {
        Val::Null => "",
        Val::Text(f) => f.as_str(),
        other => return fail(format!("{} is not a string", said(other))),
    };
    let (mut all, mut empty, mut set) = (false, true, String::new());
    for f in flags.chars() {
        match f {
            'g' => all = true,
            'n' => empty = false,
            'i' | 'x' => set.push(f),
            // To jq, `s` is how `^` and `$` are read anyway.
            's' | 'l' => {}
            'p' => set.push('s'),
            _ => return fail(format!("{flags} is not a valid modifier string")),
        }
    }
    let written = match set.is_empty() {
        true => re.to_string(),
        false => format!("(?{set}){re}"),
    };
    match crate::members::pattern(&written) {
        Ok(p) => Ok((p, all, empty)),
        Err(why) => fail(why),
    }
}

/// Counts the characters before a place, going on from the last asked.
struct Chars<'t> {
    text: &'t str,
    at: usize,
    chars: usize,
}

impl Chars<'_> {
    fn to(&mut self, at: usize) -> usize {
        if at < self.at {
            return self.text[..at].chars().count();
        }
        self.chars += self.text[self.at..at].chars().count();
        self.at = at;
        self.chars
    }
}

/// Each place a pattern is found at, as jq says it.
fn found(v: &Val, re: &Val, flags: &Val) -> Result<Vec<(Val, std::ops::Range<usize>)>, Stop> {
    let (p, all, empty) = pattern(v, re, flags)?;
    let Val::Text(t) = v else { return Ok(vec![]) };
    let mut chars = Chars {
        text: t,
        at: 0,
        chars: 0,
    };
    let (mut out, mut from) = (vec![], 0);
    while let Some(c) = p.captures_at(t, from) {
        count("jq match")?;
        let Some(m) = c.get(0) else { break };
        // An empty one may stand right after another.
        let one = t[m.end()..].chars().next().map(char::len_utf8);
        let over = m.is_empty() && one.is_none();
        from = m.end() + if m.is_empty() { one.unwrap_or(0) } else { 0 };
        if m.is_empty() && !empty {
            match over {
                true => break,
                false => continue,
            }
        }
        let mut place = |m: Option<regex::Match>| {
            let (at, long, said) = match m {
                Some(m) => (
                    Val::from(chars.to(m.start())),
                    m.as_str().chars().count(),
                    Val::from(m.as_str()),
                ),
                None => (Val::from(-1i64), 0, Val::Null),
            };
            let fields = [("offset", at), ("length", long.into()), ("string", said)];
            fields
                .map(|(k, v)| (k.to_string(), v))
                .into_iter()
                .collect::<Fields>()
        };
        let mut whole = place(Some(m));
        let groups = p.capture_names().enumerate().skip(1).map(|(i, name)| {
            let mut group = place(c.get(i));
            group.insert("name".into(), name.map_or(Val::Null, Val::from));
            Val::object(group)
        });
        let groups: Vec<Val> = groups.collect();
        whole.insert("captures".into(), Val::from(groups));
        out.push((Val::object(whole), m.range()));
        if !all || over {
            break;
        }
    }
    Ok(out)
}

/// Seconds since 1970 as `[year, month from 0, day, hours, minutes, seconds,
/// day of the week, day of the year]`.
fn broken(v: &Val) -> V {
    let Val::Num(_) = v else {
        return fail("gmtime() requires a number");
    };
    let n = number(v)?;
    let secs = down(&n);
    let Some(d) = DateTime::<Utc>::from_timestamp(secs, 0) else {
        return fail("error converting number of seconds since epoch to datetime");
    };
    let part = made(Ok(n)).and_then(|n| two(Op::Sub, n, Val::from(secs)))?;
    let seconds = two(Op::Add, Val::from(i64::from(d.second())), part)?;
    Ok(parts(d.naive_utc(), seconds))
}

fn parts(d: NaiveDateTime, seconds: Val) -> Val {
    let whole = |n: u32| Val::from(i64::from(n));
    Val::from(vec![
        Val::from(i64::from(d.year())),
        whole(d.month0()),
        whole(d.day()),
        whole(d.hour()),
        whole(d.minute()),
        seconds,
        whole(d.weekday().num_days_from_sunday()),
        whole(d.ordinal0()),
    ])
}

fn moment(v: &Val, name: &str) -> Result<DateTime<Utc>, Stop> {
    let at = match v {
        Val::Num(_) => broken(v)?,
        _ => v.clone(),
    };
    let Val::List(l) = &at else {
        return fail(format!("{name} requires array inputs"));
    };
    let mut n = vec![];
    for x in l.iter().take(6) {
        match x {
            Val::Num(_) => n.push(down(&number(x)?)),
            _ => return fail(format!("{name} requires parsed datetime inputs")),
        }
    }
    // What is not said of a moment is nought, and the year 1900.
    if n.is_empty() {
        n.push(1900);
    }
    n.resize(6, 0);
    let [y, m, d, hours, minutes, seconds] = n[..] else {
        return fail(format!("{name} requires parsed datetime inputs"));
    };
    // The 14th month is the second of the next year, as for `mktime`.
    let day = || {
        let months = y.checked_mul(12)?.checked_add(m)?;
        let year = i32::try_from(months.div_euclid(12)).ok()?;
        let first = NaiveDate::from_ymd_opt(year, months.rem_euclid(12) as u32 + 1, 1)?;
        let first = first.and_time(NaiveTime::MIN).and_utc().timestamp();
        let rest = [(d.checked_sub(1)?, 86_400), (hours, 3_600), (minutes, 60)];
        let rest = rest
            .iter()
            .try_fold(seconds, |n, (x, by)| n.checked_add(x.checked_mul(*by)?))?;
        DateTime::<Utc>::from_timestamp(first.checked_add(rest)?, 0)
    };
    match day() {
        Some(d) => Ok(d),
        None => fail("invalid gmtime representation"),
    }
}

fn read_moment(t: &str, said: &str) -> V {
    use chrono::format::{parse, Parsed, StrftimeItems};
    let mut p = Parsed::new();
    if parse(&mut p, t, StrftimeItems::new(said)).is_err() {
        return fail(format!("date {t:?} does not match format {said:?}"));
    }
    let _ = (p.year.is_none() && p.year_mod_100.is_none() && p.timestamp.is_none())
        .then(|| p.set_year(1900));
    if p.ordinal.is_none() && p.timestamp.is_none() && p.to_naive_date().is_err() {
        let _ = p.month.is_none().then(|| p.set_month(1));
        let _ = p.day.is_none().then(|| p.set_day(1));
    }
    let _ = p.hour_mod_12.is_none().then(|| p.set_hour(0));
    let _ = p.minute.is_none().then(|| p.set_minute(0));
    let _ = p.second.is_none().then(|| p.set_second(0));
    let away = p.offset.unwrap_or(0);
    let at = match (p.timestamp, p.to_naive_date(), p.to_naive_time()) {
        (Some(secs), ..) => DateTime::<Utc>::from_timestamp(secs, 0),
        (_, Ok(d), Ok(t)) => {
            let secs = d.and_time(t).and_utc().timestamp() - i64::from(away);
            DateTime::<Utc>::from_timestamp(secs, 0)
        }
        _ => None,
    };
    match at {
        Some(at) => Ok(parts(at.naive_utc(), Val::from(i64::from(at.second())))),
        None => fail(format!("date {t:?} does not match format {said:?}")),
    }
}

/// `{"key": …, "value": …}`, as `from_entries` reads it.
fn entry(all: Val, x: &Val) -> V {
    let named = |names: &[&str]| match x {
        Val::Object(o) => Ok(names.iter().find_map(|k| o.get(k)).cloned()),
        _ => Err(wrong_key(x, &Val::from("key"))),
    };
    // A key that is `false` is one, one that is null is looked for on.
    let key = ["key", "k", "name", "Name", "Key", "K"];
    let key = match named(&key)? {
        Some(Val::Text(k)) => k.to_string(),
        Some(v @ (Val::Bool(_) | Val::Num(_))) => json(&v),
        Some(Val::Null) | None => match x {
            Val::Object(o) if key.iter().any(|k| o.get(k).is_some()) => "null".into(),
            _ => return fail("Cannot use null (null) as object key"),
        },
        Some(v) => return fail(format!("Cannot use {} as object key", said(&v))),
    };
    let v = named(&["value", "v", "Value", "V"])?.unwrap_or(Val::Null);
    Ok(put(all, &key, v))
}

/// A function of the engine that is asked of a value, with others.
pub fn call(name: &str, v: &Val, given: &[Val]) -> V {
    let texts = |what: &str| match (v, given) {
        (Val::Text(t), [Val::Text(x)]) => Ok((t.clone(), x.clone())),
        _ => fail(format!("{name}() {what}")),
    };
    let only = |what: &str| match v {
        Val::Text(t) => Ok(t.clone()),
        _ => fail(format!("{} {what}", said(v))),
    };
    let first = given.first().unwrap_or(&Val::Null);
    Ok(match name {
        "not" => Val::Bool(!truth(v)),
        "type" => Val::from(kind(v)),
        "length" => match v {
            Val::Null => Val::from(0i64),
            Val::Num(_) if number(v)?.sign() < 0 => negated(v)?,
            Val::Num(_) => v.clone(),
            Val::Text(t) => Val::from(t.chars().count()),
            Val::List(l) => Val::from(l.len()),
            Val::Object(o) => Val::from(o.len()),
            Val::Bool(_) => return fail(format!("{} has no length", said(v))),
        },
        "utf8bytelength" => Val::from(only("only strings have UTF-8 byte length")?.len()),
        "keys" | "keys_unsorted" => match v {
            Val::Object(o) => {
                let mut keys: Vec<&String> = o.fields().keys().collect();
                if name == "keys" {
                    keys.sort_unstable();
                }
                Val::List(keys.iter().map(|k| Val::from(k.as_str())).collect())
            }
            Val::List(l) => Val::List((0..l.len()).map(Val::from).collect()),
            _ => return fail(format!("{} has no keys", said(v))),
        },
        "has" => Val::Bool(match (v, first) {
            (Val::Object(o), Val::Text(k)) => o.get(k).is_some(),
            (Val::List(l), Val::Num(_)) => {
                let i = number(first)?;
                i.sign() >= 0 && down(&i) < l.len() as i64
            }
            (Val::Null, _) => false,
            _ => {
                return fail(format!(
                    "Cannot check whether {} has a {} key",
                    kind(v),
                    kind(first)
                ))
            }
        }),
        "contains" => Val::Bool(contains(v, first)?),
        "indices" => indices(v, first)?,
        "tojson" => Val::from(json(v)),
        "tostring" => Val::from(text(v)),
        "fromjson" => {
            let Val::Text(t) = v else {
                return fail(format!("{} only strings can be parsed", said(v)));
            };
            match serde_json::from_str::<serde_json::Value>(t) {
                Ok(v) => Val::from(v),
                Err(why) => return fail(format!("{why} (while parsing {})", brief(v))),
            }
        }
        "tonumber" => match v {
            Val::Num(_) => v.clone(),
            Val::Text(t) => match t.trim().parse::<i64>().ok() {
                Some(n) => Val::from(n),
                None => match Num::parse(t) {
                    Some(n) => Val::Num(n.number()),
                    None => return fail(format!("{} cannot be parsed as a number", said(v))),
                },
            },
            _ => return fail(format!("{} cannot be parsed as a number", said(v))),
        },
        "toboolean" => match (v, v.as_str()) {
            (Val::Bool(_), _) => v.clone(),
            (_, Some("true")) => Val::Bool(true),
            (_, Some("false")) => Val::Bool(false),
            _ => return fail(format!("{} cannot be parsed as a boolean", said(v))),
        },
        "_case" => match v {
            Val::Text(t) if truth(first) => Val::from(t.to_ascii_uppercase()),
            Val::Text(t) => Val::from(t.to_ascii_lowercase()),
            _ => return fail("explode input must be a string"),
        },
        "explode" => match v {
            Val::Text(t) => Val::List(t.chars().map(|c| Val::from(i64::from(c as u32))).collect()),
            _ => return fail("explode input must be a string"),
        },
        "implode" => {
            let Val::List(l) = v else {
                return fail("implode input must be an array");
            };
            let mut out = String::new();
            for x in l.iter() {
                if !matches!(x, Val::Num(_)) {
                    return fail(format!(
                        "{} can't be imploded, unicode codepoint needs to be numeric",
                        said(x)
                    ));
                }
                let c = u32::try_from(down(&number(x)?))
                    .ok()
                    .and_then(char::from_u32);
                out.push(c.unwrap_or('\u{fffd}'));
            }
            Val::from(out)
        }
        "ltrimstr" | "rtrimstr" => match (v, first) {
            (Val::Text(t), Val::Text(x)) => {
                let cut = match name {
                    "ltrimstr" => t.strip_prefix(x.as_str()),
                    _ => t.strip_suffix(x.as_str()),
                };
                cut.map_or(v.clone(), Val::from)
            }
            _ => {
                let asked = if name == "ltrimstr" {
                    "startswith"
                } else {
                    "endswith"
                };
                return fail(format!("{asked}() requires string inputs"));
            }
        },
        "trim" | "ltrim" | "rtrim" => {
            let t = only("cannot be trimmed")?;
            Val::from(match name {
                "trim" => t.trim(),
                "ltrim" => t.trim_start(),
                _ => t.trim_end(),
            })
        }
        "startswith" => {
            let (t, x) = texts("requires string inputs")?;
            Val::Bool(t.starts_with(x.as_str()))
        }
        "endswith" => {
            let (t, x) = texts("requires string inputs")?;
            Val::Bool(t.ends_with(x.as_str()))
        }
        "split" if given.len() == 1 => match (v, first) {
            (Val::Text(t), Val::Text(x)) => cut(t, x),
            _ => return fail("split input and separator must be strings"),
        },
        "split" => {
            let flags = two(Op::Add, Val::from("g"), given[1].clone())?;
            let places = found(v, first, &flags)?;
            let Val::Text(t) = v else {
                return Ok(Val::Null);
            };
            let mut from = 0;
            let mut out: Vec<Val> = vec![];
            for (_, at) in places {
                out.push(Val::from(&t[from..at.start]));
                from = at.end;
            }
            out.push(Val::from(&t[from..]));
            Val::from(out)
        }
        // What `sub` puts together again: before each place, and after all.
        "_edits" => {
            let places = found(v, first, &given[1])?;
            let Val::Text(t) = v else {
                return Ok(Val::Null);
            };
            let (mut from, mut out) = (0, vec![]);
            for (m, at) in places {
                let mut names = Fields::new();
                if let Some(Val::List(groups)) = m.get("captures") {
                    for g in groups.iter() {
                        if let Some(Val::Text(name)) = g.get("name") {
                            let said = g.get("string").cloned().unwrap_or(Val::Null);
                            names.insert(name.to_string(), said);
                        }
                    }
                }
                out.push(Val::from(vec![
                    Val::from(&t[from..at.start]),
                    Val::object(names),
                ]));
                from = at.end;
            }
            Val::from(vec![Val::from(out), Val::from(&t[from..])])
        }
        "_match" if truth(&given[2]) => {
            let (p, _, empty) = pattern(v, first, &given[1])?;
            let t = v.as_str().unwrap_or("");
            Val::Bool(match empty {
                true => p.is_match(t),
                false => p.find_iter(t).any(|m| !m.is_empty()),
            })
        }
        "_match" => {
            let places = found(v, first, &given[1])?;
            held(Val::List(places.into_iter().map(|m| m.0).collect()))?
        }
        "join" => {
            let all: Vec<Val> = match v {
                Val::List(l) => l.iter().cloned().collect(),
                Val::Object(o) => o.fields().values().cloned().collect(),
                _ => return fail(format!("Cannot iterate over {}", said(v))),
            };
            let mut out: Option<Val> = None;
            for x in &all {
                count("jq join")?;
                let x = match x {
                    Val::Null => Val::from(""),
                    Val::Bool(_) | Val::Num(_) => Val::from(json(x)),
                    _ => x.clone(),
                };
                let so_far = match out {
                    None => Val::from(""),
                    Some(t) => two(Op::Add, t, first.clone())?,
                };
                out = Some(two(Op::Add, so_far, x)?);
            }
            out.unwrap_or_else(|| Val::from(""))
        }
        "flatten" => {
            let depth = whole(first, name)?;
            if depth < 0 {
                return fail("flatten depth must not be negative");
            }
            let mut out = vec![];
            match v {
                Val::List(l) => flat(l, depth, &mut out),
                Val::Object(o) => flat(&o.fields().values().cloned().collect(), depth, &mut out),
                _ => return fail(format!("Cannot iterate over {}", said(v))),
            }
            Val::from(out)
        }
        "reverse" => match v {
            Val::Null => Val::from(vec![]),
            Val::Object(o) if o.len() == 0 => Val::from(vec![]),
            Val::Text(t) => Val::from(t.chars().rev().collect::<String>()),
            Val::List(l) => {
                let mut all: Vec<Val> = l.iter().cloned().collect();
                all.reverse();
                Val::from(all)
            }
            _ => return fail(format!("Cannot reverse {}", said(v))),
        },
        "to_entries" => {
            let one = |k: Val, v: &Val| {
                let both = [("key".to_string(), k), ("value".to_string(), v.clone())];
                Val::object(both.into_iter().collect())
            };
            Val::List(match v {
                Val::Object(o) => {
                    let all = o.fields().iter();
                    all.map(|(k, v)| one(Val::from(k.as_str()), v)).collect()
                }
                Val::List(l) => {
                    let all = l.iter().enumerate();
                    all.map(|(i, v)| one(Val::from(i), v)).collect()
                }
                _ => return fail(format!("{} has no keys", said(v))),
            })
        }
        "from_entries" => {
            let mut all = Val::object(Fields::new());
            let of = match v {
                Val::List(l) => l.clone(),
                Val::Object(o) => o.fields().values().cloned().collect(),
                _ => return fail(format!("Cannot iterate over {}", said(v))),
            };
            for x in of.iter() {
                all = entry(all, x)?;
            }
            all
        }
        "setpath" => held(set_path(v.clone(), &path(first)?, given[1].clone())?)?,
        "delpaths" => {
            let Val::List(l) = first else {
                return fail("Paths must be specified as an array");
            };
            let paths: Result<Vec<_>, _> = l.iter().map(path).collect();
            del_paths(v.clone(), paths?)?
        }
        "_by" => by(v, first, given[1].as_str().unwrap_or("sort"))?,
        "bsearch" => {
            let l = list(v, "searched from")?;
            let (mut from, mut to) = (0, l.len());
            while from < to {
                let half = from.midpoint(to);
                let at = l.get(half).unwrap_or(&Val::Null);
                match order(at, first) {
                    Ordering::Equal => return Ok(Val::from(half)),
                    Ordering::Less => from = half + 1,
                    Ordering::Greater => to = half,
                }
            }
            Val::from(-1 - from as i64)
        }
        "gmtime" => broken(v)?,
        "mktime" => match v {
            Val::List(_) => Val::from(moment(v, name)?.timestamp()),
            _ => return fail("mktime requires array inputs"),
        },
        "strftime" => {
            let Val::Text(said) = first else {
                return fail("strftime/1 requires a string format");
            };
            if !matches!(v, Val::Num(_) | Val::List(_)) {
                return fail("strftime/1 requires parsed datetime inputs");
            }
            let mut out = String::new();
            match write!(out, "{}", moment(v, "strftime/1")?.format(said)) {
                Ok(()) => Val::from(out),
                Err(_) => return fail(format!("strftime/1: unknown format {said:?}")),
            }
        }
        "strptime" => match (v, first) {
            (Val::Text(t), Val::Text(said)) => read_moment(t, said)?,
            (Val::Text(_), _) => return fail("strptime/1 requires a string format"),
            _ => {
                return fail(format!(
                    "strptime/1 requires string inputs and arguments, not {}",
                    said(v)
                ))
            }
        },
        _ => return reckoned(name, v, given),
    })
}

/// `x` as a part from a half to one, times a power of two.
fn halves(x: f64) -> (f64, i32) {
    if x == 0.0 {
        return (0.0, 0);
    }
    // One too small to have all its digits is made larger first.
    let (x, less) = match x.abs() < f64::MIN_POSITIVE {
        true => (x * 2f64.powi(64), 64),
        false => (x, 0),
    };
    let bits = x.to_bits();
    let by = ((bits >> 52) & 0x7ff) as i32 - 1022;
    let part = f64::from_bits(bits & !(0x7ff << 52) | (1022 << 52));
    (part, by - less)
}

/// What is asked of numbers.
fn reckoned(name: &str, v: &Val, given: &[Val]) -> V {
    if let [a, b] = given {
        let (x, y) = (float(a)?, float(b)?);
        return match name {
            "pow" => {
                let (a, times) = (number(a)?, number(b)?);
                match (times.int(), a.sign()) {
                    (Some(n), s) if (-1_000..=1_000).contains(&n) && (n >= 0 || s != 0) => {
                        made(a.power(n))
                    }
                    _ => real(x.powf(y)),
                }
            }
            "atan2" => real(x.atan2(y)),
            "copysign" => real(x.copysign(y)),
            "fdim" => real(if x > y { x - y } else { 0.0 }),
            "drem" => match y == 0.0 {
                true => fail("`drem` by zero"),
                // What is left from the nearest multiple, the even one of two.
                false => real(x - y * (x / y).round_ties_even()),
            },
            // (Past these it is none, or without end.)
            "ldexp" | "scalb" | "scalbln" => {
                let by = y.trunc().clamp(-2200.0, 2200.0) as i32;
                let half = by / 2;
                real(x * 2f64.powi(half) * 2f64.powi(by - half))
            }
            "fmod" => match y == 0.0 {
                true => fail("`fmod` by zero"),
                false => made(number(a)?.left_by(&number(b)?)),
            },
            "fmin" => Ok(if order(a, b).is_gt() { b } else { a }.clone()),
            _ => Ok(if order(a, b).is_lt() { b } else { a }.clone()),
        };
    }
    if let [a, b, c] = given {
        return real(float(a)?.mul_add(float(b)?, float(c)?));
    }
    let (n, x) = (number(v)?, float(v)?);
    let whole = |n: i64| Ok(Val::from(n));
    // Without what follows its point.
    let cut = |n: &Num| if n.sign() < 0 { n.up() } else { n.down() };
    match name {
        "floor" => made(Ok(n.down())),
        "ceil" => made(Ok(n.up())),
        "trunc" => made(Ok(cut(&n))),
        "round" => made(n.rounded(0)),
        "rint" | "nearbyint" => real(x.round_ties_even()),
        "fabs" if n.sign() < 0 => negated(v),
        "fabs" => Ok(v.clone()),
        "sqrt" => match n.root() {
            Some(n) => Ok(Val::Num(n.number())),
            None => fail(format!("{} has no square root", said(v))),
        },
        "cbrt" => real(x.cbrt()),
        "exp" => real(x.exp()),
        "exp2" => real(x.exp2()),
        "exp10" => real(10f64.powf(x)),
        "log" => real(x.ln()),
        "log2" => real(x.log2()),
        "log10" => real(x.log10()),
        "sin" => real(x.sin()),
        "cos" => real(x.cos()),
        "tan" => real(x.tan()),
        "asin" => real(x.asin()),
        "acos" => real(x.acos()),
        "atan" => real(x.atan()),
        "sinh" => real(x.sinh()),
        "cosh" => real(x.cosh()),
        "tanh" => real(x.tanh()),
        "asinh" => real(x.asinh()),
        "acosh" => real(x.acosh()),
        "atanh" => real(x.atanh()),
        "expm1" => real(x.exp_m1()),
        "log1p" => real(x.ln_1p()),
        "logb" if x == 0.0 => fail("0 has no `logb`"),
        "logb" => whole(i64::from(halves(x).1) - 1),
        "significand" => real(halves(x).0 * 2.0),
        "frexp" => {
            let (part, by) = halves(x);
            Ok(Val::from(vec![real(part)?, Val::from(i64::from(by))]))
        }
        "modf" => {
            let below = cut(&n);
            let rest = made(n.minus(&below))?;
            Ok(Val::from(vec![rest, made(Ok(below))?]))
        }
        _ => fail(format!("jq has no function `{name}`")),
    }
}
