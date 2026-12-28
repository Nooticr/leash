//! What must not stay written down.
//!
//! Two kinds of things, held apart:
//!
//! - **Keys.** The values of the variables a program names as keys, and of
//!   any variable of the machine that is plainly one (`*_API_KEY`, `*_TOKEN`,
//!   `*_SECRET`, `*_PASSWORD`), are never written to a journal, and are
//!   taken out of what a failing service says before an agent or a person
//!   reads it: services echo the key they were given more often than they
//!   should. This is always on and has no setting.
//! - **Personal data**, by what it looks like: email addresses, card numbers,
//!   IBANs, telephone numbers, social security numbers. A program that
//!   handles customers' mail says (`policy { redact emails, cards after 7d }`)
//!   which of these a finished run's journal must no longer hold, and after
//!   how long; `retention.rs` does it.

use serde_json::Value;
use std::sync::Mutex;

/// Names of variables the program says hold a key, beside the ones every
/// machine is searched for.
static NAMED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A value shorter than this is never taken for a key: `1`, `true`, `prod`
/// would be taken out of every line.
const SHORTEST: usize = 8;

/// The program says these variables hold keys.
pub fn register<I: IntoIterator<Item = String>>(names: I) {
    let mut all = NAMED.lock().unwrap();
    for n in names {
        if !all.contains(&n) {
            all.push(n);
        }
    }
}

pub fn looks_like_a_key(name: &str) -> bool {
    // A tenant's own key in a variable of the machine, `NOOTICR_TOKEN__ACME`,
    // is the key its first part says it is.
    let n = name.to_ascii_uppercase();
    let n = n.split("__").next().unwrap_or(&n).to_string();
    [
        "_KEY",
        "_TOKEN",
        "_SECRET",
        "_PASSWORD",
        "_PASSWD",
        "_CREDENTIALS",
    ]
    .iter()
    .any(|s| n.ends_with(s))
        || ["API_KEY", "ACCESS_KEY", "SECRET_KEY", "PRIVATE_KEY"]
            .iter()
            .any(|s| n.contains(s))
        || matches!(n.as_str(), "HF_TOKEN" | "LEASH_TOKEN" | "PGPASSWORD")
}

/// The keys of the tenant a run works for (`tenant::key`): taken out like the
/// machine's. Held by the run, not the process, since a server works for many
/// tenants: a list of every tenant's keys would be read on every line. The
/// threads of one run have the same (`Theirs::here`, by its journal).
#[derive(Clone, Default)]
pub struct Theirs(std::sync::Arc<Mutex<Tenant>>);

#[derive(Default)]
struct Tenant {
    /// Its name, and the folder its runs and its own keys are in.
    who: Option<(String, Option<std::path::PathBuf>)>,
    keys: Vec<(String, String)>,
    /// The variable of a key that a value read back held, and that nothing
    /// holds now.
    lacks: Option<String>,
}

thread_local! {
    static THEIRS: std::cell::RefCell<Theirs> = std::cell::RefCell::new(Theirs::default());
}

impl Theirs {
    /// Those of the run this thread works for.
    pub fn now() -> Theirs {
        THEIRS.with(|t| t.borrow().clone())
    }

    /// This thread works for the run that has these.
    pub fn here(&self) {
        THEIRS.with(|t| {
            if !std::sync::Arc::ptr_eq(&t.borrow().0, &self.0) {
                *t.borrow_mut() = self.clone();
            }
        });
    }

