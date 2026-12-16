//! When a scheduled workflow begins: `cron`, `every`, `at`.
//!
//! Everything here is a pure function of the schedule and a moment, so that
//! the question "when next?" has one answer whoever asks, and can be tested
//! without waiting for the clock.

use crate::ast::{Schedule, When};
use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

/// Five fields, each the set of values it lets through.
struct Cron {
    minutes: Vec<u32>,
    hours: Vec<u32>,
    days: Vec<u32>,
    months: Vec<u32>,
    weekdays: Vec<u32>,
    /// Whether the day of month and the day of week were written as `*`.
    any_day: bool,
    any_weekday: bool,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn field(text: &str, min: u32, max: u32, names: &[&str], what: &str) -> Result<Vec<u32>, String> {
    let number = |t: &str| -> Result<u32, String> {
        let lower = t.to_ascii_lowercase();
        if let Some(i) = names.iter().position(|n| *n == lower) {
            return Ok(i as u32 + min);
        }
        t.parse::<u32>()
            .ok()
            // 7 is Sunday too.
            .map(|n| {
                if what == "day of week" && n == 7 {
                    0
                } else {
                    n
                }
            })
            .filter(|n| (min..=max).contains(n))
            .ok_or(format!("`{t}` is not a {what} ({min}-{max})"))
    };
    let mut out = vec![];
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (
                r,
                s.parse::<u32>()
                    .ok()
                    .filter(|s| *s > 0)
                    .ok_or(format!("`{part}`: the step after `/` is a number above 0"))?,
            ),
            None => (part, 1),
        };
        let (from, to) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (number(a)?, number(b)?)
        } else {
            let n = number(range)?;
            // `5/15` means from 5 on, every 15.
            (n, if part.contains('/') { max } else { n })
        };
        if from > to {
            return Err(format!("`{part}`: a range goes up, {from}-{to} does not"));
        }
        out.extend((from..=to).step_by(step as usize));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn cron(text: &str) -> Result<Cron, String> {
    let f: Vec<&str> = text.split_whitespace().collect();
    if f.len() != 5 {
        return Err(format!(
            "a cron has five fields (minute hour day-of-month month day-of-week), `{text}` has {}",
            f.len()
        ));
    }
    Ok(Cron {
        minutes: field(f[0], 0, 59, &[], "minute")?,
        hours: field(f[1], 0, 23, &[], "hour")?,
        days: field(f[2], 1, 31, &[], "day of month")?,
        months: field(f[3], 1, 12, &MONTHS, "month")?,
        weekdays: field(f[4], 0, 6, &WEEKDAYS, "day of week")?,
        any_day: f[2] == "*",
        any_weekday: f[4] == "*",
    })
}

impl Cron {
    fn day(&self, d: NaiveDate) -> bool {
        if !self.months.contains(&d.month()) {
            return false;
        }
        let by_date = self.days.contains(&d.day());
        let by_week = self.weekdays.contains(&d.weekday().num_days_from_sunday());
        // As cron has always done: with both written, either is enough.
        match (self.any_day, self.any_weekday) {
            (false, false) => by_date || by_week,
            _ => by_date && by_week,
        }
    }
}

fn zone(s: &Schedule) -> Result<Tz, String> {
    match &s.zone {
        None => Ok(Tz::UTC),
        Some(z) => z.parse::<Tz>().map_err(|_| {
            format!("`{z}` is not a time zone (write it as Europe/Paris, America/New_York)")
        }),
    }
}

fn duration(d: &str) -> Result<i64, String> {
    match crate::expr::duration_ms(d) {
        Some(ms) if ms >= 60_000 => Ok(ms),
        _ => Err(format!("`every {d}`: a minute at least (1m, 15m, 6h, 1d)")),
    }
}

