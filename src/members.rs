//! The `.to_*` and `.is_*` of the language, as Rust has them: what a value
//! turns into, and what can be asked of it, written after it.
//!
//! `"1 060,00 €".to_cents` is 106000, `"8 mars 2027".to_date` is
//! "2027-03-08", `106050.to_grouped(2)` is "1,060.50", `ref.is_digits` says
//! whether a text is only digits. Each may be written with `()` or without,
//! as fields are (`t.is_empty` or `t.is_empty()`). A program's own method of
//! the same name comes first.

use crate::ast::Type;
use crate::math;
use serde_json::Value;

/// What a member is asked of.
#[derive(Clone, Copy, PartialEq)]
enum On {
    Text,
    Int,
    List,
    Any,
}

#[derive(Clone, Copy)]
enum G {
    Bool,
    Int,
    Text,
    MaybeInt,
    MaybeText,
    TextList,
    /// An item of the list, or none.
    MaybeItem,
}

#[derive(Clone, Copy)]
enum P {
    Int,
    Text,
}

struct M {
    name: &'static str,
    on: On,
    params: &'static [P],
    gives: G,
    says: &'static str,
}

const MEMBERS: &[M] = &[
    // Text: what can be asked of it.
    M { name: "is_empty", on: On::Text, params: &[], gives: G::Bool, says: "it has no character" },
    M { name: "is_blank", on: On::Text, params: &[], gives: G::Bool, says: "it has nothing but spaces and line breaks" },
    M { name: "is_digits", on: On::Text, params: &[], gives: G::Bool, says: "it is one or more digits and nothing else" },
    M { name: "is_int", on: On::Text, params: &[], gives: G::Bool, says: "it spells a whole number (`.to_int` reads it)" },
    M { name: "is_number", on: On::Text, params: &[], gives: G::Bool, says: "it holds a number, however written (\"1 060,00 €\", \"£1,340.00\")" },
    M { name: "is_date", on: On::Text, params: &[], gives: G::Bool, says: "it is a date written YYYY-MM-DD" },
    M { name: "is_email", on: On::Text, params: &[], gives: G::Bool, says: "it is an email address (one @, a dot after it, no space)" },
    M { name: "is_url", on: On::Text, params: &[], gives: G::Bool, says: "it is a web address (http:// or https://, no space)" },
    M { name: "is_upper", on: On::Text, params: &[], gives: G::Bool, says: "it has letters, all of them capitals" },
    M { name: "is_lower", on: On::Text, params: &[], gives: G::Bool, says: "it has letters, none of them capitals" },
    // Text: what it turns into.
    M { name: "to_int", on: On::Text, params: &[], gives: G::MaybeInt, says: "the whole number it spells, or none" },
    M { name: "to_cents", on: On::Text, params: &[], gives: G::MaybeInt, says: "the amount it writes, in hundredths, however written: \"1 060,00 €\" is 106000; none if it writes none, or more than two decimals" },
    M { name: "to_scaled", on: On::Text, params: &[P::Int], gives: G::MaybeInt, says: "the number it writes times ten to the places: \"1.5\".to_scaled(2) is 150" },
    M { name: "to_date", on: On::Text, params: &[], gives: G::MaybeText, says: "the first date it writes, however written (\"8 mars 2027\", \"20.3.2027\", \"03/30/2027\"), as YYYY-MM-DD, or none" },
    M { name: "to_upper", on: On::Text, params: &[], gives: G::Text, says: "in capitals" },
    M { name: "to_lower", on: On::Text, params: &[], gives: G::Text, says: "in small letters" },
    M { name: "to_words", on: On::Text, params: &[], gives: G::TextList, says: "its words, cut at spaces and line breaks" },
    M { name: "to_chars", on: On::Text, params: &[], gives: G::TextList, says: "its characters, one by one" },
    M { name: "digits", on: On::Text, params: &[], gives: G::Text, says: "its digits alone: \"1 060,00\" is \"106000\"" },
    M { name: "trim_start", on: On::Text, params: &[], gives: G::Text, says: "without the spaces in front" },
    M { name: "trim_end", on: On::Text, params: &[], gives: G::Text, says: "without the spaces behind" },
    M { name: "strip_prefix", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what follows a beginning, or none when it does not begin so" },
    M { name: "strip_suffix", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what comes before an ending, or none when it does not end so" },
    M { name: "find", on: On::Text, params: &[P::Text], gives: G::MaybeInt, says: "where a text first starts in it, counted from 1, or none" },
    M { name: "count_of", on: On::Text, params: &[P::Text], gives: G::Int, says: "how many times a text is in it, without overlaps" },
    M { name: "repeat", on: On::Text, params: &[P::Int], gives: G::Text, says: "it, so many times over" },
    M { name: "labelled", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what follows a label on its first line that starts with it: \"Received: 2027-03-09\" for \"Received\" is \"2027-03-09\"" },
    // Dates, written YYYY-MM-DD.
    M { name: "add_days", on: On::Text, params: &[P::Int], gives: G::Text, says: "the date so many days on (back, below zero)" },
    M { name: "days_until", on: On::Text, params: &[P::Text], gives: G::Int, says: "the days from it to another date, below zero when that one comes first" },
    M { name: "weekday", on: On::Text, params: &[], gives: G::Text, says: "the day of the week of the date: \"Monday\"" },
    // Whole numbers.
    M { name: "abs", on: On::Int, params: &[], gives: G::Int, says: "without its sign" },
    M { name: "signum", on: On::Int, params: &[], gives: G::Int, says: "-1, 0 or 1" },
    M { name: "is_zero", on: On::Int, params: &[], gives: G::Bool, says: "it is 0" },
    M { name: "is_positive", on: On::Int, params: &[], gives: G::Bool, says: "it is above 0" },
    M { name: "is_negative", on: On::Int, params: &[], gives: G::Bool, says: "it is below 0" },
    M { name: "is_even", on: On::Int, params: &[], gives: G::Bool, says: "it divides by 2" },
    M { name: "is_odd", on: On::Int, params: &[], gives: G::Bool, says: "it does not divide by 2" },
    M { name: "pow", on: On::Int, params: &[P::Int], gives: G::Int, says: "multiplied by itself so many times" },
    M { name: "div_round", on: On::Int, params: &[P::Int], gives: G::Int, says: "divided, to the nearest, a half away from zero" },
    M { name: "min", on: On::Int, params: &[P::Int], gives: G::Int, says: "the smaller of it and another" },
    M { name: "max", on: On::Int, params: &[P::Int], gives: G::Int, says: "the larger of it and another" },
    M { name: "clamp", on: On::Int, params: &[P::Int, P::Int], gives: G::Int, says: "held between a least and a most" },
    M { name: "to_decimal", on: On::Int, params: &[P::Int], gives: G::Text, says: "written with so many decimals: 106050.to_decimal(2) is \"1060.50\"" },
    M { name: "to_grouped", on: On::Int, params: &[P::Int], gives: G::Text, says: "the same, a comma between thousands: \"1,060.50\"" },
    M { name: "to_money", on: On::Int, params: &[], gives: G::Text, says: "an amount in hundredths, written as one: 106050.to_money is \"1,060.50\"" },
    M { name: "padded", on: On::Int, params: &[P::Int], gives: G::Text, says: "with zeros in front up to a width: 7.padded(3) is \"007\"" },
    // Lists.
    M { name: "is_empty", on: On::List, params: &[], gives: G::Bool, says: "it has no item" },
    M { name: "min", on: On::List, params: &[], gives: G::MaybeItem, says: "its smallest number, or none" },
    M { name: "max", on: On::List, params: &[], gives: G::MaybeItem, says: "its largest number, or none" },
    // Anything.
    M { name: "to_text", on: On::Any, params: &[], gives: G::Text, says: "written as text, as `\"{x}\"` writes it" },
    M { name: "to_json", on: On::Any, params: &[], gives: G::Text, says: "written as JSON: a record as an object, a list as an array, a text quoted and escaped" },
];

fn on_of(t: &Type) -> On {
    match t {
        Type::Text | Type::Url | Type::Audio | Type::Image => On::Text,
        Type::Int => On::Int,
        Type::List(_) => On::List,
        _ => On::Any,
    }
}

fn find(name: &str, on: On) -> Option<&'static M> {
    MEMBERS
        .iter()
        .find(|m| m.name == name && m.on == on)
        .or_else(|| MEMBERS.iter().find(|m| m.name == name && m.on == On::Any))
}

/// Whether any value has a member of this name: for the checker, which
/// knows the name before it knows the type.
pub fn known(name: &str) -> bool {
    MEMBERS.iter().any(|m| m.name == name)
}

/// The members a value of a type has, with what each gives and says: for
/// completion.
pub fn of_type(t: &Type) -> Vec<(&'static str, String, &'static str, bool)> {
    let on = on_of(t);
    MEMBERS
        .iter()
        .filter(|m| m.on == on || m.on == On::Any)
        .map(|m| {
            (
                m.name,
                crate::expr::type_name(&gives(m, t)),
                m.says,
                !m.params.is_empty(),
            )
        })
        .collect()
}

fn gives(m: &M, recv: &Type) -> Type {
    match m.gives {
        G::Bool => Type::Bool,
        G::Int => Type::Int,
        G::Text => Type::Text,
        G::MaybeInt => Type::Optional(Box::new(Type::Int)),
        G::MaybeText => Type::Optional(Box::new(Type::Text)),
        G::TextList => Type::List(Box::new(Type::Text)),
        G::MaybeItem => match recv {
            Type::List(inner) => Type::Optional(inner.clone()),
            _ => Type::Optional(Box::new(Type::Int)),
        },
    }
}

/// What a member asked of a value of type `recv` takes and gives, if it
/// has one of that name: `Err` says how many values it takes when it is
/// given another number.
pub fn typed(name: &str, recv: &Type, given: usize) -> Option<Result<(Vec<Type>, Type), String>> {
    let m = find(name, on_of(recv))?;
    if m.on == On::List && name != "is_empty" {
        if let Type::List(inner) = recv {
            if **inner != Type::Int {
                return Some(Err(format!("`.{name}` is asked of a list of numbers")));
            }
        }
    }
    if given != m.params.len() {
        return Some(Err(format!(
            "`.{name}` takes {} value(s), got {given}",
            m.params.len()
        )));
    }
    let params = m
        .params
        .iter()
        .map(|p| match p {
            P::Int => Type::Int,
            P::Text => Type::Text,
        })
        .collect();
    Some(Ok((params, gives(m, recv))))
}

/// A member of a value, given its values: None if the value has none of
/// that name.
pub fn call(name: &str, recv: &Value, args: &[Value]) -> Option<Result<Value, String>> {
    let on = match recv {
        Value::String(_) => On::Text,
        Value::Number(n) if n.is_i64() || n.is_u64() => On::Int,
        Value::Array(_) => On::List,
        _ => On::Any,
    };
    let m = find(name, on)?;
    if args.len() != m.params.len() {
        return Some(Err(format!(
            "`.{name}` takes {} value(s), got {}",
            m.params.len(),
            args.len()
        )));
    }
    Some(run(m, recv, args))
}

fn run(m: &M, recv: &Value, args: &[Value]) -> Result<Value, String> {
    let name = m.name;
    let int_arg = |i: usize| {
        args[i]
            .as_i64()
            .ok_or_else(|| format!("`.{name}` takes a whole number, not {}", args[i]))
    };
    let text_arg = |i: usize| {
        args[i]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("`.{name}` takes a text, not {}", args[i]))
    };
    let some = |v: Option<Value>| v.unwrap_or(Value::Null);
    let lib = |f: &str, a: Vec<Value>| math::call(f, &a);
    if m.on == On::Any {
        return Ok(Value::String(match name {
            "to_json" => serde_json::to_string_pretty(recv).unwrap_or_default(),
            _ => crate::expr::text(recv),
        }));
    }
    if let Value::String(s) = recv {
        let t = s.as_str();
        let letters: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
        return Ok(match name {
            "is_empty" => Value::Bool(t.is_empty()),
            "is_blank" => Value::Bool(t.trim().is_empty()),
            "is_digits" => Value::Bool(!t.is_empty() && t.chars().all(|c| c.is_ascii_digit())),
            "is_int" => Value::Bool(t.trim().parse::<i64>().is_ok()),
            "is_number" => Value::Bool(math::scaled(t, 12).is_some()),
            "is_date" => Value::Bool(math::day_number(t).is_some()),
            "is_email" => Value::Bool({
                let parts: Vec<&str> = t.split('@').collect();
                parts.len() == 2
                    && !parts[0].is_empty()
                    && parts[1].contains('.')
                    && !parts[1].starts_with('.')
                    && !parts[1].ends_with('.')
                    && !t.chars().any(char::is_whitespace)
            }),
            "is_url" => Value::Bool(
                (t.starts_with("http://") || t.starts_with("https://"))
                    && t.len() > 8
                    && !t.chars().any(char::is_whitespace),
            ),
            "is_upper" => {
                Value::Bool(!letters.is_empty() && letters.iter().all(|c| !c.is_lowercase()))
            }
            "is_lower" => {
                Value::Bool(!letters.is_empty() && letters.iter().all(|c| !c.is_uppercase()))
            }
            "to_int" => some(t.trim().parse::<i64>().ok().map(Value::from)),
            "to_cents" => some(math::scaled(t, 2).map(Value::from)),
            "to_scaled" => some(math::scaled(t, int_arg(0)?).map(Value::from)),
            "to_date" => some(math::date_in(t).map(Value::String)),
            "to_upper" => Value::String(t.to_uppercase()),
            "to_lower" => Value::String(t.to_lowercase()),
            "to_words" => Value::Array(
                t.split_whitespace()
                    .map(|w| Value::String(w.into()))
                    .collect(),
            ),
            "to_chars" => Value::Array(t.chars().map(|c| Value::String(c.to_string())).collect()),
            "digits" => Value::String(t.chars().filter(char::is_ascii_digit).collect()),
            "trim_start" => Value::String(t.trim_start().into()),
            "trim_end" => Value::String(t.trim_end().into()),
            "strip_prefix" => some(
                t.strip_prefix(text_arg(0)?.as_str())
                    .map(|r| Value::String(r.into())),
            ),
            "strip_suffix" => some(
                t.strip_suffix(text_arg(0)?.as_str())
                    .map(|r| Value::String(r.into())),
            ),
            "find" => {
                let needle = text_arg(0)?;
                some(
                    t.find(&needle)
                        .map(|at| Value::from(t[..at].chars().count() as i64 + 1)),
                )
            }
            "count_of" => {
                let needle = text_arg(0)?;
                Value::from(if needle.is_empty() {
                    0
                } else {
                    t.matches(&needle).count()
                })
            }
            "repeat" => {
                let n = usize::try_from(int_arg(0)?)
                    .map_err(|_| "`.repeat` takes a number from 0".to_string())?;
                if t.len().saturating_mul(n) > 1_000_000 {
                    return Err("`.repeat`: the text would be over a million characters".into());
                }
                Value::String(t.repeat(n))
            }
            "labelled" => lib("labelled", vec![recv.clone(), args[0].clone()])?,
            "add_days" => lib("add_days", vec![recv.clone(), args[0].clone()])?,
            "days_until" => lib("days_between", vec![recv.clone(), args[0].clone()])?,
            "weekday" => lib("weekday", vec![recv.clone()])?,
            _ => return Err(format!("a text has no `.{name}`")),
        });
    }
    if let Some(n) = recv.as_i64() {
        let big = || format!("`.{name}`: the number is too large");
        return Ok(match name {
            "abs" => Value::from(n.checked_abs().ok_or_else(big)?),
            "signum" => Value::from(n.signum()),
            "is_zero" => Value::Bool(n == 0),
            "is_positive" => Value::Bool(n > 0),
            "is_negative" => Value::Bool(n < 0),
            "is_even" => Value::Bool(n % 2 == 0),
            "is_odd" => Value::Bool(n % 2 != 0),
            "pow" => lib("pow", vec![recv.clone(), args[0].clone()])?,
            "div_round" => lib("div_round", vec![recv.clone(), args[0].clone()])?,
            "min" => Value::from(n.min(int_arg(0)?)),
            "max" => Value::from(n.max(int_arg(0)?)),
            "clamp" => {
                let (lo, hi) = (int_arg(0)?, int_arg(1)?);
                if lo > hi {
                    return Err(format!("`.clamp({lo}, {hi})`: the least is above the most"));
                }
                Value::from(n.clamp(lo, hi))
            }
            "to_decimal" => lib("decimal", vec![recv.clone(), args[0].clone()])?,
            "to_grouped" => lib("grouped", vec![recv.clone(), args[0].clone()])?,
            "to_money" => lib("grouped", vec![recv.clone(), Value::from(2)])?,
            "padded" => lib("padded", vec![recv.clone(), args[0].clone()])?,
            _ => return Err(format!("a number has no `.{name}`")),
        });
    }
    if let Value::Array(items) = recv {
        return Ok(match name {
            "is_empty" => Value::Bool(items.is_empty()),
            "min" | "max" => {
                let ns: Vec<i64> = items.iter().filter_map(Value::as_i64).collect();
                let pick = if name == "min" {
                    ns.iter().min()
                } else {
                    ns.iter().max()
                };
                some(pick.map(|v| Value::from(*v)))
            }
            _ => return Err(format!("a list has no `.{name}`")),
        });
    }
    Err(format!("`.{name}` cannot be asked of {recv}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask(name: &str, recv: Value, args: &[Value]) -> Value {
        call(name, &recv, args)
            .expect("a member")
            .expect("an answer")
    }

    #[test]
    fn texts_turn_into_numbers_dates_and_answers() {
        assert_eq!(ask("to_cents", json!("1 060,00 €"), &[]), json!(106000));
        assert_eq!(ask("to_cents", json!("no amount"), &[]), Value::Null);
        assert_eq!(ask("to_scaled", json!("1.5"), &[json!(2)]), json!(150));
        assert_eq!(
            ask("to_date", json!("Date : 8 mars 2027"), &[]),
            json!("2027-03-08")
        );
        assert_eq!(ask("to_int", json!(" 42 "), &[]), json!(42));
        assert_eq!(ask("digits", json!("CHF 1'250.50"), &[]), json!("125050"));
        assert_eq!(ask("is_digits", json!("0042"), &[]), json!(true));
        assert_eq!(ask("is_digits", json!(""), &[]), json!(false));
        assert_eq!(ask("is_date", json!("2027-02-30"), &[]), json!(false));
        assert_eq!(
            ask("is_email", json!("compta@corvel.example"), &[]),
            json!(true)
        );
        assert_eq!(ask("is_upper", json!("JURA IMPORTS AG"), &[]), json!(true));
        assert_eq!(
            ask("find", json!("été en août"), &[json!("août")]),
            json!(8)
        );
        assert_eq!(
            ask("strip_prefix", json!("PO-3101"), &[json!("PO-")]),
            json!("3101")
        );
        assert_eq!(
            ask(
                "labelled",
                json!("From: x\nReceived: 2027-03-09"),
                &[json!("Received")]
            ),
            json!("2027-03-09")
        );
        assert_eq!(
            ask("add_days", json!("2027-03-30"), &[json!(15)]),
            json!("2027-04-14")
        );
        assert_eq!(
            ask("days_until", json!("2027-03-08"), &[json!("2027-04-05")]),
            json!(28)
        );
    }

    #[test]
    fn numbers_and_lists_answer_like_rust() {
        assert_eq!(ask("to_money", json!(492009), &[]), json!("4,920.09"));
        assert_eq!(ask("to_decimal", json!(-5), &[json!(2)]), json!("-0.05"));
        assert_eq!(ask("padded", json!(7), &[json!(2)]), json!("07"));
        assert_eq!(
            ask("div_round", json!(1536444), &[json!(10)]),
            json!(153644)
        );
        assert_eq!(ask("clamp", json!(12), &[json!(0), json!(10)]), json!(10));
        assert_eq!(ask("is_even", json!(4), &[]), json!(true));
        assert_eq!(ask("max", json!([3, 9, 2]), &[]), json!(9));
        assert_eq!(ask("min", json!([]), &[]), Value::Null);
        assert_eq!(ask("is_empty", json!([]), &[]), json!(true));
        assert_eq!(
            ask("to_json", json!({"a": [1, "b"]}), &[]),
            json!("{\n  \"a\": [\n    1,\n    \"b\"\n  ]\n}")
        );
        assert_eq!(ask("to_text", json!(12), &[]), json!("12"));
    }
}
