//! When a scheduled workflow begins: `cron`, `every`, `at`.
//!
//! Everything here is a pure function of the schedule and a moment, so that
//! the question "when next?" has one answer whoever asks, and can be tested
//! without waiting for the clock.

use crate::ast::{Schedule, When};
use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

/// Five fields, each the set of values it lets through.
pub(crate) struct Cron {
    pub(crate) minutes: Vec<u32>,
    pub(crate) hours: Vec<u32>,
    days: Vec<u32>,
    months: Vec<u32>,
    pub(crate) weekdays: Vec<u32>,
    /// Whether the day of month and the day of week were written as `*`.
    any_day: bool,
    pub(crate) any_weekday: bool,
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

pub(crate) fn cron(text: &str) -> Result<Cron, String> {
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
    pub(crate) fn day(&self, d: NaiveDate) -> bool {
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
    zone_of(s.zone.as_deref())
}

fn zone_of(zone: Option<&str>) -> Result<Tz, String> {
    match zone {
        None => Ok(Tz::UTC),
        Some(z) => z.parse::<Tz>().map_err(|_| {
            format!("`{z}` is not a time zone (write it as Europe/Paris, America/New_York)")
        }),
    }
}

pub(crate) fn duration(d: &str) -> Result<i64, String> {
    match crate::expr::duration_ms(d) {
        Some(ms) if ms >= 1000 => Ok(ms),
        _ => Err(format!("`every {d}`: a second at least (10s, 15m, 6h, 1d)")),
    }
}

/// Whether its moments are told apart by the second: `every 10s`, and `after`,
/// whose moments are wherever its last run ended.
pub fn fine(s: &Schedule) -> bool {
    match &s.when {
        When::Every(d) => duration(d).is_ok_and(|ms| ms < 60_000),
        When::After(_) => true,
        _ => false,
    }
}

/// How the last run a schedule began stands.
pub enum Last {
    /// It never began one, or none of them is kept.
    Never,
    /// The run of this id has not ended.
    Going(String),
    /// When it ended, in milliseconds.
    Ended(i64),
}

/// What `after 10m` counts from. `known`: the run it last began, where that is
/// remembered; else it is the newest among the schedule's journals.
pub fn last_run(runs: &std::path::Path, workflow: &str, i: usize, known: Option<&String>) -> Last {
    let there = |id: &String| runs.join(format!("{id}.jsonl")).exists();
    let Some(id) = known
        .filter(|id| there(id))
        .cloned()
        .or_else(|| its_runs(runs, workflow, i).pop())
    else {
        return Last::Never;
    };
    if !seen_over(runs, &id) && going(runs, &id) {
        return Last::Going(id);
    }
    // The end is the last thing said, or near it; one that began again has
    // its work go on in the run that took its place.
    let text = crate::journal::text(runs.join(format!("{id}.jsonl"))).unwrap_or_default();
    let mut ended = Last::Never;
    for line in text.lines().rev().take(200) {
        let Ok(e) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let next = e["data"]["child"].as_str();
        match (e["kind"].as_str().unwrap_or(""), next) {
            ("run.spawned", Some(next)) if e["data"]["again"].is_u64() && next != id => {
                return last_run(runs, workflow, i, Some(&next.to_string()));
            }
            ("run.done" | "run.failed" | "run.cancelled", _) if matches!(ended, Last::Never) => {
                ended = e["ts"].as_i64().map_or(Last::Never, Last::Ended);
            }
            _ => {}
        }
    }
    ended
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

/// What is wrong with the moments of a schedule or of a shift, if anything.
pub fn validate_when(when: &When, zone: Option<&str>) -> Result<(), String> {
    let tz = zone_of(zone)?;
    match when {
        When::Cron(c) => {
            let c = cron(c)?;
            // 31 February never comes.
            let from = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap_or_default();
            if !(0..366 * 5).any(|n| c.day(from + Duration::days(n))) {
                return Err("this cron never comes".into());
            }
            Ok(())
        }
        When::Every(d) => duration(d).map(|_| ()),
        When::After(d) => duration(d)
            .map(|_| ())
            .map_err(|_| format!("`after {d}`: a second at least (30s, 10m, 1d)")),
        When::At(t) => moment(t, tz).map(|_| ()),
        When::Start => Ok(()),
    }
}

/// What is wrong with a schedule, if anything.
pub fn validate(s: &Schedule) -> Result<(), String> {
    validate_when(&s.when, s.zone.as_deref())?;
    if matches!(s.when, When::Start) {
        let beside = [
            ("spread", s.spread.is_some()),
            ("late", s.late.is_some()),
            ("when", s.cond.is_some()),
            ("in shift", s.shift.is_some()),
        ];
        if let Some((word, _)) = beside.iter().find(|(_, there)| *there) {
            return Err(format!(
                "`at start` is the moment a server starts, and takes no `{word}`: look at it in the workflow, with an `if`"
            ));
        }
    }
    if let When::After(d) = &s.when {
        let beside = [
            (
                "zone",
                s.zone.is_some(),
                "it counts from the end of a run, not from a time of day",
            ),
            (
                "late",
                s.late.is_some(),
                "one that no server was there for begins as soon as one is",
            ),
            (
                "overlap allow",
                s.overlap,
                "it begins once the last run has ended",
            ),
            (
                "in shift",
                s.shift.is_some(),
                "it has no hours for a tenant to set",
            ),
        ];
        if let Some((word, _, why)) = beside.iter().find(|(_, there, _)| *there) {
            return Err(format!("`after {d}` takes no `{word}`: {why}"));
        }
    }
    if let Some(d) = &s.spread {
        let ms = crate::expr::duration_ms(d)
            .filter(|ms| *ms >= 1000)
            .ok_or(format!(
                "`spread {d}`: a duration of a second at least (30s, 10m, 1h)"
            ))?;
        if let Some(gap) = shortest_gap(s) {
            if ms >= gap {
                return Err(format!(
                    "`spread {d}` is as long as the time between two of its moments ({} minutes): a run would begin after the next moment's; keep it shorter",
                    gap / 60_000
                ));
            }
        }
    }
    if let Some(d) = &s.late {
        let fits = late_ms(s).is_some_and(|ms| (60_000..=31 * 86_400_000).contains(&ms));
        if !fits {
            return Err(format!(
                "`late {d}`: how long after its moment a run may still begin, a minute at least and 31 days at most (30m, 12h, 2d)"
            ));
        }
    }
    Ok(())
}

/// How late a run of the schedule may begin, if it says so.
pub fn late_ms(s: &Schedule) -> Option<i64> {
    s.late.as_deref().and_then(crate::expr::duration_ms)
}

/// The first moment after `after` that the five fields of a cron text let
/// through, as the clocks of `tz` say. None when there is none in five years.
pub(crate) fn next_of(c: &Cron, tz: Tz, after: i64) -> Option<i64> {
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
        day = day.succ_opt()?;
    }
    None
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
        // Its moment is the server's, not the clock's.
        When::Start => None,
        // Nor these: they are a run's (`Hours::from_last`).
        When::After(_) => None,
        When::Cron(text) => next_of(&cron(text).ok()?, tz, after),
    }
}

/// A moment as people read it, in the schedule's zone.
pub fn show(s: &Schedule, at: i64) -> String {
    let tz = zone(s).unwrap_or(Tz::UTC);
    match Utc.timestamp_millis_opt(at).single() {
        Some(t) => {
            let shape = match fine(s) {
                true => "%Y-%m-%d %H:%M:%S %Z",
                false => "%Y-%m-%d %H:%M %Z",
            };
            t.with_timezone(&tz).format(shape).to_string()
        }
        None => at.to_string(),
    }
}

/// `run_id`, to the second where two moments fall in one minute.
pub fn moment_id(s: &Schedule, workflow: &str, index: usize, at: i64) -> String {
    let id = run_id(workflow, index, at);
    match fine(s) {
        true => format!("{id}{:02}", at.div_euclid(1000).rem_euclid(60)),
        false => id,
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
    busy_run(runs, workflow, i).is_some()
}

/// The run of the schedule that has not ended, if there is one, read from
/// every journal it made: what a clock that has not begun one yet looks at,
/// once. After that it reads only the journal of the run it began (`going`):
/// a schedule's journals grow by one at every moment, and reading them all at
/// each one, for every tenant, is what made the clock slow.
pub fn busy_run(runs: &std::path::Path, workflow: &str, i: usize) -> Option<String> {
    // The newest first: the run going is almost always the last one.
    let names = its_runs(runs, workflow, i);
    names.into_iter().rev().find(|id| going(runs, id))
}

/// The runs of the schedule that are kept, the oldest first.
fn its_runs(runs: &std::path::Path, workflow: &str, i: usize) -> Vec<String> {
    let prefix = run_id(workflow, i, 0);
    let prefix = prefix
        .rsplit_once('-')
        .map(|(p, _)| format!("{p}-"))
        .unwrap_or_default();
    let mut names: Vec<String> = std::fs::read_dir(runs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".jsonl"))
        .map(|n| n.trim_end_matches(".jsonl").to_string())
        .collect();
    names.sort();
    names
}

/// Whether the run of this id has not ended: its journal is there and it is
/// not done, failed or cancelled. A call waiting for a person (`queued`) is
/// a run of its own that does not hold the schedule back.
pub fn going(runs: &std::path::Path, id: &str) -> bool {
    let path = runs.join(format!("{id}.jsonl"));
    path.exists()
        && match crate::status(&path.to_string_lossy()) {
            Ok(st) => {
                st["state"] != "done"
                    && st["state"] != "failed"
                    && st["state"] != "cancelled"
                    && !st["origin"]["queued"].is_object()
            }
            // One that cannot be read just now is not known to be over.
            Err(m) => crate::held_up::by_the_machine(&m),
        }
}

/// Whether the last line of its journal says the run of this id has ended.
/// Read from the end of the file alone, however long: for one looked at each
/// second. (`going` reads the whole, and is the one that is sure.)
pub(crate) fn seen_over(runs: &std::path::Path, id: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let end = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(runs.join(format!("{id}.jsonl")))?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(64 * 1024)))?;
        let mut last = vec![];
        f.read_to_end(&mut last)?;
        Ok(last)
    };
    let Ok(end) = end() else { return true };
    let end = String::from_utf8_lossy(&end);
    let last = end.trim_end().rsplit('\n').next().unwrap_or("");
    serde_json::from_str::<serde_json::Value>(last).is_ok_and(|e| {
        let kind = e["kind"].as_str().unwrap_or("");
        matches!(kind, "run.done" | "run.failed" | "run.cancelled")
    })
}

