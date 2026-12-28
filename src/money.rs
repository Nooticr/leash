//! Amounts of money, each with its currency.
//!
//! 18.50 EUR is written `18.50 EUR` in a program and held as
//! `{"money": "18.50", "currency": "EUR"}`: the amount as a person writes
//! it, with exactly the decimals its currency has. Yen have none and dinars
//! have three, so a count of "cents" means a different thing in each; an
//! amount that carries its currency cannot be read a hundred times too
//! large. It is worked out in the currency's smallest unit, in whole
//! numbers: nothing is ever a float.
//!
//! Two amounts in different currencies are never added or compared: that
//! stops the run and says to convert one first, at a rate the program gives.

use serde_json::{json, Value};

/// ISO 4217, list one of 2026-09-17: each currency with the decimals it is
/// written with. Funds, precious metals and codes for testing are left out.
const DECIMALS: [(u32, &str); 3] = [
    (
        2,
        "AED AFN ALL AMD AOA ARS AUD AWG AZN BAM BBD BDT BMD BND BOB BRL BSD BTN BWP BYN BZD CAD CDF CHF CNY COP CRC CUP CVE CZK DKK DOP DZD EGP ERN ETB EUR FJD FKP GBP GEL GHS GIP GMD GTQ GYD HKD HNL HTG HUF IDR ILS INR IRR JMD KES KGS KHR KPW KYD KZT LAK LBP LKR LRD LSL MAD MDL MGA MKD MMK MNT MOP MRU MUR MVR MWK MXN MYR MZN NAD NGN NIO NOK NPR NZD PAB PEN PGK PHP PKR PLN QAR RON RSD RUB SAR SBD SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SVC SYP SZL THB TJS TMT TOP TRY TTD TWD TZS UAH USD UYU UZS VED VES WST XCD XCG YER ZAR ZMW ZWG",
    ),
    (
        0,
        "BIF CLP DJF GNF ISK JPY KMF KRW PYG RWF UGX VND VUV XAF XOF XPF",
    ),
    (3, "BHD IQD JOD KWD LYD OMR TND"),
];

/// How many decimals a currency is written with; none if it is no currency.
pub fn decimals(currency: &str) -> Option<u32> {
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    DECIMALS
        .iter()
        .find(|(_, codes)| codes.split(' ').any(|c| c == currency))
        .map(|(n, _)| *n)
}

/// An amount as it is worked out: so many of the currency's smallest unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Money {
    pub minor: i64,
    pub currency: String,
}

/// "EURO is no currency": what to say of a code that is not on the list.
pub fn unknown(currency: &str) -> String {
    let near = currency.to_uppercase();
    if near != currency && decimals(&near).is_some() {
        return format!("`{currency}` is no currency: it is written `{near}`");
    }
    format!(
        "`{currency}` is no currency: write its three letters as ISO 4217 does, such as EUR, USD or JPY"
    )
}

impl Money {
    pub fn new(minor: i64, currency: &str) -> Result<Money, String> {
        decimals(currency).ok_or_else(|| unknown(currency))?;
        Ok(Money {
            minor,
            currency: currency.into(),
        })
    }

    fn places(&self) -> u32 {
        decimals(&self.currency).unwrap_or(2)
    }

    /// `1060.50`: the amount alone, with its currency's decimals.
    pub fn amount(&self) -> String {
        written(self.minor, self.places(), false)
    }

    /// `1,060.50 EUR`: a comma between thousands.
    pub fn grouped(&self) -> String {
        format!(
            "{} {}",
            written(self.minor, self.places(), true),
            self.currency
        )
    }

    pub fn value(&self) -> Value {
        json!({"money": self.amount(), "currency": self.currency})
    }

    /// The amount of a value, or why it is none.
    pub fn read(v: &Value) -> Result<Money, String> {
        let form = || {
            // One written as a program writes it says what is wrong with it.
            if let Some(Err(why)) = v.as_str().filter(|t| t.contains(' ')).map(Money::parse) {
                return why;
            }
            format!(
                "expected an amount of money, as {{\"money\": \"18.50\", \"currency\": \"EUR\"}}, got {}",
                shown(v)
            )
        };
        let m = v.as_object().filter(|m| m.len() == 2).ok_or_else(form)?;
        let (Some(amount), Some(currency)) = (
            m.get("money").and_then(Value::as_str),
            m.get("currency").and_then(Value::as_str),
        ) else {
            return Err(form());
        };
        let places = decimals(currency).ok_or_else(|| unknown(currency))?;
        let minor = minor_of(amount, places).map_err(|why| format!("{why} in {currency}"))?;
        let read = Money::new(minor, currency)?;
        // One way to write an amount: two that are equal are the same value.
        if read.amount() != amount {
            return Err(format!(
                "an amount in {currency} is written with {}: \"{}\", not \"{amount}\"",
                match places {
                    0 => "no decimals".to_string(),
                    n => format!("{n} decimals"),
                },
                read.amount()
            ));
        }
        Ok(read)
    }

