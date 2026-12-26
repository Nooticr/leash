//! jq, asked of a value: `order.jq(r".lines | map(.qty) | add")`.
//!
//! What other workflow tools write between two steps is most often jq. It is
//! read before the program is played, as the program itself is: a word that
//! is not there, a name nothing gives a value, a bracket left open are said
//! by `leash check`, where they stand. What a run of it may take is the
//! program's own `limit steps`, and a run that is cancelled stops it.
//!
//! It is the jq of the `jq` command, with these differences. Numbers are the
//! language's own: exact, so that `0.1 + 0.2` is `0.3`, and never without
//! end. It reads its input and what it is given, and nothing else: no clock,
//! no environment, no further input, so that an expression worked out again,
//! when a run is played again from its record, gives what it gave.

mod parse;
mod play;
mod value;

use crate::shared::Val;
use parse::{Def, Node};
use play::{At, Env, Play, Stop};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub use parse::Wrong;

const FORMATS: [&str; 12] = [
    "text", "json", "csv", "tsv", "html", "uri", "urid", "sh", "base64", "base64d", "base32",
    "base32d",
];

/// The functions the engine works out: how many each takes, and whether it
/// gives one value for one of each.
const ENGINE: [(&str, usize, bool); 104] = [
    ("empty", 0, false),
    ("error", 0, false),
    ("error", 1, false),
    ("path", 1, false),
    ("recurse", 1, false),
    ("while", 2, false),
    ("until", 2, false),
    ("repeat", 1, false),
    ("first", 1, false),
    ("last", 1, false),
    ("limit", 2, false),
    ("skip", 2, false),
    ("nth", 2, false),
    ("isempty", 1, false),
    ("any", 2, false),
    ("all", 2, false),
    ("range", 3, false),
    ("getpath", 1, true),
    ("not", 0, true),
    ("type", 0, true),
    ("length", 0, true),
    ("utf8bytelength", 0, true),
    ("keys", 0, true),
    ("keys_unsorted", 0, true),
    ("has", 1, true),
    ("contains", 1, true),
    ("indices", 1, true),
    ("tojson", 0, true),
    ("tostring", 0, true),
    ("fromjson", 0, true),
    ("tonumber", 0, true),
    ("toboolean", 0, true),
    ("_case", 1, true),
    ("explode", 0, true),
    ("implode", 0, true),
    ("ltrimstr", 1, true),
    ("rtrimstr", 1, true),
    ("trim", 0, true),
    ("ltrim", 0, true),
    ("rtrim", 0, true),
    ("startswith", 1, true),
    ("endswith", 1, true),
    ("split", 1, true),
    ("split", 2, true),
    ("join", 1, true),
    ("flatten", 1, true),
    ("reverse", 0, true),
    ("to_entries", 0, true),
    ("from_entries", 0, true),
    ("setpath", 2, true),
    ("delpaths", 1, true),
    ("_by", 2, true),
    ("_match", 3, true),
    ("_edits", 2, true),
    ("bsearch", 1, true),
    ("gmtime", 0, true),
    ("mktime", 0, true),
    ("strftime", 1, true),
    ("strptime", 1, true),
    ("pow", 2, true),
    ("atan2", 2, true),
    ("fmod", 2, true),
    ("fmin", 2, true),
    ("fmax", 2, true),
    ("floor", 0, true),
    ("ceil", 0, true),
    ("trunc", 0, true),
    ("round", 0, true),
    ("rint", 0, true),
    ("nearbyint", 0, true),
    ("fabs", 0, true),
    ("sqrt", 0, true),
    ("cbrt", 0, true),
    ("exp", 0, true),
    ("exp2", 0, true),
    ("exp10", 0, true),
    ("log", 0, true),
    ("log2", 0, true),
    ("log10", 0, true),
    ("sin", 0, true),
    ("cos", 0, true),
    ("tan", 0, true),
    ("atan", 0, true),
    ("asin", 0, true),
    ("acos", 0, true),
    ("sinh", 0, true),
    ("cosh", 0, true),
    ("tanh", 0, true),
    ("asinh", 0, true),
    ("acosh", 0, true),
    ("atanh", 0, true),
    ("expm1", 0, true),
    ("log1p", 0, true),
    ("logb", 0, true),
    ("significand", 0, true),
    ("frexp", 0, true),
    ("modf", 0, true),
    ("ldexp", 2, true),
    ("scalb", 2, true),
    ("scalbln", 2, true),
    ("copysign", 2, true),
    ("fdim", 2, true),
    ("drem", 2, true),
    ("fma", 3, true),
];