    fn with<T>(&self, f: impl FnOnce(&mut Tenant) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// A journal is taken up to be played: nothing of it was read yet.
pub fn begin() {
    Theirs::now().with(|t| t.lacks = None);
}

/// The variable that a value this run read back needs, and that holds
/// nothing now.
pub fn lacking() -> Option<String> {
    Theirs::now().with(|t| t.lacks.clone())
}

/// This run uses this key of its tenant: it is never written down either.
/// (One that opens two services is each one's: `said_back` asks for them by
/// name.)
pub fn register_tenant_key(name: &str, value: &str) {
    if value.len() < SHORTEST {
        return;
    }
    Theirs::now().with(|t| {
        if !t.keys.iter().any(|(n, v)| n == name && v == value) {
            t.keys.push((name.to_string(), value.to_string()));
        }
    });
}

/// This thread works for this tenant from now on, and holds none of the keys
/// of the one before.
pub fn act_for(tenant: &str, folder: Option<&std::path::Path>) {
    let theirs = Theirs::default();
    theirs.with(|t| t.who = Some((tenant.to_string(), folder.map(|f| f.to_path_buf()))));
    theirs.here();
}

/// What is a key on this machine now: `(name, value)`, the longest first, so
/// that a key that holds another is taken out whole.
pub fn keys() -> Vec<(String, String)> {
    let mut all = machine_keys();
    Theirs::now().with(|t| all.extend(t.keys.iter().cloned()));
    longest_first(&mut all);
    all
}

fn longest_first(keys: &mut [(String, String)]) {
    keys.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
}

fn machine_keys() -> Vec<(String, String)> {
    let named = NAMED.lock().unwrap().clone();
    // (`vars_os`: a variable that is not UTF-8 is skipped, not a panic.)
    std::env::vars_os()
        .filter_map(|(n, v)| Some((n.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(n, v)| v.len() >= SHORTEST && (named.contains(n) || looks_like_a_key(n)))
        .collect()
}

/// Whose a key is that was taken out of a value: a tenant's own is not the
/// one the machine holds under the same name.
const OF_TENANT: &str = " per tenant";

/// Takes the keys out of a value that is written down, and says where they
/// stood, so that the run that goes on from there has the value it had: for
/// each, the text it was in (a JSON pointer), where its mark begins in what is
/// left (in bytes), and whose key it is. Only the engine writes such a place:
/// the words `[secret:NAME]` in what somebody sent are words.
pub fn take_out(v: &mut Value) -> Vec<Value> {
    let mut keys = machine_keys();
    Theirs::now().with(|t| {
        let theirs = t.keys.iter();
        keys.extend(theirs.map(|(n, v)| (format!("{n}{OF_TENANT}"), v.clone())));
    });
    longest_first(&mut keys);
    let mut places = vec![];
    if !keys.is_empty() {
        taken_from(v, &mut String::new(), &keys, &mut places);
    }
    places
}

fn taken_from(v: &mut Value, at: &mut String, keys: &[(String, String)], places: &mut Vec<Value>) {
    let mut below = |x: &mut Value, step: &str| {
        let long = at.len();
        at.push('/');
        at.push_str(step);
        taken_from(x, at, keys, places);
        at.truncate(long);
    };
    match v {
        Value::Array(a) => (a.iter_mut().enumerate()).for_each(|(i, x)| below(x, &i.to_string())),
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                below(x, &k.replace('~', "~0").replace('/', "~1"));
            }
        }
        Value::String(s) if keys.iter().any(|(_, k)| stands_in(s, k).is_some()) => {
            let mut out = String::with_capacity(s.len());
            let mut rest = s.as_str();
            // The first to come, and of two that begin at one place the longer.
            while let Some(((i, end), (name, key))) = keys
                .iter()
                .filter_map(|k| Some((stands_in(rest, &k.1)?, k)))
                .min_by_key(|((i, _), _)| *i)
            {
                out.push_str(&rest[..i]);
                let place = serde_json::json!([at.as_str(), out.len(), name]);
                // Of one that was written otherwise, how. In a way of its
                // own, it is not put back: the mark stays.
                match &rest[i..end] {
                    its if its == key => places.push(place),
                    its => {
                        if let Some(way) = WAYS.iter().find(|w| written(key, w) == its) {
                            let mut place = place;
                            place.as_array_mut().unwrap().push((*way).into());
                            places.push(place);
                        }
                    }
                }
                out.push_str(&mark(name));
                rest = &rest[end..];
            }
            out.push_str(rest);
            *s = out;
        }
        _ => {}
    }
}

/// The ways a key is written where it cannot stand as it is: in the query of
/// an address (a blank is `+`), in one of its parts (`%20`), in a path whose
/// `/` is let stand, and within a text of JSON.
const WAYS: [&str; 4] = ["query", "part", "path", "json"];

fn written(key: &str, way: &str) -> String {
    match way {
        "query" => url::form_urlencoded::byte_serialize(key.as_bytes()).collect(),
        "part" => crate::live::encoded(key),
        "path" => crate::live::encoded(key).replace("%2F", "/"),
        _ => {
            let whole = Value::String(key.into()).to_string();
            whole[1..whole.len() - 1].to_string()
        }
    }
}

/// Where a key first stands in a text, from and to (in bytes): as it is, or
/// as a service that says its address back writes it (`%2B`), a text of JSON
/// (`\\/`, `\\u002b`) or a page (`&#43;`).
fn stands_in(s: &str, key: &str) -> Option<(usize, usize)> {
    let plain = s.find(key).map(|i| (i, i + key.len()));
    if !s.contains(['%', '\\', '&', '+']) {
        return plain;
    }
    // Letters and digits are written as they are everywhere: where the
    // longest row of them is not, the key is not.
    let rows = key.split(|c: char| !c.is_ascii_alphanumeric());
    let row = rows.max_by_key(|r| r.len()).unwrap_or("");
    if row.len() == key.len() || !s.contains(row) {
        return plain;
    }
    let (text, until) = (s.as_bytes(), plain.map_or(s.len(), |p| p.0));
    let at = s.char_indices().map(|(i, _)| i).take_while(|i| *i < until);
    at.filter_map(|i| Some((i, i + begins_with(&text[i..], key.as_bytes())?)))
        .next()
        .or(plain)
}

/// How much of a text is this key, written in whatever way, where it begins
/// with it. (`%2541` may be `%41` written once, or `A` written twice: each
/// reading is followed until one of them ends.)
fn begins_with(text: &[u8], key: &[u8]) -> Option<usize> {
    let mut ends = vec![0];
    for b in key {
        let mut next = vec![];
        for i in ends {
            let rest = text.get(i..).unwrap_or_default();
            let itself = rest.first() == Some(b) || (*b == b' ' && rest.first() == Some(&b'+'));
            let other = written_here(rest).into_iter().flatten();
            let ways = other.filter(|(c, _)| c == b).map(|(_, long)| long);
            next.extend(itself.then_some(1).into_iter().chain(ways).map(|n| i + n));
        }
        next.sort_unstable();
        next.dedup();
        if next.is_empty() {
            return None;
        }
        ends = next;
    }
    ends.pop()
}

/// The byte that is written here in another way than as itself, and how long
/// that is.
fn written_here(text: &[u8]) -> [Option<(u8, usize)>; 2] {
    let number = |from: usize, to: usize, base: u32| -> Option<u8> {
        let digits = std::str::from_utf8(text.get(from..to)?).ok()?;
        let all = digits.bytes().all(|d| d.is_ascii_hexdigit());
        all.then(|| u8::from_str_radix(digits, base).ok())?
    };
    let once = || match text.first()? {
        b'%' => Some((number(1, 3, 16)?, 3)),
        b'\\' => match text.get(1)? {
            c @ (b'"' | b'\\' | b'/') => Some((*c, 2)),
            b'n' => Some((b'\n', 2)),
            b'r' => Some((b'\r', 2)),
            b't' => Some((b'\t', 2)),
            b'u' if text.get(2..4)? == b"00" => {
                Some((number(4, 6, 16)?, 6)).filter(|(c, _)| c.is_ascii())
            }
            _ => None,
        },
        b'&' => {
            let end = text.iter().take(8).position(|c| *c == b';')?;
            let c = match &text[1..end] {
                b"amp" => b'&',
                b"lt" => b'<',
                b"gt" => b'>',
                b"quot" => b'"',
                b"apos" => b'\'',
                [b'#', b'x' | b'X', ..] => number(3, end, 16)?,
                [b'#', ..] => number(2, end, 10)?,
                _ => return None,
            };
            Some((c, end + 1)).filter(|(c, _)| c.is_ascii())
        }
        _ => None,
    };
    // An address within an address: `%252B`.
    let twice = || Some((number(3, 5, 16).filter(|_| text.starts_with(b"%25"))?, 5));
    [once(), twice()]
}

fn mark(name: &str) -> String {
    let name = name.strip_suffix(OF_TENANT).unwrap_or(name);
    // One that the run was given goes by a number, which tells nobody a thing.
    let given = crate::secrets::GIVEN;
    let name = match name.starts_with(given) {
        true => given.trim_end(),
        false => name,
    };
    format!("[secret:{name}]")
}

/// The keys that `take_out` took out of a value, where they were. One that
/// this machine has under another value now is the new one. The mark of one it
/// has no more is left, and the run does not go on (`lacking`).
pub fn put_back(v: &mut Value, places: &[Value]) {
    // From the last, so that the places before it stand.
    for place in places.iter().rev() {
        let (Some(at), Some(from), Some(name)) =
            (place[0].as_str(), place[1].as_u64(), place[2].as_str())
        else {
            continue;
        };
        let Some(Value::String(s)) = v.pointer_mut(at) else {
            continue;
        };
        let (from, mark) = (from as usize, mark(name));
        // Something has changed the text since (`redact`): it is as it is.
        if s.get(from..).is_none_or(|rest| !rest.starts_with(&mark)) {
            continue;
        }
        match key_named(name) {
            Some(key) => {
                let way = place[3].as_str();
                let its = way.map_or(key.clone(), |way| written(&key, way));
                s.replace_range(from..from + mark.len(), &its);
            }
            // The token of a sign-in is no variable, and lives for an hour.
            None if name.trim_end_matches(OF_TENANT).contains(' ') => {}
            None => Theirs::now().with(|t| t.lacks = Some(name.to_string())),
        }
    }
}

fn key_named(name: &str) -> Option<String> {
    let Some(var) = name.strip_suffix(OF_TENANT) else {
        return std::env::var(name).ok().filter(|v| !v.is_empty());
    };
    let theirs = Theirs::now();
    let held = theirs.with(|t| {
        let mut held = t.keys.iter().rev();
        held.find(|(n, _)| n == var).map(|(_, v)| v.clone())
    });
    held.or_else(|| {
        let (tenant, folder) = theirs.with(|t| t.who.clone())?;
        if var.starts_with(crate::secrets::GIVEN) {
            return crate::secrets::cut_out(var, folder.as_deref());
        }
        let key = crate::tenant::key(folder.as_deref(), &tenant, var)?;
        register_tenant_key(var, &key);
        Some(key)
    })
}

/// A text without the keys in it.
pub fn text(s: &str) -> String {
    text_with(s, &keys())
}

pub(crate) fn text_with(s: &str, keys: &[(String, String)]) -> String {
    let mut out = s.to_string();
    for (name, value) in keys {
        let mut from = 0;
        while let Some((i, end)) = stands_in(&out[from..], value) {
            let mark = mark(name);
            out.replace_range(from + i..from + end, &mark);
            from += i + mark.len();
        }
    }
    out
}

/// A value without the keys in any of its texts.
pub fn value(v: &mut Value) {
    let keys = keys();
    if !keys.is_empty() {
        walk(v, &mut |s| text_with(s, &keys));
    }
}

/// The answer of a tool, without what opens the service it came from: the
/// values of these variables, the tokens of its sign-in, and the secrets the
/// run was given. A service that says them back tells them to no model, and
/// to nobody the run writes to.
pub fn said_back(v: &mut Value, set: &str, vars: &[&str]) {
    let its = |name: &str| {
        vars.contains(&name)
            || name == "account token"
            || name.starts_with(crate::secrets::GIVEN)
            || name.strip_prefix(set).is_some_and(|n| n.starts_with(' '))
    };
    let mut keys = keys();
    keys.retain(|(name, _)| its(name));
    if !keys.is_empty() {
        walk(v, &mut |s| text_with(s, &keys));
    }
}

/// Every text of a value, replaced by what `f` makes of it.
pub fn walk(v: &mut Value, f: &mut dyn FnMut(&str) -> String) {
    match v {
        Value::String(s) => {
            let t = f(s);
            if t != *s {
                *s = t;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| walk(x, f)),
        Value::Object(m) => m.values_mut().for_each(|x| walk(x, f)),
        _ => {}
    }
}

// ---- personal data ----

/// A kind of personal data a policy can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Emails,
    Phones,
    Cards,
    Ibans,
    Ssns,
}

pub const KINDS: [Kind; 5] = [
    Kind::Emails,
    Kind::Phones,
    Kind::Cards,
    Kind::Ibans,
    Kind::Ssns,
];

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Emails => "emails",
            Kind::Phones => "phones",
            Kind::Cards => "cards",
            Kind::Ibans => "ibans",
            Kind::Ssns => "ssns",
        }
    }

    pub fn of(word: &str) -> Option<Kind> {
        KINDS.into_iter().find(|k| k.word() == word)
    }

    /// The kind a data policy names: `emails` or `email`, `cards` or `card`.
    pub fn named(word: &str) -> Option<Kind> {
        KINDS
            .into_iter()
            .find(|k| k.word() == word || k.single() == word)
    }

    /// One value of the kind: `email`, `card`. What a placeholder says.
    pub fn single(self) -> &'static str {
        match self {
            Kind::Emails => "email",
            Kind::Phones => "phone",
            Kind::Cards => "card",
            Kind::Ibans => "iban",
            Kind::Ssns => "ssn",
        }
    }

    pub fn mark(self) -> &'static str {
        match self {
            Kind::Emails => "[email]",
            Kind::Phones => "[phone]",
            Kind::Cards => "[card]",
            Kind::Ibans => "[iban]",
            Kind::Ssns => "[ssn]",
        }
    }
}

