//! Dates and moments, as the language writes them: a date is a text
//! `YYYY-MM-DD`, a moment a text in RFC 3339 (`2027-01-01T23:30:00Z`, as
//! `started` is). These are the methods on them past `.add_days`,
//! `.days_until` and `.weekday`: months and years, working days, the
//! start and end of a month or a week, the week's number, a date written
//! another way, and a moment moved, measured and read in a time zone.

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveTime, SecondsFormat, TimeZone, Utc, Weekday,
};
use serde_json::Value;

/// The methods this module answers, on a text.
pub const NAMES: &[&str] = &[
    "add_months",
    "add_years",
    "add_workdays",
    "workdays_until",
    "is_weekend",
    "month_start",
    "month_end",
    "week_start",
    "year_of",
    "month_of",
    "day_of",
    "iso_week",
    "formatted",
    "is_moment",
    "add_ms",
    "add_seconds",
    "add_minutes",
    "add_hours",
    "minutes_until",
    "seconds_until",
    "ms_until",
    "time_until",
    "later_by",
    "to_duration",
    "is_before",
    "day_in",
    "time_in",
    "moment_at",
    "next_at",
    "is_cron",
    "next_cron",
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn date(t: &str, name: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(t.trim(), "%Y-%m-%d")
        .map_err(|_| {
            let day = match DateTime::parse_from_rfc3339(t.trim()) {
                Ok(_) => format!(
                    ", which is a moment: ask it for the day it is somewhere first, `.day_in(\"Europe/Paris\").{name}(...)`, and for the hour, `.time_in(\"Europe/Paris\")`"
                ),
                Err(_) => String::new(),
            };
            format!("`.{name}` is asked of a date written YYYY-MM-DD, not \"{t}\"{day}")
        })
}

fn moment(t: &str, name: &str) -> Result<DateTime<Utc>, String> {
    DateTime::parse_from_rfc3339(t.trim())
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| {
            format!("`.{name}` is asked of a moment written as `started` is (2027-01-01T23:30:00Z), not \"{t}\"")
        })
}

fn iso(d: NaiveDate) -> Value {
    Value::String(d.format("%Y-%m-%d").to_string())
}

/// To the second, or to the millisecond where it does not fall on one.
fn stamp(d: DateTime<Utc>) -> Value {
    let to = match d.timestamp_subsec_millis() {
        0 => SecondsFormat::Secs,
        _ => SecondsFormat::Millis,
    };
    Value::String(d.to_rfc3339_opts(to, true))
}

fn weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// So many months on, the day kept, or the month's last when it has none
/// (`2027-01-31` a month on is `2027-02-28`).
fn months_on(d: NaiveDate, n: i64) -> Option<NaiveDate> {
    let total = d.year() as i64 * 12 + d.month0() as i64 + n;
    let y = i32::try_from(total.div_euclid(12)).ok()?;
    let m = total.rem_euclid(12) as u32 + 1;
    let last = last_day(y, m)?;
    NaiveDate::from_ymd_opt(y, m, d.day().min(last))
}