/// A moment written with its offset (`2027-01-04T09:00:00+01:00`, or `Z`), or
/// without one, read in the schedule's zone.
fn moment(text: &str, tz: Tz) -> Result<i64, String> {
    if let Ok(t) = DateTime::parse_from_rfc3339(text) {
        return Ok(t.timestamp_millis());
    }
    let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M"))
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M"))
        .map_err(|_| format!("`{text}` is not a date and time: write 2027-01-04T09:00"))?;
    match tz.from_local_datetime(&naive) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Ok(t.timestamp_millis()),
        LocalResult::None => Err(format!(
            "`{text}` does not exist in that zone (the clocks jump over it)"
        )),
    }
}

/// What is wrong with a schedule, if anything.
pub fn validate(s: &Schedule) -> Result<(), String> {
    let tz = zone(s)?;
    match &s.when {
        When::Cron(c) => {
            let c = cron(c)?;
            // 31 February never comes.
            if next_after(s, 0).is_none() {
                let _ = c;
                return Err("this cron never comes".into());
            }
            Ok(())
        }
        When::Every(d) => duration(d).map(|_| ()),
        When::At(t) => moment(t, tz).map(|_| ()),
    }
}

/// The first moment the schedule fires strictly after `after`, both in
/// milliseconds since 1970. None when it never will again.
pub fn next_after(s: &Schedule, after: i64) -> Option<i64> {
    let tz = zone(s).ok()?;
    match &s.when {
        When::Every(d) => {
            let step = duration(d).ok()?;
            Some((after.div_euclid(step) + 1) * step)
        }
        When::At(t) => moment(t, tz).ok().filter(|m| *m > after),
        When::Cron(text) => {
            let c = cron(text).ok()?;
            let start = Utc.timestamp_millis_opt(after).single()?.with_timezone(&tz);
            let mut day = start.date_naive();
            // Five years covers a 29 February.
            for _ in 0..(366 * 5) {
                if c.day(day) {
                    for h in &c.hours {
                        for m in &c.minutes {
                            let local = day.and_hms_opt(*h, *m, 0)?;
                            // A time the clocks skip does not happen; one
                            // they repeat happens the first time.
                            let at = match tz.from_local_datetime(&local) {
                                LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t,
                                LocalResult::None => continue,
                            };
                            if at.timestamp_millis() > after {
                                return Some(at.timestamp_millis());
                            }
                        }
                    }
                }
                day += Duration::days(1);
            }
            None
        }
    }
}

/// A moment as people read it, in the schedule's zone.
pub fn show(s: &Schedule, at: i64) -> String {
    let tz = zone(s).unwrap_or(Tz::UTC);
    match Utc.timestamp_millis_opt(at).single() {
        Some(t) => t.with_timezone(&tz).format("%Y-%m-%d %H:%M %Z").to_string(),
        None => at.to_string(),
    }
}

/// The id of the run a schedule begins at a moment: the same for the same
/// moment, so a server stopped and started again begins it once.
pub fn run_id(workflow: &str, index: usize, at: i64) -> String {
    let stamp = Utc
        .timestamp_millis_opt(at)
        .single()
        .map(|t| t.format("%Y%m%dT%H%M").to_string())
        .unwrap_or_default();
    // A workflow may be named in any alphabet; an id is plain.
    let name: String = workflow
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("sched-{name}-{index}-{stamp}")
}

/// Whether the last run a schedule of a workflow began has not ended, read
/// from the journals in `runs`. A run a queued call was handed to (its id
/// begins with its parent's) is a run of its own: its question does not hold
/// the schedule up.
pub fn busy(runs: &std::path::Path, workflow: &str, i: usize) -> bool {
    let prefix = run_id(workflow, i, 0);
    let prefix = prefix
        .rsplit_once('-')
        .map(|(p, _)| format!("{p}-"))
        .unwrap_or_default();
    std::fs::read_dir(runs).is_ok_and(|dir| {
        dir.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(&prefix)
                && name.ends_with(".jsonl")
                && crate::status(&e.path().to_string_lossy()).is_ok_and(|st| {
                    st["state"] != "done"
                        && st["state"] != "failed"
                        && !st["origin"]["queued"].is_object()
                })
        })
    })
}