/// `s` with each kind of personal data it holds replaced by its mark.
pub fn personal(s: &str, kinds: &[Kind]) -> String {
    replace_each(s, kinds, &mut |k, _| k.mark().to_string())
}

/// `s` with each value of the kinds it holds replaced by what `f` makes of
/// it (told the kind and the value as written). The detectors are the ones
/// `personal` has always used.
pub fn replace_each(s: &str, kinds: &[Kind], f: &mut dyn FnMut(Kind, &str) -> String) -> String {
    let mut out = s.to_string();
    // Longest shapes first, so that a card is not taken for a phone number.
    for k in [
        Kind::Emails,
        Kind::Ibans,
        Kind::Cards,
        Kind::Ssns,
        Kind::Phones,
    ] {
        if kinds.contains(&k) {
            out = match k {
                Kind::Emails => emails(&out, f),
                Kind::Ibans => ibans(&out, f),
                _ => numbers(&out, k, f),
            };
        }
    }
    out
}

/// Every value of the kinds that `s` holds, in the order they are found
/// (a kind at a time, as `replace_each` reads them).
pub fn found(s: &str, kinds: &[Kind]) -> Vec<(Kind, String)> {
    let mut all = vec![];
    replace_each(s, kinds, &mut |k, v| {
        all.push((k, v.to_string()));
        k.mark().to_string()
    });
    all
}

