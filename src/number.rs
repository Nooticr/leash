//! Numbers that are not whole: a score, a rate, a temperature.
//!
//! A `Number` is worked out in decimal, as a person does it: `0.1 + 0.2` is
//! 0.3, and nothing is ever off by the last place a binary fraction cannot
//! write. It keeps fifteen digits, at most eighteen of them after the point,
//! and is under a million billion; what a division gives beyond that is
//! rounded, a half away from zero.
//!
//! It is held as a JSON number, the form tools and models write. A number of
//! at most fifteen digits comes back from a float as it went in, so nothing
//! is lost on the way. One that turns out whole is held as whole numbers
//! are: 3 is one value, whichever type it has.

use serde_json::{Number, Value};
use std::cmp::Ordering;

/// The digits kept.
const KEPT: u32 = 15;
/// The most of them after the point.
const PLACES: u32 = 18;
/// A number is under this, whatever its sign.
const UNDER: i128 = 10i128.pow(KEPT);

/// `digits` tenths, hundredths... to the `places`: 0.87 is 87 to 2 places.
#[derive(Clone, Copy, Debug)]
pub struct Num {
    digits: i128,
    places: u32,
}

fn ten(p: u32) -> i128 {
    10i128.pow(p)
}

/// Divided, to the nearest, a half away from zero.
fn nearest(n: i128, by: i128) -> i128 {
    let half = by / 2;
    if n < 0 {
        (n - half) / by
    } else {
        (n + half) / by
    }
}

fn long(digits: i128) -> u32 {
    digits.unsigned_abs().checked_ilog10().map_or(1, |n| n + 1)
}

impl Num {
    pub const ZERO: Num = Num {
        digits: 0,
        places: 0,
    };

    /// Held to what is kept: fifteen digits, eighteen places, under the most.
    fn new(mut digits: i128, mut places: u32) -> Result<Num, String> {
        let over = long(digits)
            .saturating_sub(KEPT)
            .min(places)
            .max(places.saturating_sub(PLACES));
        if over > 0 {
            digits = if over > 37 {
                0
            } else {
                nearest(digits, ten(over))
            };
            places -= over;
        }
        while places > 0 && digits % 10 == 0 {
            digits /= 10;
            places -= 1;
        }
        if digits.abs() / ten(places) >= UNDER {
            return Err(
                "the number is too large: a Number is under 1,000,000,000,000,000".to_string(),
            );
        }
        Ok(Num { digits, places })
    }

