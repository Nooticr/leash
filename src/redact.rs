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

thread_local! {
    /// The keys of the tenant this thread works for (`tenant::key`): taken
    /// out like the machine's. Held by the thread, not the process, since a
    /// server works for many tenants and each run is played on a thread of
    /// its own: a list of every tenant's keys would be read on every line.
    static TENANT_KEYS: std::cell::RefCell<Vec<(String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// This thread uses this key of its tenant: it is never written down either.
pub fn register_tenant_key(name: &str, value: &str) {
    if value.len() < SHORTEST {
        return;
    }
    TENANT_KEYS.with(|k| {
        let mut k = k.borrow_mut();
        if !k.iter().any(|(_, v)| v == value) {
            k.push((name.to_string(), value.to_string()));
        }
    });
}

/// This thread works for another tenant now: the keys it held are dropped.
pub fn clear_tenant_keys() {
    TENANT_KEYS.with(|k| k.borrow_mut().clear());
}

/// What is a key on this machine now: `(name, value)`, the longest first, so
/// that a key that holds another is taken out whole.
pub fn keys() -> Vec<(String, String)> {
    let named = NAMED.lock().unwrap().clone();
    // (`vars_os`: a variable that is not UTF-8 is skipped, not a panic.)
    let mut out: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(n, v)| Some((n.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(n, v)| v.len() >= SHORTEST && (named.contains(n) || looks_like_a_key(n)))
        .collect();
    TENANT_KEYS.with(|k| out.extend(k.borrow().iter().cloned()));
    out.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    out
}

/// A text without the keys in it.
pub fn text(s: &str) -> String {
    text_with(s, &keys())
}

pub(crate) fn text_with(s: &str, keys: &[(String, String)]) -> String {
    let mut out = s.to_string();
    for (name, value) in keys {
        if out.contains(value.as_str()) {
            out = out.replace(value.as_str(), &format!("[secret:{name}]"));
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
}