fn last_day(y: i32, m: u32) -> Option<u32> {
    let next = if m == 12 {
        NaiveDate::from_ymd_opt(y + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(y, m + 1, 1)?
    };
    Some(next.pred_opt()?.day())
}

fn zone(z: &str, name: &str) -> Result<chrono_tz::Tz, String> {
    z.parse::<chrono_tz::Tz>().map_err(|_| {
        format!("`.{name}`: `{z}` is not a time zone of the IANA database (\"Europe/Paris\")")
    })
}

/// An hour written `HH:MM`.
fn hour(t: &str, name: &str) -> Result<NaiveTime, String> {
    NaiveTime::parse_from_str(t.trim(), "%H:%M")
        .map_err(|_| format!("`.{name}` takes an hour written HH:MM (\"09:30\"), not \"{t}\""))
}

/// The moment a day's clock says that hour in a zone: the first of two where
/// the clock goes back over it, and where it jumps over it, the moment it does.
fn moment_of(day: NaiveDate, at: NaiveTime, z: chrono_tz::Tz) -> Option<DateTime<Utc>> {
    let mut local = day.and_time(at);
    // No clock jumps by more than a day (Samoa left one out of its calendar).
    for _ in 0..=24 * 60 {
        if let Some(m) = z.from_local_datetime(&local).earliest() {
            return Some(m.with_timezone(&Utc));
        }
        local = local.checked_add_signed(Duration::minutes(1))?;
    }
    None
}

/// A date written another way: `YYYY`, `YY`, `MMMM` (the month's name, in
/// English), `MMM` (its first three letters), `MM`, `M`, `DD`, `D`, `dddd`
/// (the day's name), `ddd`; anything else is written as it is.
fn formatted(d: NaiveDate, pattern: &str) -> String {
    let day_name = match d.weekday() {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    };
    let month = MONTHS[d.month0() as usize];
    let tokens: [(&str, String); 10] = [
        ("YYYY", format!("{:04}", d.year())),
        ("MMMM", month.to_string()),
        ("dddd", day_name.to_string()),
        ("MMM", month[..3].to_string()),
        ("ddd", day_name[..3].to_string()),
        ("YY", format!("{:02}", d.year().rem_euclid(100))),
        ("MM", format!("{:02}", d.month())),
        ("DD", format!("{:02}", d.day())),
        ("M", d.month().to_string()),
        ("D", d.day().to_string()),
    ];
    let mut out = String::new();
    let mut rest = pattern;
    'outer: while !rest.is_empty() {
        for (tok, val) in &tokens {
            if let Some(r) = rest.strip_prefix(tok) {
                out.push_str(val);
                rest = r;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The answer of one of these methods, asked of the text `t`.
pub fn call(name: &str, t: &str, args: &[Value]) -> Result<Value, String> {
    let int = |i: usize| {
        args.get(i)
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("`.{name}` takes a whole number"))
    };
    let text = |i: usize| {
        args.get(i)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`.{name}` takes a text"))
    };
    let far = || format!("`.{name}`: that is past the calendar's end");
    // No more than a few thousand years either way.
    let bounded = |n: i64, most: i64| {
        if n.abs() > most {
            Err(format!("`.{name}`: {n} is too far"))
        } else {
            Ok(n)
        }
    };
    Ok(match name {
        "add_months" => iso(months_on(date(t, name)?, bounded(int(0)?, 120_000)?).ok_or_else(far)?),
        "add_years" => {
            iso(months_on(date(t, name)?, bounded(int(0)?, 10_000)? * 12).ok_or_else(far)?)
        }
        "add_workdays" => {
            let mut d = date(t, name)?;
            let n = bounded(int(0)?, 100_000)?;
            let step = if n < 0 { -1 } else { 1 };
            // From a day of the weekend, the first step lands on a working day.
            let mut left = n.abs();
            while left > 0 {
                d = d.checked_add_signed(Duration::days(step)).ok_or_else(far)?;
                if !weekend(d) {
                    left -= 1;
                }
            }
            iso(d)
        }
        "workdays_until" => {
            let a = date(t, name)?;
            let b = date(text(0)?, name)?;
            let (from, to, sign) = if a <= b { (a, b, 1) } else { (b, a, -1) };
            let span = (to - from).num_days();
            if span > 4_000_000 {
                return Err(format!("`.{name}`: the dates are too far apart"));
            }
            // The working days after the first and up to the last.
            let weeks = span / 7;
            let mut n = weeks * 5;
            let mut d = from + Duration::days(weeks * 7);
            while d < to {
                d += Duration::days(1);
                if !weekend(d) {
                    n += 1;
                }
            }
            Value::from(n * sign)
        }
        "is_weekend" => Value::Bool(weekend(date(t, name)?)),
        "month_start" => {
            let d = date(t, name)?;
            iso(d.with_day(1).ok_or_else(far)?)
        }
        "month_end" => {
            let d = date(t, name)?;
            iso(d
                .with_day(last_day(d.year(), d.month()).ok_or_else(far)?)
                .ok_or_else(far)?)
        }
        "week_start" => {
            let d = date(t, name)?;
            iso(d - Duration::days(d.weekday().num_days_from_monday() as i64))
        }
        "year_of" => Value::from(date(t, name)?.year()),
        "month_of" => Value::from(date(t, name)?.month()),
        "day_of" => Value::from(date(t, name)?.day()),
        "iso_week" => Value::from(date(t, name)?.iso_week().week()),
        "formatted" => {
            let (d, pattern) = (date(t, name)?, text(0)?);
            if ["HH", "hh:", ":mm", ":ss"]
                .iter()
                .any(|p| pattern.contains(p))
            {
                return Err(format!(
                    "`.formatted(\"{pattern}\")`: a date has no hour. The hour of a moment is its `.time_in(\"Europe/Paris\")`"
                ));
            }
            Value::String(formatted(d, pattern))
        }
        "is_moment" => Value::Bool(DateTime::parse_from_rfc3339(t.trim()).is_ok()),
        "add_ms" | "add_seconds" => {
            let n = int(0)?;
            let by = match name {
                "add_ms" => Duration::milliseconds(bounded(n, 300_000_000_000_000)?),
                _ => Duration::seconds(bounded(n, 300_000_000_000)?),
            };
            stamp(moment(t, name)?.checked_add_signed(by).ok_or_else(far)?)
        }
        "add_minutes" => {
            let n = bounded(int(0)?, 5_000_000_000)?;
            stamp(
                moment(t, name)?
                    .checked_add_signed(Duration::minutes(n))
                    .ok_or_else(far)?,
            )
        }
        "add_hours" => {
            let n = bounded(int(0)?, 100_000_000)?;
            stamp(
                moment(t, name)?
                    .checked_add_signed(Duration::hours(n))
                    .ok_or_else(far)?,
            )
        }
        "minutes_until" => {
            let a = moment(t, name)?;
            let b = moment(text(0)?, name)?;
            Value::from((b - a).num_minutes())
        }
        "seconds_until" => {
            let a = moment(t, name)?;
            let b = moment(text(0)?, name)?;
            Value::from((b - a).num_seconds())
        }
        "ms_until" => {
            let a = moment(t, name)?;
            let b = moment(text(0)?, name)?;
            Value::from((b - a).num_milliseconds())
        }
        "time_until" => {
            let other = text(0)?;
            let ms = match (date(t, name), date(other, name)) {
                (Ok(a), Ok(b)) => (b - a).num_milliseconds(),
                _ => (moment(other, name)? - moment(t, name)?).num_milliseconds(),
            };
            Value::from(crate::span::shown(ms))
        }
        "later_by" => {
            let by = crate::span::ms(&args[0])?;
            match date(t, name) {
                Ok(day) if by % 86_400_000 == 0 => {
                    let days = Duration::days(by / 86_400_000);
                    iso(day.checked_add_signed(days).ok_or_else(far)?)
                }
                Ok(_) => {
                    return Err(format!(
                        "`.later_by` moves a day by whole days, not by {}: a moment of it is `\"{t}\".moment_at(\"09:00\", \"Europe/Paris\")`",
                        crate::span::shown(by)
                    ))
                }
                Err(_) => {
                    let by = Duration::milliseconds(bounded(by, 300_000_000_000_000)?);
                    stamp(moment(t, name)?.checked_add_signed(by).ok_or_else(far)?)
                }
            }
        }
        "to_duration" => match crate::span::read(t) {
            Some(_) => Value::from(t.trim()),
            None => Value::Null,
        },
        // Two days, or two moments.
        "is_before" => {
            let other = text(0)?;
            Value::Bool(match (date(t, name), date(other, name)) {
                (Ok(a), Ok(b)) => a < b,
                (Ok(_), Err(why)) if moment(other, name).is_err() => return Err(why),
                (Err(why), Ok(_)) if moment(t, name).is_err() => return Err(why),
                (Err(_), Err(_)) => moment(t, name)? < moment(other, name)?,
                _ => {
                    return Err(format!(
                        "`.is_before` compares two days or two moments, not one of each: \"{t}\" and \"{other}\""
                    ))
                }
            })
        }
        "day_in" => {
            let z = zone(text(0)?, name)?;
            iso(moment(t, name)?.with_timezone(&z).date_naive())
        }
        "time_in" => {
            let z = zone(text(0)?, name)?;
            Value::String(
                moment(t, name)?
                    .with_timezone(&z)
                    .format("%H:%M")
                    .to_string(),
            )
        }
        "moment_at" => {
            let day = date(t, name)?;
            let z = zone(text(1)?, name)?;
            stamp(moment_of(day, hour(text(0)?, name)?, z).ok_or_else(far)?)
        }
        "next_at" => {
            let now = moment(t, name)?;
            let at = hour(text(0)?, name)?;
            let z = zone(text(1)?, name)?;
            let mut day = now.with_timezone(&z).date_naive();
            loop {
                let m = moment_of(day, at, z).ok_or_else(far)?;
                if m > now {
                    break stamp(m);
                }
                day = day.succ_opt().ok_or_else(far)?;
            }
        }
        // One that no day ever fits (`0 0 31 2 *`) is a cron of nothing.
        "is_cron" => Value::Bool(
            crate::schedule::cron(t)
                .is_ok_and(|c| crate::schedule::next_of(&c, chrono_tz::Tz::UTC, 0).is_some()),
        ),
        "next_cron" => {
            let now = moment(t, name)?;
            let when = text(0)?;
            let c = crate::schedule::cron(when).map_err(|m| format!("`.next_cron`: {m}"))?;
            let z = zone(text(1)?, name)?;
            let at = crate::schedule::next_of(&c, z, now.timestamp_millis())
                .ok_or_else(|| format!("`.next_cron`: no day fits `{when}`"))?;
            stamp(Utc.timestamp_millis_opt(at).single().ok_or_else(far)?)
        }
        _ => return Err(format!("a text has no `.{name}`")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask(name: &str, t: &str, args: &[Value]) -> Value {
        call(name, t, args).unwrap()
    }

    #[test]
    fn months_keep_the_day_or_take_the_last() {
        assert_eq!(
            ask("add_months", "2027-01-31", &[json!(1)]),
            json!("2027-02-28")
        );
        assert_eq!(
            ask("add_months", "2028-01-31", &[json!(1)]),
            json!("2028-02-29")
        );
        assert_eq!(
            ask("add_months", "2027-03-15", &[json!(-3)]),
            json!("2026-12-15")
        );
        assert_eq!(
            ask("add_years", "2028-02-29", &[json!(1)]),
            json!("2029-02-28")
        );
    }

    #[test]
    fn working_days_skip_the_weekend() {
        // 2027-03-05 is a Friday.
        assert_eq!(
            ask("add_workdays", "2027-03-05", &[json!(1)]),
            json!("2027-03-08")
        );
        assert_eq!(
            ask("add_workdays", "2027-03-08", &[json!(-1)]),
            json!("2027-03-05")
        );
        assert_eq!(
            ask("add_workdays", "2027-03-06", &[json!(1)]),
            json!("2027-03-08")
        );
        assert_eq!(
            ask("add_workdays", "2027-03-05", &[json!(10)]),
            json!("2027-03-19")
        );
        assert_eq!(
            ask("workdays_until", "2027-03-05", &[json!("2027-03-19")]),
            json!(10)
        );
        assert_eq!(
            ask("workdays_until", "2027-03-19", &[json!("2027-03-05")]),
            json!(-10)
        );
        assert_eq!(
            ask("workdays_until", "2027-03-06", &[json!("2027-03-07")]),
            json!(0)
        );
        assert_eq!(ask("is_weekend", "2027-03-06", &[]), json!(true));
    }

    #[test]
    fn parts_and_bounds_of_a_date() {
        assert_eq!(ask("month_end", "2027-02-10", &[]), json!("2027-02-28"));
        assert_eq!(ask("month_start", "2027-02-10", &[]), json!("2027-02-01"));
        assert_eq!(ask("week_start", "2027-03-07", &[]), json!("2027-03-01"));
        assert_eq!(ask("iso_week", "2027-01-01", &[]), json!(53));
        assert_eq!(ask("year_of", "2027-03-08", &[]), json!(2027));
        assert_eq!(ask("month_of", "2027-03-08", &[]), json!(3));
        assert_eq!(ask("day_of", "2027-03-08", &[]), json!(8));
        assert_eq!(
            ask(
                "formatted",
                "2027-03-08",
                &[json!("dddd D MMMM YYYY, DD/MM/YY")]
            ),
            json!("Monday 8 March 2027, 08/03/27")
        );
    }

    #[test]
    fn the_next_time_a_clock_says_an_hour() {
        let paris = json!("Europe/Paris");
        let next = |m: &str, at: &str| ask("next_at", m, &[json!(at), paris.clone()]);
        // 02:00 in Paris is 01:00 in UTC in winter, midnight in summer.
        assert_eq!(
            next("2027-01-01T23:30:00Z", "02:00"),
            "2027-01-02T01:00:00Z"
        );
        assert_eq!(
            next("2027-07-01T23:30:00Z", "02:00"),
            "2027-07-02T00:00:00Z"
        );
        // At that very moment, it is the next day's.
        assert_eq!(
            next("2027-01-02T01:00:00Z", "02:00"),
            "2027-01-03T01:00:00Z"
        );
        // On 28 March 2027 the clocks of Paris go from 02:00 to 03:00.
        assert_eq!(
            next("2027-03-27T23:00:00Z", "02:30"),
            "2027-03-28T01:00:00Z"
        );
        // On 31 October they say 02:30 twice: the first, and once a day.
        assert_eq!(
            next("2027-10-30T23:00:00Z", "02:30"),
            "2027-10-31T00:30:00Z"
        );
        assert_eq!(
            next("2027-10-31T00:30:00Z", "02:30"),
            "2027-11-01T01:30:00Z"
        );
        let at = |d: &str, h: &str| ask("moment_at", d, &[json!(h), paris.clone()]);
        assert_eq!(at("2027-01-04", "09:00"), "2027-01-04T08:00:00Z");
        for (h, z) in [
            ("9h", "Europe/Paris"),
            ("25:00", "Europe/Paris"),
            ("09:00", "Paris"),
        ] {
            assert!(call("next_at", "2027-01-01T00:00:00Z", &[json!(h), json!(z)]).is_err());
        }
    }

    #[test]
    fn the_next_moment_of_a_cron_somebody_wrote() {
        let next = |m: &str, c: &str, z: &str| ask("next_cron", m, &[json!(c), json!(z)]);
        let m = "2027-01-01T23:30:00Z";
        assert_eq!(next(m, "0 */2 * * *", "UTC"), "2027-01-02T00:00:00Z");
        // The first of the month, at nine in Paris.
        assert_eq!(next(m, "0 9 1 * *", "Europe/Paris"), "2027-02-01T08:00:00Z");
        // Strictly after: the moment itself is not its own next.
        let at = "2027-02-01T08:00:00Z";
        assert_eq!(
            next(at, "0 9 1 * *", "Europe/Paris"),
            "2027-03-01T08:00:00Z"
        );
        // The hour the clocks skip in Paris is not there that night.
        let march = "2027-03-27T12:00:00Z";
        assert_eq!(
            next(march, "30 2 * * *", "Europe/Paris"),
            "2027-03-29T00:30:00Z"
        );
        for (c, yes) in [
            ("*/15 9-17 * * mon-fri", true),
            ("0 0 29 2 *", true),
            ("0 0 31 2 *", false),
            ("every day", false),
            ("61 * * * *", false),
            ("", false),
        ] {
            assert_eq!(ask("is_cron", c, &[]), json!(yes), "{c}");
        }
        for (c, z) in [
            ("0 9 * *", "UTC"),
            ("0 0 31 2 *", "UTC"),
            ("0 9 * * *", "Paris"),
        ] {
            assert!(call("next_cron", m, &[json!(c), json!(z)]).is_err(), "{c}");
        }
    }

    #[test]
    fn moments_move_and_are_read_in_a_zone() {
        let m = "2027-01-01T23:30:00Z";
        assert_eq!(
            ask("add_hours", m, &[json!(2)]),
            json!("2027-01-02T01:30:00Z")
        );
        assert_eq!(
            ask("add_minutes", m, &[json!(-30)]),
            json!("2027-01-01T23:00:00Z")
        );
        assert_eq!(
            ask("minutes_until", m, &[json!("2027-01-02T01:00:00Z")]),
            json!(90)
        );
        assert_eq!(
            ask("day_in", m, &[json!("Europe/Paris")]),
            json!("2027-01-02")
        );
        assert_eq!(ask("time_in", m, &[json!("Europe/Paris")]), json!("00:30"));
        assert_eq!(ask("is_moment", m, &[]), json!(true));
        assert_eq!(ask("is_moment", "2027-01-01", &[]), json!(false));
        assert!(call("day_in", m, &[json!("Europe/Pariss")]).is_err());
        assert!(call("add_months", "8 March", &[json!(1)]).is_err());
    }
}