/// How long a tenant's moments of this schedule are put off: a share of its
/// `spread` that is the tenant's own and the same at every moment (a hash of
/// the tenant), to the second. The share is the tenant's, not the
/// schedule's: every schedule of the program with the same spread is put off
/// by the same amount for one tenant, so its day moves as one and a schedule
/// written to follow another (a brief at 7:00, its follow-up at 7:40) still
/// follows it. Without a spread, none: the moment is the one written.
pub fn offset_ms(s: &Schedule, tenant: &str) -> i64 {
    let Some(spread) = s.spread.as_deref().and_then(crate::expr::duration_ms) else {
        return 0;
    };
    let seconds = (spread / 1000).max(1) as u64;
    (stable_hash(&[tenant]) % seconds) as i64 * 1000
}

/// FNV-1a over the parts, each ended by a zero byte: the same number for
/// the same parts on every machine and in every version, which a spread and
/// a shard need (a std hasher may change between builds).
pub fn stable_hash(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain(std::iter::once(0)) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// The shortest time between two moments of a schedule, from a year of its
/// moments (ten weeks of them, which holds a month's): what a spread must stay under, or one moment's run would begin
/// after the next moment's. None for a schedule that happens once.
pub fn shortest_gap(s: &Schedule) -> Option<i64> {
    if matches!(s.when, When::At(_) | When::Start | When::After(_)) {
        return None;
    }
    // From a fixed day, so that the answer is the same whoever asks.
    let mut at = Utc
        .with_ymd_and_hms(2027, 1, 1, 0, 0, 0)
        .single()?
        .timestamp_millis();
    let end = at + 70 * 86_400_000;
    let mut gap: Option<i64> = None;
    let mut prev: Option<i64> = None;
    for _ in 0..3_000 {
        let Some(next) = next_after(s, at) else {
            break;
        };
        if let Some(p) = prev {
            gap = Some(gap.map_or(next - p, |g| g.min(next - p)));
        }
        prev = Some(next);
        at = next;
        if at > end {
            break;
        }
    }
    gap
}

/// Whether a moment of a schedule begins a run, from its `when`: true when
/// it has none. The condition reads the tenant's profile, `today` in the
/// tenant's day, and the notes on its board (the workflow's own and the
/// shared sets), each as a run beginning now would read it. Nothing is
/// called: a profile served by a tool is fetched by the caller, once.
pub fn holds(
    file: &crate::ast::File,
    workflow: &crate::ast::Workflow,
    s: &Schedule,
    profile: &serde_json::Value,
    board: Option<&dyn crate::board::Board>,
    now: i64,
) -> Result<bool, String> {
    let zone = crate::zone::of_run(file, profile);
    Asked::new(file, workflow, s, profile, board, now)?.at(now, zone.as_deref())
}

/// A schedule's `when` with what it reads read once: asked of one moment, or
/// of many to come as things stand now.
pub struct Asked<'a> {
    file: &'a crate::ast::File,
    s: &'a Schedule,
    globals: std::collections::HashMap<String, serde_json::Value>,
}

