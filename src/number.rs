//! Numbers that are not whole: a score, a rate, a temperature.
//!
//! A `Number` is worked out in decimal, as a person does it: `0.1 + 0.2` is
//! 0.3, and nothing is ever off by the last place a binary fraction cannot
//! write. It keeps fifteen digits, however large or small it is, up to what a
//! JSON number holds (about 1.8e308); what a division gives beyond them is
//! rounded, a half away from zero. One that is whole and that an `Int` can hold
//! keeps every digit.
//!
//! It is held as a JSON number, the form tools and models write. A number of
//! at most fifteen digits comes back from a float as it went in, so nothing
//! is lost on the way. One that turns out whole is held as whole numbers
//! are: 3 is one value, whichever type it has.

use serde_json::{Number, Value};
use std::cmp::Ordering;

/// The digits kept.
const KEPT: i64 = 15;
/// The most places it can be asked to be written with.
const PLACES: i64 = 18;
/// So many digits are always held by what it is worked out in.
const ROOM: i64 = 36;
/// Written out whole up to so many digits before the point, and from so many
/// places after it; with an exponent beyond.
const PLAIN: std::ops::RangeInclusive<i64> = -17..=21;

/// `digits` tenths, hundredths... to the `places`: 0.87 is 87 to 2 places,
/// and 6.02e23 is 602 to -21.
#[derive(Clone, Copy, Debug)]
pub struct Num {
    digits: i128,
    places: i64,
}