/// Those of the `jq` command that read something besides the input, or give
/// what no value of the language can be.
const REACHES: [&str; 18] = [
    "now",
    "localtime",
    "strflocaltime",
    "env",
    "input",
    "inputs",
    "debug",
    "stderr",
    "input_filename",
    "input_line_number",
    "halt",
    "halt_error",
    "nan",
    "infinite",
    "get_search_list",
    "modulemeta",
    "builtins",
    "$ENV",
];

/// The longest program there is.
const LONGEST: usize = 20_000;

type Names = HashMap<(String, usize), usize>;

/// The functions of jq that are written in jq, read once.
fn own() -> &'static (Vec<Def>, Names) {
    static OWN: OnceLock<(Vec<Def>, Names)> = OnceLock::new();
    OWN.get_or_init(|| {
        parse::defs(include_str!("jq/own.jq"))
            .unwrap_or_else(|(at, why)| unreachable!("own.jq, at {at}: {why}"))
    })
}

/// A program that was read, and the names it is given.
pub struct Program {
    names: Vec<String>,
    says: Node,
}

/// Reads a program that is given the values of these names, or says where it
/// cannot be read, and why. The last few are kept.
pub fn read(text: &str, names: &[String]) -> Result<Arc<Program>, Wrong> {
    type Kept = Mutex<HashMap<(String, Vec<String>), Arc<Program>>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    if text.len() > LONGEST {
        let why = format!("a jq program is at most {LONGEST} letters long");
        return Err((LONGEST, why));
    }
    let kept = KEPT.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (text.to_string(), names.to_vec());
    if let Some(p) = kept.lock().ok().and_then(|k| k.get(&key).cloned()) {
        return Ok(p);
    }
    // A long one may go deep: it is read, and given up, where there is room.
    let begin = || parse::read(text, names, &own().1);
    let read = match text.len() > 500 {
        true => crate::stackless::on_a_large_stack(begin).map_err(|why| (0, why))?,
        false => begin(),
    };
    let p = Arc::new(Program {
        names: names.to_vec(),
        says: read?,
    });
    if let Ok(mut k) = kept.lock() {
        if k.len() > 256 {
            k.clear();
        }
        k.insert(key, p.clone());
    }
    Ok(p)
}

fn play(p: &Program, v: &Val, given: &[Val], most: Option<usize>, deep: usize) -> Played {
    let play = Play::new(&own().0, deep);
    let names = p.names.iter().zip(given);
    let env = names.fold(Env::new(), |env, (name, v)| env.var(name, v.clone()));
    let mut out = vec![];
    let done = play.go(&p.says, &env, At::off(v.clone()), &mut |x| {
        out.push(x.v);
        match most {
            Some(most) if out.len() > most => Err(Stop::Done),
            _ => Ok(()),
        }
    });
    match done {
        Ok(()) | Err(Stop::Done) => Ok(out),
        Err(why) => Err(why),
    }
}

type Played = Result<Vec<Val>, Stop>;

/// Each value a program gives, asked of one; no more than `most` and one.
fn values(
    text: &str,
    v: &Val,
    given: &[(String, Val)],
    most: Option<usize>,
) -> Result<Vec<Val>, String> {
    let (names, given): (Vec<String>, Vec<Val>) = given.iter().cloned().unzip();
    let p = read(text, &names).map_err(|(_, why)| format!("jq: {why}"))?;
    let done = match play(&p, v, &given, most, play::NEAR) {
        Err(Stop::Deep) => {
            crate::stackless::on_a_large_stack(|| play(&p, v, &given, most, play::FAR))?
        }
        done => done,
    };
    done.map_err(|why| match why {
        Stop::Fail(Val::Text(why)) => format!("jq: {why}"),
        Stop::Fail(v) => format!("jq: error {}", value::brief(&v)),
        Stop::Over(why) => why,
        Stop::Break(_) | Stop::Deep | Stop::Done => "jq: it broke off".to_string(),
    })
}

/// The one value a program gives, or none when it gives none, or null.
pub fn one(text: &str, v: &Val, given: &[(String, Val)]) -> Result<Val, String> {
    let mut all = values(text, v, given, Some(1))?;
    match all.len() {
        0 => Ok(Val::Null),
        1 => Ok(all.remove(0)),
        _ => Err("jq: it gives more than one value: `.jq_all(…)` gives them all, in a list".into()),
    }
}

/// Every value it gives, in order.
pub fn all(text: &str, v: &Val, given: &[(String, Val)]) -> Result<Val, String> {
    values(text, v, given, None).map(Val::from)
}

#[cfg(test)]
mod tests;