impl<'a> Asked<'a> {
    pub fn new(
        file: &'a crate::ast::File,
        workflow: &crate::ast::Workflow,
        s: &'a Schedule,
        profile: &serde_json::Value,
        board: Option<&dyn crate::board::Board>,
        now: i64,
    ) -> Result<Asked<'a>, String> {
        use serde_json::Value;
        let mut globals: std::collections::HashMap<String, Value> = Default::default();
        let Some(cond) = &s.cond else {
            return Ok(Asked { file, s, globals });
        };
        let mut read = vec![];
        crate::expr::reads(cond, &mut vec![], &mut read);
        if file.tenant.is_some() {
            globals.insert("tenant".into(), profile.clone());
        }
        let notes_of = |holder: &str,
                        decls: &[crate::ast::NoteDecl]|
         -> Result<serde_json::Map<String, Value>, String> {
            let held = match board {
                Some(b) => crate::board::kept(
                    b,
                    "",
                    &crate::keep::Op::Notes {
                        workflow: holder.to_string(),
                    },
                    now.max(0) as u64,
                )
                .map_err(|m| format!("the notes of `{holder}`: {m}"))?,
                None => Value::Null,
            };
            let none = std::collections::HashMap::new();
            let env = crate::expr::Env {
                file,
                globals: &none,
                scopes: &[],
                agents: &[],
            };
            let mut out = serde_json::Map::new();
            for n in decls {
                let v = match held.get(&n.name) {
                    Some(h) if !h["value"].is_null() => h["value"].clone(),
                    _ => crate::expr::eval(&n.default, &env, &[], &mut crate::host::NoHost)
                        .map_err(|m| format!("note `{}`: its start: {m}", n.name))?,
                };
                out.insert(n.name.clone(), v);
            }
            Ok(out)
        };
        let own: Vec<_> = workflow
            .body
            .notes
            .iter()
            .filter(|n| read.contains(&n.name))
            .cloned()
            .collect();
        if !own.is_empty() {
            // Those of the run the moment would begin.
            let mut with = serde_json::Map::new();
            for (n, e) in &s.inputs {
                with.insert(n.clone(), crate::testing::eval_in(file, e, &Value::Null)?);
            }
            let holder = crate::others::holder(file, workflow, &Value::Object(with))?;
            globals.extend(notes_of(&holder, &own)?);
        }
        for set in file.shared_notes.iter().filter(|x| read.contains(&x.name)) {
            let v = notes_of(&set.name, &set.notes)?;
            globals.insert(set.name.clone(), Value::Object(v));
        }
        Ok(Asked { file, s, globals })
    }

    /// Whether it holds at a moment, `today` being the day it is then in
    /// `zone`.
    pub fn at(&mut self, at: i64, zone: Option<&str>) -> Result<bool, String> {
        use serde_json::Value;
        let Some(cond) = &self.s.cond else {
            return Ok(true);
        };
        if let Some(day) = crate::zone::day_at(at, zone) {
            self.globals.insert("today".into(), Value::String(day));
        }
        let env = crate::expr::Env {
            file: self.file,
            globals: &self.globals,
            scopes: &[],
            agents: &[],
        };
        let src = &self.s.cond_src;
        match crate::expr::eval(cond, &env, &[], &mut crate::host::NoHost) {
            Ok(Value::Bool(b)) => Ok(b),
            Ok(v) => Err(format!("`when {src}` gives {v}, not true or false")),
            Err(m) => Err(format!("`when {src}`: {m}")),
        }
    }
}