    /// `18.50 EUR`, `1500 JPY`, `-3 USD`: as a program, a table or a command
    /// line writes it. Decimals left out are zeros; more than the currency
    /// has is a mistake.
    pub fn parse(text: &str) -> Result<Money, String> {
        let t = text.trim();
        let (amount, currency) = t.rsplit_once(char::is_whitespace).ok_or_else(|| {
            format!("`{t}` is no amount of money: write it with its currency, as `18.50 EUR`")
        })?;
        let places = decimals(currency).ok_or_else(|| unknown(currency))?;
        let minor =
            minor_of(amount.trim(), places).map_err(|why| format!("{why} in {currency}"))?;
        Money::new(minor, currency)
    }

    fn with(&self, minor: Option<i64>) -> Result<Money, String> {
        Ok(Money {
            minor: minor.ok_or("the amount is too large")?,
            currency: self.currency.clone(),
        })
    }

    fn same_currency(&self, other: &Money, doing: &str) -> Result<(), String> {
        if self.currency == other.currency {
            return Ok(());
        }
        Err(format!(
            "{self} and {other} are in two currencies: they cannot be {doing}. Convert one first, `.converted(0.92, \"{}\")`, at a rate the program gives",
            self.currency
        ))
    }

    pub fn plus(&self, other: &Money) -> Result<Money, String> {
        self.same_currency(other, "added")?;
        self.with(self.minor.checked_add(other.minor))
    }

    pub fn minus(&self, other: &Money) -> Result<Money, String> {
        self.same_currency(other, "taken from one another")?;
        self.with(self.minor.checked_sub(other.minor))
    }

    pub fn by(&self, n: i64) -> Result<Money, String> {
        self.with(self.minor.checked_mul(n))
    }

    pub fn order(&self, other: &Money) -> Result<std::cmp::Ordering, String> {
        self.same_currency(other, "compared")?;
        Ok(self.minor.cmp(&other.minor))
    }

    /// The amount at a rate written in decimals, in another currency: to the
    /// nearest of its smallest unit, a half away from zero.
    pub fn converted(&self, rate: &str, currency: &str) -> Result<Money, String> {
        let (n, scale) = ratio(rate)?;
        self.at_rate(n.into(), scale, rate, currency)
    }

    /// The amount at a rate that is a number.
    pub fn at(&self, rate: &crate::number::Num, currency: &str) -> Result<Money, String> {
        // Past thirty places it changes no unit of any amount.
        let big = || format!("{self} at {rate} is too large an amount");
        let (n, places) = rate.cut_to(30)?.parts();
        let up = u32::try_from(-places.min(0)).map_err(|_| big())?;
        let n = (10i128.checked_pow(up).and_then(|ten| n.checked_mul(ten))).ok_or_else(big)?;
        self.at_rate(n, places.max(0) as u32, &rate.to_string(), currency)
    }

    fn at_rate(&self, n: i128, scale: u32, rate: &str, currency: &str) -> Result<Money, String> {
        let to = decimals(currency).ok_or_else(|| unknown(currency))?;
        let big = || format!("{self} at {rate} is too large an amount");
        let ten = |p: u32| 10i128.checked_pow(p);
        // minor / 10^from * n / 10^scale * 10^to, in one division.
        let top = i128::from(self.minor)
            .checked_mul(n)
            .and_then(|x| x.checked_mul(ten(to)?))
            .ok_or_else(big)?;
        let under = ten(self.places() + scale).ok_or_else(big)?;
        let half = under / 2;
        let rounded = if top < 0 { top - half } else { top + half } / under;
        Money::new(i64::try_from(rounded).map_err(|_| big())?, currency)
    }