    /// The number a text spells: `0.87`, `-3`, `1e-4`. None for anything
    /// else; more digits than are kept are rounded.
    pub fn parse(text: &str) -> Option<Num> {
        let t = text.trim();
        let (negative, t) = match t.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, t.strip_prefix('+').unwrap_or(t)),
        };
        let (t, power) = match t.split_once(['e', 'E']) {
            Some((t, p)) => (t, p.parse::<i32>().ok()?),
            None => (t, 0),
        };
        let (whole, part) = t.split_once('.').unwrap_or((t, ""));
        let only_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || !only_digits(whole) || !only_digits(part) {
            return None;
        }
        if part.is_empty() && t.ends_with('.') {
            return None;
        }
        // Digits past the thirtieth change nothing that is kept.
        let all: String = [whole, part].concat();
        let lead = all.len() - all.trim_start_matches('0').len();
        let all = &all[lead.min(all.len())..];
        let used = &all[..all.len().min(30)];
        let digits: i128 = if used.is_empty() {
            0
        } else {
            used.parse().ok()?
        };
        let digits = if negative { -digits } else { digits };
        let places = part.len() as i64 - (all.len() - used.len()) as i64 - i64::from(power);
        if digits == 0 {
            return Some(Num { digits, places: 0 });
        }
        if places < 0 {
            let up = u32::try_from(-places).ok().filter(|u| *u <= KEPT)?;
            return Num::new(digits.checked_mul(ten(up))?, 0).ok();
        }
        match u32::try_from(places) {
            Ok(places) if places < 60 => Num::new(digits, places).ok(),
            _ => Some(Num {
                digits: 0,
                places: 0,
            }),
        }
    }

    /// The number a value is. A whole number is taken as it is, however
    /// large: only what is worked out from it is held to the most.
    pub fn of(n: &Number) -> Option<Num> {
        match n.as_i64() {
            Some(i) => Some(Num {
                digits: i.into(),
                places: 0,
            }),
            None => Num::parse(&n.to_string()),
        }
    }

    pub fn read(v: &Value) -> Result<Num, String> {
        match v {
            Value::Number(n) => Num::of(n).ok_or_else(|| format!("{n} is too large a Number")),
            other => Err(format!("{} is not a number", crate::expr::short(other, 40))),
        }
    }

    /// As it is held: a whole one as whole numbers are.
    pub fn number(&self) -> Number {
        if self.places == 0 {
            if let Ok(i) = i64::try_from(self.digits) {
                return i.into();
            }
        }
        self.to_string()
            .parse()
            .ok()
            .and_then(Number::from_f64)
            .unwrap_or_else(|| 0.into())
    }

    pub fn value(&self) -> Value {
        Value::Number(self.number())
    }

    /// Both to the same places.
    fn level(&self, other: &Num) -> (i128, i128, u32) {
        let places = self.places.max(other.places);
        let up = |n: &Num| n.digits.saturating_mul(ten(places - n.places));
        (up(self), up(other), places)
    }

    /// Its digits as a whole number, and how many of them follow the point.
    pub fn parts(&self) -> (i128, u32) {
        (self.digits, self.places)
    }

    pub fn order(&self, other: &Num) -> Ordering {
        let (a, b, _) = self.level(other);
        a.cmp(&b)
    }

    pub fn plus(&self, other: &Num) -> Result<Num, String> {
        let (a, b, places) = self.level(other);
        Num::new(a.saturating_add(b), places)
    }

    pub fn minus(&self, other: &Num) -> Result<Num, String> {
        self.plus(&other.negated())
    }

    pub fn negated(&self) -> Num {
        Num {
            digits: -self.digits,
            places: self.places,
        }
    }

    pub fn times(&self, other: &Num) -> Result<Num, String> {
        Num::new(
            self.digits.saturating_mul(other.digits),
            self.places + other.places,
        )
    }

    /// `7 / 2` is 3.5 and `1 / 3` is 0.333333333333333.
    pub fn over(&self, other: &Num) -> Result<Num, String> {
        if other.digits == 0 {
            return Err(format!("{self} / 0: nothing can be divided by zero"));
        }
        // Enough digits that the last one kept is right, and one more that
        // says whether anything was left.
        let up = 38 - long(self.digits).min(38);
        let top = self.digits * ten(up.saturating_sub(1));
        let up = up.saturating_sub(1);
        let (q, left) = (top / other.digits, top % other.digits);
        let sign = if (self.digits < 0) == (other.digits < 0) {
            1
        } else {
            -1
        };
        // Brought to thirty digits first: the mark goes after them.
        let cut = long(q).saturating_sub(30);
        let (q2, rest) = (q / ten(cut), q % ten(cut));
        let more = i128::from(left != 0 || rest != 0) * sign;
        let digits = q2 * 10 + more;
        let places = i64::from(self.places + up) - i64::from(other.places) - i64::from(cut) + 1;
        match u32::try_from(places) {
            Ok(places) => Num::new(digits, places),
            Err(_) => {
                let up = u32::try_from(-places).unwrap_or(u32::MAX);
                match (up <= 8).then(|| digits.checked_mul(ten(up))).flatten() {
                    Some(digits) => Num::new(digits, 0),
                    None => Num::new(UNDER, 0),
                }
            }
        }
    }

    /// What is left of a division, with the sign of what was divided.
    pub fn left_by(&self, other: &Num) -> Result<Num, String> {
        if other.digits == 0 {
            return Err(format!("{self} % 0: nothing can be divided by zero"));
        }
        let (a, b, places) = self.level(other);
        Num::new(a % b, places)
    }

    pub fn power(&self, times: i64) -> Result<Num, String> {
        let one = Num {
            digits: 1,
            places: 0,
        };
        let (mut out, mut by) = (one, *self);
        let mut left = times.unsigned_abs();
        while left > 0 {
            if left & 1 == 1 {
                out = out.times(&by)?;
            }
            left >>= 1;
            if left > 0 {
                by = by.times(&by)?;
            }
        }
        if times < 0 {
            one.over(&out)
        } else {
            Ok(out)
        }
    }

    /// Its square root; none below zero.
    pub fn root(&self) -> Option<Num> {
        let x: f64 = self.to_string().parse().ok()?;
        (x >= 0.0).then(|| Num::parse(&format!("{:.14e}", x.sqrt())))?
    }

    /// To so many places, a half away from zero.
    pub fn rounded(&self, places: i64) -> Result<Num, String> {
        let places = places_of(places)?;
        if places >= self.places {
            return Ok(*self);
        }
        Num::new(nearest(self.digits, ten(self.places - places)), places)
    }

    /// The whole number at or below it.
    pub fn floor(&self) -> i128 {
        self.digits.div_euclid(ten(self.places))
    }

    /// Written with exactly so many places: 1060.5 to 2 is `1060.50`.
    pub fn fixed(&self, places: i64, grouped: bool) -> Result<String, String> {
        let n = self.rounded(places)?;
        let places = places_of(places)?;
        Ok(written(
            n.digits * ten(places - n.places),
            places as usize,
            grouped,
        ))
    }

    pub fn sign(&self) -> i128 {
        self.digits.signum()
    }

    /// The whole number it is, when a whole number can hold it.
    pub fn whole(&self) -> Result<i64, String> {
        i64::try_from(self.digits / ten(self.places)).map_err(|_| "the number is too large".into())
    }
}