fn ten(p: i64) -> i128 {
    10i128.pow(p as u32)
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

fn long(digits: i128) -> i64 {
    (digits.unsigned_abs().checked_ilog10()).map_or(1, |n| i64::from(n) + 1)
}

/// What is left of `n * 10^power` by `by`, all under 2^64.
fn left_of(n: u128, mut power: i64, by: u128) -> u128 {
    let (mut out, mut ten) = (n % by, 10 % by);
    while power > 0 {
        if power & 1 == 1 {
            out = out * ten % by;
        }
        ten = ten * ten % by;
        power >>= 1;
    }
    out
}

const TOO_LARGE: &str = "the number is too large: a Number is under 1.8e308";

impl Num {
    pub const ZERO: Num = Num {
        digits: 0,
        places: 0,
    };

    /// Held to what is kept: fifteen digits, or every one before the point
    /// where a whole number can hold them.
    fn new(mut digits: i128, mut places: i64) -> Result<Num, String> {
        if digits == 0 {
            return Ok(Num::ZERO);
        }
        let given = Num { digits, places };
        let over = long(digits) - KEPT;
        if over > 0 {
            let whole = match long(digits) - places {
                16..=19 if places >= 0 => Some(nearest(digits, ten(places))),
                16..=19 => Some(digits * ten(-places)),
                _ => None,
            };
            match whole.filter(|n| i64::try_from(*n).is_ok()) {
                Some(n) => (digits, places) = (n, 0),
                None => (digits, places) = (nearest(digits, ten(over)), places - over),
            }
        }
        while places > 0 && digits % 10 == 0 {
            digits /= 10;
            places -= 1;
        }
        let made = Num { digits, places };
        match made.top() {
            // What a float can hold ends in the midst of these.
            309.. if !made.float().is_finite() => {
                // The largest of them is above what its own first digits say.
                let digits = made.digits - made.sign();
                let less = Num { digits, places };
                match given.float().is_finite() && less.float().is_finite() {
                    true => Ok(less),
                    false => Err(TOO_LARGE.to_string()),
                }
            }
            ..=-300 if made.float() == 0.0 => Ok(Num::ZERO),
            _ => Ok(match made.int() {
                Some(n) => Num {
                    digits: n.into(),
                    places: 0,
                },
                None => made,
            }),
        }
    }

    /// The digits before its point; under one, less than none.
    fn top(&self) -> i64 {
        long(self.digits) - self.places
    }

    /// Itself, where it is a whole number that an `Int` can hold.
    pub fn int(&self) -> Option<i64> {
        match self.places {
            0 => i64::try_from(self.digits).ok(),
            -19..0 => self
                .digits
                .checked_mul(ten(-self.places))
                .and_then(|n| i64::try_from(n).ok()),
            _ => None,
        }
    }

    fn float(&self) -> f64 {
        format!("{}e{}", self.digits, -self.places)
            .parse()
            .unwrap_or(f64::INFINITY)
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
        Num::new(digits, places).ok()
    }

    /// The number a value is. A whole number is taken as it is.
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
        match self.int() {
            Some(i) => i.into(),
            None => Number::from_f64(self.float()).unwrap_or_else(|| 0.into()),
        }
    }

    pub fn value(&self) -> Value {
        Value::Number(self.number())
    }

    /// Its digits as a whole number, and how many of them follow the point:
    /// less than none where noughts follow them before it.
    pub fn parts(&self) -> (i128, i64) {
        (self.digits, self.places)
    }

    pub fn order(&self, other: &Num) -> Ordering {
        let signs = self.sign().cmp(&other.sign());
        if signs.is_ne() || self.digits == 0 {
            return signs;
        }
        let size = match self.top().cmp(&other.top()) {
            // Of one length, they are no more than nineteen places apart.
            Ordering::Equal => {
                let places = self.places.max(other.places);
                let up = |n: &Num| n.digits.abs() * ten(places - n.places);
                up(self).cmp(&up(other))
            }
            longer => longer,
        };
        if self.digits < 0 {
            size.reverse()
        } else {
            size
        }
    }

    pub fn plus(&self, other: &Num) -> Result<Num, String> {
        let (large, small) = match (self.digits, other.digits) {
            (_, 0) => return Num::new(self.digits, self.places),
            (0, _) => return Num::new(other.digits, other.places),
            _ if self.top() >= other.top() => (self, other),
            _ => (other, self),
        };
        let places = (large.places)
            .max(small.places)
            .min(ROOM - large.top())
            .max(large.places);
        let first = large.digits * ten(places - large.places);
        // What of the smaller is past the room is too far from the digits that
        // are kept to change them: neither has more than nineteen.
        let second = match small.places - places {
            up @ ..=0 => small.digits * ten(-up),
            cut @ 1..=37 => small.digits / ten(cut),
            _ => 0,
        };
        Num::new(first + second, places)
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
        let up = 37 - long(self.digits);
        let top = self.digits * ten(up);
        let (q, left) = (top / other.digits, top % other.digits);
        let sign = self.digits.signum() * other.digits.signum();
        let more = i128::from(left != 0) * sign;
        Num::new(q * 10 + more, self.places + up - other.places + 1)
    }

    /// What is left of a division, with the sign of what was divided.
    pub fn left_by(&self, other: &Num) -> Result<Num, String> {
        if other.digits == 0 {
            return Err(format!("{self} % 0: nothing can be divided by zero"));
        }
        let up = other.places - self.places;
        if up >= 0 {
            let of = |n: &Num| n.digits.unsigned_abs();
            let left = left_of(of(self), up, of(other)) as i128;
            return Num::new(left * self.digits.signum(), other.places);
        }
        if self.top() < other.top() {
            return Num::new(self.digits, self.places);
        }
        Num::new(self.digits % (other.digits * ten(-up)), self.places)
    }

    pub fn power(&self, times: i64) -> Result<Num, String> {
        let one = Num {
            digits: 1,
            places: 0,
        };
        let raised = || {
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
            Ok(out)
        };
        match raised() {
            out if times >= 0 => out,
            // One divided by what has no end is nothing, and the reverse.
            Err::<Num, String>(_) => Ok(Num::ZERO),
            Ok(out) if out.digits == 0 && self.digits != 0 => Err(TOO_LARGE.to_string()),
            Ok(out) => one.over(&out),
        }
    }

    /// Its square root; none below zero.
    pub fn root(&self) -> Option<Num> {
        let x = self.float();
        (x >= 0.0).then(|| Num::parse(&format!("{:.14e}", x.sqrt())))?
    }

    /// To so many places, a half away from zero.
    pub fn rounded(&self, places: i64) -> Result<Num, String> {
        self.cut_to(places_of(places)?)
    }

    pub(crate) fn cut_to(&self, places: i64) -> Result<Num, String> {
        match self.places - places {
            ..=0 => Ok(*self),
            cut if cut > long(self.digits) => Ok(Num::ZERO),
            cut => Num::new(nearest(self.digits, ten(cut)), places),
        }
    }

    /// The whole number at or below it.
    pub fn down(&self) -> Num {
        match self.places {
            ..=0 => *self,
            places => Num {
                digits: match places > long(self.digits) {
                    true => -i128::from(self.digits < 0),
                    false => self.digits.div_euclid(ten(places)),
                },
                places: 0,
            },
        }
    }

    /// The whole number at or above it.
    pub fn up(&self) -> Num {
        self.negated().down().negated()
    }

    /// The whole number at or below it; the largest there is, or the least,
    /// where it is beyond them.
    pub fn floor(&self) -> i128 {
        let n = self.down();
        match n.places {
            0 => n.digits,
            _ => (-n.places <= 38)
                .then(|| n.digits.checked_mul(ten(-n.places)))
                .flatten()
                .unwrap_or(match n.digits < 0 {
                    true => i128::MIN,
                    false => i128::MAX,
                }),
        }
    }

    /// Written with exactly so many places: 1060.5 to 2 is `1060.50`.
    pub fn fixed(&self, places: i64, grouped: bool) -> Result<String, String> {
        let n = self.rounded(places)?;
        Ok(n.written(places_of(places)?, grouped))
    }

    pub fn sign(&self) -> i128 {
        self.digits.signum()
    }

    /// The whole number it is, when a whole number can hold it.
    pub fn whole(&self) -> Result<i64, String> {
        let n = if self.digits < 0 {
            self.up()
        } else {
            self.down()
        };
        n.int().ok_or_else(|| "the number is too large".to_string())
    }

    /// Written out, with so many places, no fewer than it has.
    fn written(&self, places: i64, grouped: bool) -> String {
        let noughts = (places - self.places).max(0) as usize;
        let digits = format!("{}{}", self.digits.unsigned_abs(), "0".repeat(noughts));
        let all = format!("{digits:0>0$}", places as usize + 1);
        let (whole, part) = all.split_at(all.len() - places as usize);
        // Nothing but noughts, where it is zero.
        let whole = match whole.trim_start_matches('0') {
            "" => "0",
            whole => whole,
        };
        let mut out = String::new();
        if self.digits < 0 {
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
}

fn places_of(places: i64) -> Result<i64, String> {
    Some(places)
        .filter(|p| (0..=PLACES).contains(p))
        .ok_or_else(|| format!("a number has 0 to {PLACES} places after its point, not {places}"))
}

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.digits == 0 || PLAIN.contains(&self.top()) {
            return f.write_str(&self.written(self.places.max(0), false));
        }
        let digits = self.digits.unsigned_abs().to_string();
        let (first, rest) = digits.trim_end_matches('0').split_at(1);
        let sign = if self.digits < 0 { "-" } else { "" };
        let point = if rest.is_empty() { "" } else { "." };
        write!(f, "{sign}{first}{point}{rest}e{}", self.top() - 1)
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
            // Fifteen digits, wherever the point is.
            (n("0.0000000001").times(&n("0.0000000001")), "1e-20"),
            (n("1").over(&n("3000000")), "0.000000333333333333333"),
            (n("6.02e23").times(&n("2")), "1.204e24"),
            (n("6.02e23").over(&n("6.02e23")), "1"),
            (n("1e300").plus(&n("1e-300")), "1e300"),
            (n("1e-300").minus(&n("1e300")), "-1e300"),
            (n("1e30").minus(&n("1e30")), "0"),
            (n("1e30").left_by(&n("7")), "1"),
            (n("-1e30").left_by(&n("7")), "-1"),
            (n("7").left_by(&n("1e30")), "7"),
            (n("1e-30").left_by(&n("7")), "1e-30"),
            (n("7.5").left_by(&n("1e-30")), "0"),
            (n("1e308").over(&n("1e-308")), "none"),
            (n("1e-308").over(&n("1e308")), "0"),
            (n("10").power(-400), "0"),
            (n("10").power(400), "none"),
            (n("0.1").power(-400), "none"),
            (n("0.1").power(400), "0"),
            (n("2").power(100), "1.26765060022823e30"),
            // Every digit of a whole number that an Int can hold.
            (n("999999999999999").plus(&n("1")), "1000000000000000"),
            (n("9007199254740991").plus(&n("2")), "9007199254740993"),
            (n("9007199254740991").plus(&n("0.5")), "9007199254740992"),
            (n("9007199254740991").minus(&n("1e-30")), "9007199254740991"),
            (n("10000000000000000").over(&n("3")), "3333333333333333"),
            (
                n("9223372036854775807").over(&n("1")),
                "9223372036854775807",
            ),
            (
                n("9223372036854775807").plus(&n("1")),
                "9223372036854780000",
            ),
            (n("9223372036854775807").left_by(&n("10")), "7"),
            (n("100000000000").plus(&n("0.0005")), "100000000000.001"),
            (n("100000000000").plus(&n("0.00049999")), "100000000000"),
            (n("100000000000").minus(&n("1e-40")), "100000000000"),
        ] {
            let made = made.map_or("none".to_string(), |n| n.to_string());
            assert_eq!(made, want);
        }
        assert!(n("1").over(&n("0")).is_err());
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
            ("1e-99", "1e-99"),
            ("1e30", "1e30"),
            ("-6.02E+23", "-6.02e23"),
            ("1.5e20", "150000000000000000000"),
            ("150000000000000000000000", "1.5e23"),
            ("0.000000000000000001", "0.000000000000000001"),
            ("0.0000000000000000015", "0.0000000000000000015"),
            ("0.00000000000000000015", "1.5e-19"),
            ("1.7976931348623157e308", "1.79769313486231e308"),
            ("-1.7976931348623157e308", "-1.79769313486231e308"),
            ("5e-324", "5e-324"),
            ("1e-400", "0"),
            ("12345678901234567890", "12345678901234600000"),
            ("1234567890123456.7", "1234567890123457"),
        ] {
            assert_eq!(n(t).to_string(), want, "{t}");
        }
        for t in [
            "", ".", "1.", ".5", "1,5", "abc", "1.2.3", "--1", "1e", "1e309", "-1e400", "NaN",
        ] {
            assert!(Num::parse(t).is_none(), "{t}");
        }
        assert_eq!(n("1234567.5").fixed(2, true).unwrap(), "1,234,567.50");
        assert_eq!(n("-0.005").fixed(2, false).unwrap(), "-0.01");
        assert_eq!(
            n("1.5e25").fixed(2, true).unwrap(),
            "15,000,000,000,000,000,000,000,000.00"
        );
        assert_eq!(n("1.5e-25").fixed(2, true).unwrap(), "0.00");
        assert_eq!(n("-0.5").floor(), -1);
        assert_eq!(n("-1e-300").floor(), -1);
        assert_eq!(n("1e-300").up().to_string(), "1");
        assert_eq!(n("1e300").floor(), i128::MAX);
        assert_eq!(n("1e300").down().to_string(), "1e300");
        assert!(n("1e300").whole().is_err());
        assert_eq!(n("-3.7").whole(), Ok(-3));
        // Whole, it is held as a whole number is.
        assert_eq!(n("3.0").value(), serde_json::json!(3));
        assert!(same(&Number::from(3), &Number::from_f64(3.0).unwrap()));
        assert!(!same(&Number::from(3), &Number::from_f64(3.5).unwrap()));
    }

    #[test]
    fn they_stand_in_order() {
        let all = [
            "-1e300",
            "-6.02e23",
            "-12",
            "-1.5",
            "-1e-300",
            "0",
            "1e-300",
            "2e-300",
            "0.1",
            "0.11",
            "1",
            "1.000000000001",
            "9.99",
            "10",
            "9007199254740991",
            "9007199254740992",
            "1e30",
            "1.1e30",
            "1e308",
        ];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(n(a).order(&n(b)), i.cmp(&j), "{a} and {b}");
            }
        }
    }

    /// Held as a float, a number of fifteen digits is still that number.
    #[test]
    fn a_float_holds_it_whole() {
        let mut x: u64 = 7;
        for _ in 0..40_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let digits = i128::from(x >> 12) % ten(15);
            let made = Num::new(digits, (x % 600) as i64 - 290).unwrap();
            let back = Num::read(&made.value()).unwrap();
            assert_eq!(made.to_string(), back.to_string());
            assert!(made.order(&back).is_eq());
            assert_eq!(n(&made.to_string()).to_string(), made.to_string());
        }
    }
}