    /// So many shares that add up to the whole: what does not divide goes to
    /// the first ones, one smallest unit each. 10.00 EUR in 3 is 3.34, 3.33
    /// and 3.33.
    pub fn shares(&self, n: i64) -> Result<Vec<Money>, String> {
        if !(1..=100_000).contains(&n) {
            return Err(format!("{self} goes in 1 share or more, not {n}"));
        }
        let (each, left) = (self.minor / n, self.minor % n);
        (0..n)
            .map(|i| self.with(Some(each + if i < left.abs() { left.signum() } else { 0 })))
            .collect()
    }
}

impl std::fmt::Display for Money {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.amount(), self.currency)
    }
}

fn written(minor: i64, places: u32, commas: bool) -> String {
    let digits = format!("{:0>w$}", minor.unsigned_abs(), w = places as usize + 1);
    let (whole, rest) = digits.split_at(digits.len() - places as usize);
    let mut out = String::from(if minor < 0 { "-" } else { "" });
    for (i, c) in whole.chars().enumerate() {
        if commas && i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if places > 0 {
        out.push('.');
        out.push_str(rest);
    }
    out
}

/// "18.5" with two places is 1850. Nothing is rounded away: "18.505" is
/// refused, unless what is past the places is zeros.
fn minor_of(amount: &str, places: u32) -> Result<i64, String> {
    let bad = || format!("`{amount}` is no amount");
    let (sign, digits) = match amount.strip_prefix('-') {
        Some(d) => (-1i64, d),
        None => (1, amount),
    };
    let (whole, rest) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty()
        || !all_digits(whole)
        || !all_digits(rest)
        || (digits.contains('.') && rest.is_empty())
    {
        return Err(bad());
    }
    let places = places as usize;
    let (kept, past) = rest.split_at(rest.len().min(places));
    if past.bytes().any(|b| b != b'0') {
        return Err(format!("`{amount}` has more decimals than there are"));
    }
    format!("{whole}{kept:0<places$}")
        .parse::<i64>()
        .map(|n| n * sign)
        .map_err(|_| format!("`{amount}` is too large an amount"))
}

/// A rate as a whole number and how many of its digits are decimals:
/// "0.9234" is (9234, 4).
fn ratio(rate: &str) -> Result<(i64, u32), String> {
    let bad = || {
        format!("`{rate}` is no rate: write it as a number with a point, as a text (\"0.9234\")")
    };
    let t = rate.trim();
    let digits = t.strip_prefix('-').unwrap_or(t);
    let (whole, rest) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(rest.bytes())
            .all(|b| b.is_ascii_digit())
        || (digits.contains('.') && rest.is_empty())
        || rest.len() > 12
    {
        return Err(bad());
    }
    let n: i64 = format!("{whole}{rest}").parse().map_err(|_| bad())?;
    Ok((if t.starts_with('-') { -n } else { n }, rest.len() as u32))
}

/// A value that is no amount, as JSON, cut short. Not by `expr::text`, which
/// asks this module how an amount is written.
fn shown(v: &Value) -> String {
    let whole = v.to_string();
    let mut short: String = whole.chars().take(60).collect();
    if short.len() < whole.len() {
        short.push('…');
    }
    short
}

/// The sum of a list of amounts: none of an empty one, which is in no
/// currency.
pub fn sum(items: &[Value]) -> Result<Value, String> {
    let mut total: Option<Money> = None;
    for x in items {
        let m = Money::read(x)?;
        total = Some(match total {
            Some(t) => t.plus(&m)?,
            None => m,
        });
    }
    Ok(total.map(|t| t.value()).unwrap_or(Value::Null))
}

/// What to say of two amounts written in two currencies.
pub fn two_currencies(a: &Value, b: &Value) -> Option<String> {
    let (a, b) = (Money::read(a).ok()?, Money::read(b).ok()?);
    a.same_currency(&b, "put together").err()
}

/// Amounts of one currency, the smallest first.
pub fn sorted(mut items: Vec<Money>) -> Result<Vec<Value>, String> {
    for pair in items.windows(2) {
        pair[0].order(&pair[1])?;
    }
    items.sort_by_key(|m| m.minor);
    Ok(items.iter().map(Money::value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(t: &str) -> Money {
        Money::parse(t).unwrap_or_else(|e| panic!("{t}: {e}"))
    }

    #[test]
    fn an_amount_has_the_decimals_of_its_currency() {
        for (text, minor, amount) in [
            ("18.50 EUR", 1850, "18.50"),
            ("18.5 EUR", 1850, "18.50"),
            ("18 EUR", 1800, "18.00"),
            ("1500 JPY", 1500, "1500"),
            ("1500.00 JPY", 1500, "1500"),
            ("1.234 KWD", 1234, "1.234"),
            ("-0.05 USD", -5, "-0.05"),
            ("0 EUR", 0, "0.00"),
        ] {
            assert_eq!(
                (m(text).minor, m(text).amount().as_str()),
                (minor, amount),
                "{text}"
            );
            assert_eq!(Money::read(&m(text).value()).unwrap(), m(text));
        }
        assert_eq!(m("1234567.80 EUR").grouped(), "1,234,567.80 EUR");
        assert_eq!(m("-1234 JPY").grouped(), "-1,234 JPY");
    }

    #[test]
    fn what_is_no_amount_is_refused() {
        for t in [
            "18.505 EUR",
            "15.5 JPY",
            "18,50 EUR",
            "18. EUR",
            ".5 EUR",
            "EUR",
            "18",
            "+3 EUR",
            "1e3 EUR",
            "3 eur",
            "3 XXX",
            "3 XAU",
            "99999999999999999999 EUR",
            "- 3 EUR",
        ] {
            assert!(Money::parse(t).is_err(), "{t} was read as an amount");
        }
        for v in [
            json!({"money": "18.5", "currency": "EUR"}),
            json!({"money": 18, "currency": "EUR"}),
            json!({"money": "018.50", "currency": "EUR"}),
            json!({"money": "-0.00", "currency": "EUR"}),
            json!({"money": "1.00", "currency": "EUR", "fee": 1}),
            json!({"amount": 1850, "currency": "EUR"}),
            json!("18.50 EUR"),
        ] {
            assert!(Money::read(&v).is_err(), "{v} was taken");
        }
        // Written into a text, what only looks like an amount is its JSON.
        let v = json!({"money": 18, "currency": "EUR"});
        assert_eq!(crate::expr::text(&v), v.to_string());
        assert!(Money::parse("3 eur").unwrap_err().contains("written `EUR`"));
    }

    #[test]
    fn two_currencies_are_never_put_together() {
        let (a, b) = (m("5 EUR"), m("5 USD"));
        for e in [
            a.plus(&b).unwrap_err(),
            a.minus(&b).unwrap_err(),
            a.order(&b).unwrap_err(),
        ] {
            assert!(
                e.contains("two currencies") && e.contains(".converted("),
                "{e}"
            );
        }
        assert_eq!(a.plus(&m("0.01 EUR")).unwrap(), m("5.01 EUR"));
        assert!(m("92233720368547758.07 EUR").plus(&m("0.01 EUR")).is_err());
    }

    #[test]
    fn a_rate_is_exact_and_rounds_a_half_away_from_zero() {
        for (from, rate, to, gives) in [
            ("1500 JPY", "0.0061", "EUR", "9.15 EUR"),
            ("100.00 USD", "0.92345", "EUR", "92.35 EUR"),
            ("-100.00 USD", "0.92345", "EUR", "-92.35 EUR"),
            ("9.15 EUR", "163.934", "JPY", "1500 JPY"),
            ("1.000 KWD", "3.25", "USD", "3.25 USD"),
            ("19.99 EUR", "0.2", "EUR", "4.00 EUR"),
            ("0.01 EUR", "0.5", "EUR", "0.01 EUR"),
            ("0.01 EUR", "0.49", "EUR", "0.00 EUR"),
        ] {
            assert_eq!(
                m(from).converted(rate, to).unwrap(),
                m(gives),
                "{from} at {rate}"
            );
        }
        for rate in ["", "0,92", "1.", "abc", "1e2", "0.1234567890123"] {
            assert!(m("1 EUR").converted(rate, "USD").is_err(), "{rate:?}");
        }
    }

    #[test]
    fn shares_add_up_to_the_whole() {
        for (whole, n) in [
            ("10.00 EUR", 3),
            ("-10.00 EUR", 3),
            ("1 JPY", 4),
            ("0 EUR", 2),
        ] {
            let shares = m(whole).shares(n).unwrap();
            assert_eq!(shares.len() as i64, n);
            assert_eq!(shares.iter().map(|s| s.minor).sum::<i64>(), m(whole).minor);
            let (lo, hi) = (
                shares.iter().map(|s| s.minor).min(),
                shares.iter().map(|s| s.minor).max(),
            );
            assert!(hi.unwrap() - lo.unwrap() <= 1);
        }
        assert!(m("10 EUR").shares(0).is_err());
    }
}