fn is_local_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._%+-".contains(c)
}

fn is_domain(c: char) -> bool {
    c.is_ascii_alphanumeric() || ".-".contains(c)
}

fn emails(s: &str, f: &mut dyn FnMut(Kind, &str) -> String) -> String {
    if !s.contains('@') {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut copied = 0;
    while i < chars.len() {
        if chars[i] != '@' {
            i += 1;
            continue;
        }
        let mut a = i;
        while a > copied && is_local_part(chars[a - 1]) {
            a -= 1;
        }
        let mut b = i + 1;
        while b < chars.len() && is_domain(chars[b]) {
            b += 1;
        }
        // A sentence's full stop or a dash ends the address, not part of it.
        while b > i + 1 && matches!(chars[b - 1], '.' | '-') {
            b -= 1;
        }
        let domain: String = chars[i + 1..b].iter().collect();
        let tld = domain.rsplit('.').next().unwrap_or("");
        let valid = a < i
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.contains("..")
            && tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic());
        if valid {
            out.extend(&chars[copied..a]);
            let value: String = chars[a..b].iter().collect();
            out.push_str(&f(Kind::Emails, &value));
            copied = b;
            i = b;
        } else {
            i += 1;
        }
    }
    out.extend(&chars[copied..]);
    out
}

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            if i % 2 == 1 {
                let x = d * 2;
                if x > 9 {
                    x - 9
                } else {
                    x
                }
            } else {
                d
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// Cards, social security numbers and telephone numbers: runs of digits
/// with the separators people write them with.
fn numbers(s: &str, wanted: Kind, f: &mut dyn FnMut(Kind, &str) -> String) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts = (c.is_ascii_digit() || c == '+')
            && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_'));
        if !starts {
            out.push(c);
            i += 1;
            continue;
        }
        // The longest run of digits and separators, not ending on one.
        let mut j = i + 1;
        let mut end = i + 1;
        while j < chars.len() {
            let d = chars[j];
            if d.is_ascii_digit() {
                end = j + 1;
            } else if !(d == ' ' || d == '-' || d == '.' || d == '(' || d == ')') {
                break;
            }
            j += 1;
        }
        // Followed by a letter, it is a code, not a number.
        let glued = chars
            .get(end)
            .is_some_and(|n| n.is_alphanumeric() || *n == '_');
        let run: String = chars[i..end].iter().collect();
        let digits: Vec<u32> = run.chars().filter_map(|c| c.to_digit(10)).collect();
        let only_spaces_and_dashes = run
            .chars()
            .all(|c| c.is_ascii_digit() || c == ' ' || c == '-');
        let kind = if glued {
            None
        } else if (13..=19).contains(&digits.len()) && only_spaces_and_dashes && luhn(&digits) {
            Some(Kind::Cards)
        } else if digits.len() == 9
            && run.len() == 11
            && run.as_bytes()[3] == b'-'
            && run.as_bytes()[6] == b'-'
            && run.chars().all(|c| c.is_ascii_digit() || c == '-')
        {
            Some(Kind::Ssns)
        } else if (9..=15).contains(&digits.len()) && (run.starts_with('+') || run.starts_with('0'))
        {
            Some(Kind::Phones)
        } else {
            None
        };
        if kind == Some(wanted) {
            out.push_str(&f(wanted, &run));
            i = end;
        } else {
            // Not what is looked for: its first character stays, and the
            // rest is looked at again from the next one.
            out.push(c);
            i += 1;
            // Digits that go on belong to the same number: not looked at
            // from their middle.
            while i < end && chars[i].is_ascii_digit() {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn iban_ok(compact: &str) -> bool {
    if !(15..=34).contains(&compact.len()) {
        return false;
    }
    // The first four characters go to the end; letters are numbers from 10;
    // the whole, taken modulo 97, is 1.
    let moved: String = compact[4..].chars().chain(compact[..4].chars()).collect();
    let mut rem: u32 = 0;
    for c in moved.chars() {
        let Some(d) = c.to_digit(36) else {
            return false;
        };
        rem = if d >= 10 {
            (rem * 100 + d) % 97
        } else {
            (rem * 10 + d) % 97
        };
    }
    rem == 1
}

fn ibans(s: &str, f: &mut dyn FnMut(Kind, &str) -> String) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let head = i + 3 < chars.len()
            && c.is_ascii_uppercase()
            && chars[i + 1].is_ascii_uppercase()
            && chars[i + 2].is_ascii_digit()
            && chars[i + 3].is_ascii_digit()
            && (i == 0 || !chars[i - 1].is_alphanumeric());
        if !head {
            out.push(c);
            i += 1;
            continue;
        }
        // Letters and digits, in groups a space apart.
        let mut j = i;
        let mut end = i;
        while j < chars.len() {
            if chars[j].is_ascii_alphanumeric() {
                end = j + 1;
                j += 1;
            } else if chars[j] == ' ' && chars.get(j + 1).is_some_and(|n| n.is_ascii_alphanumeric())
            {
                j += 1;
            } else {
                break;
            }
        }
        // Try the longest run that is an IBAN, backing off by groups.
        let mut found = None;
        let mut e = end;
        while e > i + 14 {
            let compact: String = chars[i..e].iter().filter(|c| **c != ' ').collect();
            if iban_ok(&compact) && chars.get(e).is_none_or(|n| !n.is_ascii_alphanumeric()) {
                found = Some(e);
                break;
            }
            // Back off to the end of the previous group, or one character.
            e = match chars[i..e].iter().rposition(|c| *c == ' ') {
                Some(p) => i + p,
                None => e - 1,
            };
        }
        match found {
            Some(e) => {
                let value: String = chars[i..e].iter().collect();
                out.push_str(&f(Kind::Ibans, &value));
                i = e;
            }
            None => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_taken_out_of_what_is_written() {
        std::env::set_var("REDACT_TEST_API_KEY", "sk-live-0123456789abcdef");
        std::env::set_var("REDACT_TEST_SHORT_KEY", "abc");
        std::env::set_var("REDACT_TEST_URL", "https://example.com/hook-0123456789");
        register(["REDACT_TEST_URL".to_string()]);
        let said = text("HTTP 401: bad key sk-live-0123456789abcdef for hook https://example.com/hook-0123456789 (abc)");
        assert!(!said.contains("sk-live"), "{said}");
        assert!(said.contains("[secret:REDACT_TEST_API_KEY]"), "{said}");
        assert!(said.contains("[secret:REDACT_TEST_URL]"), "{said}");
        // Too short to be taken for a key: left alone.
        assert!(said.contains("(abc)"), "{said}");
        let mut v =
            serde_json::json!({"a": ["x sk-live-0123456789abcdef"], "n": 3, "k": {"b": "ok"}});
        value(&mut v);
        assert_eq!(v["a"][0], "x [secret:REDACT_TEST_API_KEY]");
        assert_eq!(v["k"]["b"], "ok");
        assert_eq!(v["n"], 3);
    }

    /// A service that says back the address it was asked at, or a page that
    /// quotes it, writes a key otherwise than it was given.
    #[test]
    fn a_key_is_found_in_whatever_way_it_is_written() {
        let key = "a+b/c d=0123é&x";
        std::env::set_var("WRITTEN_API_KEY", key);
        let is = "[secret:WRITTEN_API_KEY]";
        for way in [
            "a+b/c d=0123é&x",
            "a%2Bb%2Fc+d%3D0123%C3%A9%26x",
            "a%2bb%2fc%20d%3d0123%c3%a9%26x",
            "a%2Bb/c%20d=0123%C3%A9&x",
            "a%252Bb%252Fc%2520d%253D0123%25C3%25A9%2526x",
            "a+b\\/c d=0123é\\u0026x",
            "a&#43;b&#x2F;c d=0123é&amp;x",
        ] {
            let s = format!("GET /page?key={way}&n=1, é");
            assert_eq!(text(&s), format!("GET /page?key={is}&n=1, é"), "{way}");
            let mut v = serde_json::json!({ "said": [s] });
            let was = v.clone();
            let places = take_out(&mut v);
            assert!(!v.to_string().contains("0123"), "{v}");
            // Put back as it was written, where that is one of the usual ways.
            put_back(&mut v, &places);
            assert_eq!(places.is_empty(), v != was, "{way}: {v}");
        }
        for other in ["a%2Bb%2Fc+d%3D0123%C3%A9", "0123 100% \\ & +", "a+b%2"] {
            assert_eq!(text(other), other);
        }
        // What is written so in the key itself.
        std::env::set_var("WRITTEN_ODD_TOKEN", "100%41-abcd%25");
        let its = "x [secret:WRITTEN_ODD_TOKEN] y";
        assert_eq!(text("x 100%41-abcd%25 y"), its);
        assert_eq!(text("x 100%2541-abcd%2525 y"), its);
    }

    #[test]
    fn email_addresses_are_found_and_prose_is_left() {
        let all = [Kind::Emails];
        assert_eq!(
            personal(
                "Write to jane.doe+x@mail.example.com. Or bob@x.io, thanks",
                &all
            ),
            "Write to [email]. Or [email], thanks"
        );
        assert_eq!(
            personal("at 5 pm @ the office", &all),
            "at 5 pm @ the office"
        );
        assert_eq!(personal("@handle and a@b", &all), "@handle and a@b");
        assert_eq!(personal("ü@é.fr", &all), "ü@é.fr");
        assert_eq!(personal("none here", &all), "none here");
    }

    #[test]
    fn a_card_is_a_number_that_adds_up_like_one() {
        let all = [Kind::Cards];
        assert_eq!(
            personal("card 4111 1111 1111 1111 expires", &all),
            "card [card] expires"
        );
        assert_eq!(personal("4111-1111-1111-1111", &all), "[card]");
        // Thirteen digits that are not a card's.
        assert_eq!(
            personal("order 4111111111111112", &all),
            "order 4111111111111112"
        );
        assert_eq!(
            personal("ref A4111111111111111", &all),
            "ref A4111111111111111"
        );
    }

    #[test]
    fn a_phone_number_and_a_social_security_number() {
        let all = [Kind::Phones, Kind::Ssns];
        assert_eq!(
            personal("call +33 6 12 34 56 78 now", &all),
            "call [phone] now"
        );
        assert_eq!(personal("call 01 23 45 67 89.", &all), "call [phone].");
        assert_eq!(
            personal("ssn 078-05-1120 on file", &all),
            "ssn [ssn] on file"
        );
        // Amounts, dates and short numbers are not telephones.
        assert_eq!(
            personal("12 500 EUR on 2026-12-14", &all),
            "12 500 EUR on 2026-12-14"
        );
        assert_eq!(personal("1234567", &all), "1234567");
        // A card is not a phone.
        assert_eq!(
            personal("4111 1111 1111 1111", &[Kind::Phones]),
            "4111 1111 1111 1111"
        );
    }

    #[test]
    fn an_iban_is_found_with_its_spaces_and_by_its_check_digits() {
        let all = [Kind::Ibans];
        assert_eq!(
            personal("pay GB82 WEST 1234 5698 7654 32 today", &all),
            "pay [iban] today"
        );
        assert_eq!(personal("DE89370400440532013000", &all), "[iban]");
        assert_eq!(
            personal("GB82 WEST 1234 5698 7654 33", &all),
            "GB82 WEST 1234 5698 7654 33"
        );
        assert_eq!(personal("AB12 is a code", &all), "AB12 is a code");
    }

    #[test]
    fn what_is_found_is_what_was_written_and_the_text_is_what_was_made() {
        let all = [
            Kind::Emails,
            Kind::Cards,
            Kind::Ibans,
            Kind::Phones,
            Kind::Ssns,
        ];
        let text = "ana@example.com, card 4111 1111 1111 1111, GB82 WEST 1234 5698 7654 32, call +33 6 12 34 56 78, ssn 078-05-1120.";
        let found = found(text, &all);
        let by: Vec<(Kind, &str)> = found.iter().map(|(k, v)| (*k, v.as_str())).collect();
        assert!(by.contains(&(Kind::Emails, "ana@example.com")), "{by:?}");
        assert!(by.contains(&(Kind::Cards, "4111 1111 1111 1111")), "{by:?}");
        assert!(
            by.contains(&(Kind::Ibans, "GB82 WEST 1234 5698 7654 32")),
            "{by:?}"
        );
        assert!(by.contains(&(Kind::Phones, "+33 6 12 34 56 78")), "{by:?}");
        assert!(by.contains(&(Kind::Ssns, "078-05-1120")), "{by:?}");
        // The marks `personal` always made are what `replace_each` makes of
        // a mark.
        assert_eq!(
            replace_each("a@b.co", &[Kind::Emails], &mut |k, v| format!(
                "<{}:{v}>",
                k.single()
            )),
            "<email:a@b.co>"
        );
        assert_eq!(Kind::named("email"), Some(Kind::Emails));
        assert_eq!(Kind::named("ibans"), Some(Kind::Ibans));
        assert_eq!(Kind::named("names"), None);
    }

    #[test]
    fn kinds_have_words() {
        for k in KINDS {
            assert_eq!(Kind::of(k.word()), Some(k));
        }
        assert_eq!(Kind::of("names"), None);
    }

    #[test]
    fn keys_are_put_back_where_they_were_and_nowhere_else() {
        std::env::set_var("PUT_BACK_ONE_TOKEN", "abcdefgh");
        std::env::set_var("PUT_BACK_TWO_TOKEN", "abcdefghij");
        let was = serde_json::json!({
            "a/b": ["é abcdefgh, abcdefghij; abcdefgh", 1],
            "said": "[secret:PUT_BACK_ONE_TOKEN]",
        });
        let mut v = was.clone();
        let places = take_out(&mut v);
        let two = "[secret:PUT_BACK_TWO_TOKEN]";
        let one = "[secret:PUT_BACK_ONE_TOKEN]";
        assert_eq!(v["a/b"][0], format!("é {one}, {two}; {one}"));
        assert_eq!(places.len(), 3, "{places:?}");
        let mut back = v.clone();
        put_back(&mut back, &places);
        assert_eq!(back, was);
        // A text changed since is left as it is.
        v["a/b"][0] = "gone".into();
        put_back(&mut v, &places);
        assert_eq!(v["a/b"][0], "gone");
        assert_eq!(lacking(), None);
    }

    #[test]
    fn a_tenants_key_is_not_the_machines_of_the_same_name() {
        let d = std::env::temp_dir().join(format!("leash-theirs-{}", std::process::id()));
        std::env::set_var("PUT_BACK_THEIR_TOKEN", "of-the-machine");
        act_for("acme", Some(&d));
        register_tenant_key("PUT_BACK_THEIR_TOKEN", "of-the-tenant");
        let mut v = serde_json::json!("x of-the-tenant y");
        let places = take_out(&mut v);
        assert_eq!(v, "x [secret:PUT_BACK_THEIR_TOKEN] y");
        // A thread that works for the same run has it too.
        let theirs = Theirs::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                assert_eq!(text("of-the-tenant"), "of-the-tenant");
                theirs.here();
                assert_eq!(text("of-the-tenant"), "[secret:PUT_BACK_THEIR_TOKEN]");
            });
        });
        let mut back = v.clone();
        put_back(&mut back, &places);
        assert_eq!(back, "x of-the-tenant y");
        // Another tenant is not given it, nor the machine's.
        act_for("beta", Some(&d));
        put_back(&mut v, &places);
        let lacks = lacking();
        assert_eq!(lacks.as_deref(), Some("PUT_BACK_THEIR_TOKEN per tenant"));
        assert_eq!(v, "x [secret:PUT_BACK_THEIR_TOKEN] y");
        act_for(crate::tenant::DEFAULT, None);
    }
}