fn places_of(places: i64) -> Result<u32, String> {
    u32::try_from(places)
        .ok()
        .filter(|p| *p <= PLACES)
        .ok_or_else(|| format!("a number has 0 to {PLACES} places after its point, not {places}"))
}

fn written(digits: i128, places: usize, grouped: bool) -> String {
    let all = format!("{:0>1$}", digits.unsigned_abs(), places + 1);
    let (whole, part) = all.split_at(all.len() - places);
    let mut out = String::new();
    if digits < 0 {
        out.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if grouped && i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
    out
}

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&written(self.digits, self.places as usize, false))
    }
}

/// Whether two numbers are the same one: 3 and 3.0 are.
pub fn same(a: &Number, b: &Number) -> bool {
    a == b
        || (a.is_f64() || b.is_f64())
            && matches!((Num::of(a), Num::of(b)), (Some(x), Some(y)) if x.order(&y).is_eq())
}

/// A number as it is shown: without the `.0` or the exponent JSON writes.
pub fn shown(n: &Number) -> String {
    match n.is_f64().then(|| Num::of(n)).flatten() {
        Some(x) => x.to_string(),
        None => n.to_string(),
    }
}

/// The numbers of a list, when it holds nothing else.
pub fn all(items: &[Value]) -> Option<Vec<Num>> {
    items
        .iter()
        .map(|v| Num::read(v).ok())
        .collect::<Option<_>>()
}

pub fn sum(items: &[Num]) -> Result<Num, String> {
    items.iter().try_fold(Num::ZERO, |t, n| t.plus(n))
}

/// The mean of a list; none of an empty one.
pub fn average(items: &[Num]) -> Result<Option<Num>, String> {
    if items.is_empty() {
        return Ok(None);
    }
    let count = Num {
        digits: items.len() as i128,
        places: 0,
    };
    sum(items)?.over(&count).map(Some)
}

/// So many times a duration, in milliseconds: `n * 30s`. Less than nothing is
/// nothing.
pub(crate) fn times(n: &serde_json::Value, unit: &str) -> Result<u64, String> {
    let one = crate::expr::fine_ms(unit).unwrap_or(0);
    let ms = Num::read(n)?.times(&Num::read(&serde_json::json!(one))?)?;
    Ok(ms.floor().clamp(0, i128::from(u64::MAX)) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(t: &str) -> Num {
        Num::parse(t).unwrap_or_else(|| panic!("{t}"))
    }

    #[test]
    fn it_is_worked_out_in_decimal() {
        for (made, want) in [
            (n("0.1").plus(&n("0.2")), "0.3"),
            (n("1.1").times(&n("1.1")), "1.21"),
            (n("1").minus(&n("0.9")), "0.1"),
            (n("7").over(&n("2")), "3.5"),
            (n("1").over(&n("3")), "0.333333333333333"),
            (n("2").over(&n("3")), "0.666666666666667"),
            (n("-2").over(&n("3")), "-0.666666666666667"),
            (n("1").over(&n("0.0001")), "10000"),
            (n("999999999999999").over(&n("7")), "142857142857143"),
            (n("0.000000001").over(&n("1000")), "0.000000000001"),
            (n("5.5").left_by(&n("2")), "1.5"),
            (n("-5.5").left_by(&n("2")), "-1.5"),
            (n("1.05").power(2), "1.1025"),
            (n("2").power(-2), "0.25"),
            (n("2.5").rounded(0), "3"),
            (n("-2.5").rounded(0), "-3"),
            (n("0.875").rounded(2), "0.88"),
            // Past eighteen places nothing is kept.
            (n("0.0000000001").times(&n("0.0000000001")), "0"),
        ] {
            assert_eq!(made.unwrap().to_string(), want);
        }
        assert!(n("1").over(&n("0")).is_err());
        assert!(n("999999999999999").plus(&n("1")).is_err());
        assert!(n("100000000").times(&n("100000000")).is_err());
        assert!(n("0.5").over(&n("0.000000000000000001")).is_err());
        assert_eq!(n("2").root().unwrap().to_string(), "1.4142135623731");
        assert!(n("-1").root().is_none());
    }

    #[test]
    fn what_is_written_is_what_is_read() {
        for (t, want) in [
            ("0.87", "0.87"),
            ("-3", "-3"),
            ("3.0", "3"),
            ("1e-4", "0.0001"),
            ("1.5E3", "1500"),
            ("0.30000000000000004", "0.3"),
            (
                "0.1234567890123456789012345678901234567",
                "0.123456789012346",
            ),
            ("000.50", "0.5"),
            ("0.000", "0"),
            ("1e-99", "0"),
        ] {
            assert_eq!(n(t).to_string(), want, "{t}");
        }
        for t in [
            "", ".", "1.", ".5", "1,5", "abc", "1.2.3", "--1", "1e", "1e30", "NaN",
        ] {
            assert!(Num::parse(t).is_none(), "{t}");
        }
        assert_eq!(n("1234567.5").fixed(2, true).unwrap(), "1,234,567.50");
        assert_eq!(n("-0.005").fixed(2, false).unwrap(), "-0.01");
        assert_eq!(n("-0.5").floor(), -1);
        // Whole, it is held as a whole number is.
        assert_eq!(n("3.0").value(), serde_json::json!(3));
        assert!(same(&Number::from(3), &Number::from_f64(3.0).unwrap()));
        assert!(!same(&Number::from(3), &Number::from_f64(3.5).unwrap()));
    }

    /// Held as a float, a number of fifteen digits is still that number.
    #[test]
    fn a_float_holds_it_whole() {
        let mut x: u64 = 7;
        for _ in 0..20_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let digits = i128::from(x >> 12) % UNDER;
            let made = Num::new(digits, (x % 19) as u32).unwrap();
            let back = Num::read(&made.value()).unwrap();
            assert_eq!(made.to_string(), back.to_string());
        }
    }
}
