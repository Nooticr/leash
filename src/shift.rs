//! The hours a tenant sets for itself: `shift pricing cron "30 7 * * *"`.
//!
//! A program says when a part of it works (one employee, one job), and its
//! schedules say they belong to it: `schedule shift pricing` begins at the
//! shift's own moments, `schedule cron "40 9 * * mon" in shift pricing` at
//! moments of its own that move with it. The operator then sets, for one
//! tenant, another time, other days, another zone, an interval or no work at
//! all (`PUT /tenants/{id}/shifts`), and skips one moment
//! (`POST /tenants/{id}/schedules/skip`).
//!
//! What a tenant set is kept in its folder, not asked of its profile: a
//! profile served by a tool is a call, and to know whether a moment has come
//! the clock would have to make one for every tenant at every tick.
//!
//! A moment keeps the name of the one the program wrote (the run's id), so a
//! change of hours moves a day's run and never adds a second one: a run that
//! began at 7:30 is not begun again when the shift is moved to 9:15 the same
//! day, unless the operator says so with the change (`"again": true`), and a
//! moment skipped stays skipped wherever it is moved to.

use crate::ast::{File, Schedule, ShiftDecl, When, Workflow};
use crate::schedule::{self, Cron};
use chrono::{Datelike, Duration, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// The file of a tenant's folder that keeps what it set.
pub const FILE: &str = ".shifts.json";
/// The most crons one shift is given by a tenant.
const MOST_CRONS: usize = 24;
/// How long a skipped moment is remembered once it is past: longer than any
/// change of days can put it off.
const SKIP_KEPT_MS: i64 = 30 * 86_400_000;
const LAST_SECOND: i64 = 86_399;
const LAST_MINUTE: i64 = 1_439;

/// Gives each `schedule shift x` the moments of its shift, before anything
/// reads a schedule, and says what does not hold.
pub fn settle(file: &mut File) -> Vec<String> {
    let mut errs = vec![];
    let decls = file.shifts.clone();
    for (n, d) in decls.iter().enumerate() {
        if let Err(m) = schedule::validate_when(&d.when, d.zone.as_deref()) {
            errs.push(format!("line {}: shift `{}`: {m}", d.line, d.name));
        }
        if decls[..n].iter().any(|x| x.name == d.name) {
            errs.push(format!(
                "line {}: a program has one shift `{}`: it is declared twice",
                d.line, d.name
            ));
        }
    }
    for w in &mut file.workflows {
        for s in &mut w.body.schedules {
            let Some(name) = s.shift.clone() else {
                continue;
            };
            let Some(d) = decls.iter().find(|d| d.name == name) else {
                errs.push(format!(
                    "line {}: schedule: no shift `{name}` is declared{}: write `shift {name} cron \"30 7 * * *\"` at the top of a file",
                    s.line,
                    crate::check::near(&name, decls.iter().map(|d| d.name.as_str()))
                ));
                continue;
            };
            if s.at_shift {
                s.when = d.when.clone();
            }
            if matches!(s.when, When::At(_)) {
                errs.push(format!(
                    "line {}: schedule: `at` is one moment, and does not move with a shift: write a `cron`, or leave `in shift {name}` out",
                    s.line
                ));
            }
            if s.zone.is_none() {
                s.zone = d.zone.clone();
            }
        }
    }
    errs
}

/// What a tenant set for one shift. Each part unsaid is the program's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Own {
    /// The time of day the shift's first moment is moved to, in minutes: the
    /// rest of its day moves by as much.
    pub time: Option<i64>,
    /// Its moments, in place of the program's.
    pub cron: Vec<String>,
    pub every: Option<String>,
    pub zone: Option<String>,
    /// It does not work: none of its schedules has a moment.
    pub off: bool,
    /// Hours nothing of it begins in: what falls in them waits for their end.
    pub quiet: Option<Quiet>,
}

/// `{"from": "20:00", "to": "07:00", "zone": "Europe/Paris"}`, in minutes of
/// the day; over midnight when it ends before it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Quiet {
    pub from: i64,
    pub to: i64,
    /// The shift's own zone when it names none.
    pub zone: Option<String>,
}

fn clock(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn minutes(text: &str) -> Option<i64> {
    let (h, m) = text.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

impl Own {
    fn read(name: &str, v: &Value) -> Result<Own, String> {
        let bad = |m: String| format!("shift `{name}`: {m}");
        let Value::Object(o) = v else {
            return Err(bad(
                "it is an object: {\"time\": \"09:15\", \"zone\": \"Europe/Paris\"}".into(),
            ));
        };
        let mut own = Own::default();
        for (k, v) in o.iter().filter(|(_, v)| !v.is_null()) {
            let text = || {
                v.as_str()
                    .map(str::to_string)
                    .ok_or(bad(format!("`{k}` is a text")))
            };
            match k.as_str() {
                "time" => {
                    let t = text()?;
                    own.time = Some(minutes(&t).ok_or(bad(format!(
                        "`{t}` is not a time of day: write it as 09:15"
                    )))?);
                }
                "cron" => {
                    let list = match v {
                        Value::String(c) => vec![c.clone()],
                        Value::Array(a) if !a.is_empty() && a.len() <= MOST_CRONS => a
                            .iter()
                            .map(|c| c.as_str().map(str::to_string))
                            .collect::<Option<Vec<_>>>()
                            .ok_or(bad("`cron` is a cron, or a list of them".into()))?,
                        _ => {
                            return Err(bad(format!(
                                "`cron` is a cron, or a list of 1 to {MOST_CRONS}"
                            )))
                        }
                    };
                    for c in &list {
                        schedule::validate_when(&When::Cron(c.clone()), None).map_err(&bad)?;
                    }
                    own.cron = list;
                }
                "every" => {
                    let d = text()?;
                    schedule::validate_when(&When::Every(d.clone()), None).map_err(&bad)?;
                    // The program may say seconds; a tenant's own is a minute at least.
                    if schedule::duration(&d).is_ok_and(|ms| ms < 60_000) {
                        return Err(bad(format!("`every {d}`: a minute at least")));
                    }
                    own.every = Some(d);
                }
                "zone" => {
                    let z = text()?;
                    crate::zone::parse(&z).map_err(&bad)?;
                    own.zone = Some(z);
                }
                "quiet" => {
                    let time = |k: &str| {
                        v[k].as_str()
                            .and_then(minutes)
                            .ok_or(bad(format!("`quiet` has a `{k}`, written as 22:00")))
                    };
                    let zone = match &v["zone"] {
                        Value::Null => None,
                        z => {
                            let z = z.as_str().unwrap_or("");
                            crate::zone::parse(z).map_err(&bad)?;
                            Some(z.to_string())
                        }
                    };
                    let q = Quiet {
                        from: time("from")?,
                        to: time("to")?,
                        zone,
                    };
                    if q.from == q.to {
                        return Err(bad("`quiet` ends when it starts: leave it out for none".into()));
                    }
                    own.quiet = Some(q);
                }
                "off" => own.off = v.as_bool().ok_or(bad("`off` is true or false".into()))?,
                other => {
                    return Err(bad(format!(
                        "it has no `{other}`: it takes `time`, `cron`, `every`, `zone`, `quiet` and `off`"
                    )))
                }
            }
        }
        let said = [
            own.time.is_some(),
            !own.cron.is_empty(),
            own.every.is_some(),
        ];
        if said.iter().filter(|x| **x).count() > 1 {
            return Err(bad(
                "one of `time`, `cron` and `every`: `time` moves its day, the others take the place of its moments".into(),
            ));
        }
        Ok(own)
    }

    fn json(&self) -> Value {
        let mut o = Map::new();
        if let Some(t) = self.time {
            o.insert("time".into(), json!(clock(t)));
        }
        if !self.cron.is_empty() {
            o.insert("cron".into(), json!(self.cron));
        }
        if let Some(d) = &self.every {
            o.insert("every".into(), json!(d));
        }
        if let Some(z) = &self.zone {
            o.insert("zone".into(), json!(z));
        }
        if let Some(q) = &self.quiet {
            let mut v = json!({"from": clock(q.from), "to": clock(q.to)});
            if let Some(z) = &q.zone {
                v["zone"] = json!(z);
            }
            o.insert("quiet".into(), v);
        }
        if self.off {
            o.insert("off".into(), json!(true));
        }
        Value::Object(o)
    }
}

/// What one tenant set: its shifts, and the moments it skips, by the id of
/// the run each would have begun, with when.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shifts {
    pub own: BTreeMap<String, Own>,
    pub skipped: BTreeMap<String, i64>,
    /// The runs of a day begun before its hours were moved later that day,
    /// where the operator asked for the day's run again: how many times, and
    /// when it was asked.
    pub again: BTreeMap<String, (u32, i64)>,
}

impl Shifts {
    /// What the tenant's folder keeps: nothing when it set nothing. A file
    /// that cannot be read is an error, never the program's hours: a role the
    /// tenant put off would begin.
    pub fn load(folder: &Path) -> Result<Shifts, String> {
        let path = folder.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Shifts::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let v: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut s = Shifts {
            own: Shifts::read(&v)?,
            ..Default::default()
        };
        for (id, at) in v["skipped"].as_object().into_iter().flatten() {
            s.skipped.insert(id.clone(), at.as_i64().unwrap_or(0));
        }
        for (id, x) in v["again"].as_object().into_iter().flatten() {
            let times = x[0].as_u64().and_then(|n| u32::try_from(n).ok());
            s.again
                .insert(id.clone(), (times.unwrap_or(1), x[1].as_i64().unwrap_or(0)));
        }
        Ok(s)
    }

    /// The shifts of `{"shifts": {name: {...}}}`.
    pub fn read(body: &Value) -> Result<BTreeMap<String, Own>, String> {
        let Some(Value::Object(all)) = body.get("shifts") else {
            return Err(
                "the body is {\"shifts\": {\"<name>\": {\"time\": \"09:15\", \"zone\": \"Europe/Paris\"}}}"
                    .into(),
            );
        };
        all.iter()
            .map(|(name, v)| Ok((name.clone(), Own::read(name, v)?)))
            .collect()
    }

    /// Keeps it in the tenant's folder: written whole and flushed, then moved
    /// into place, so that what was answered as kept survives a power cut and
    /// a reader never sees half of it.
    pub fn keep(&mut self, folder: &Path, now: i64) -> Result<(), String> {
        self.skipped.retain(|_, at| *at > now - SKIP_KEPT_MS);
        self.again.retain(|_, (_, at)| *at > now - SKIP_KEPT_MS);
        let said = |e: std::io::Error| format!("shifts: cannot keep them: {e}");
        std::fs::create_dir_all(folder).map_err(said)?;
        let tmp = folder.join(format!("{FILE}.tmp"));
        let mut v = self.json();
        v["skipped"] = json!(self.skipped);
        v["again"] = json!(self.again);
        crate::private::write(&tmp, v.to_string()).map_err(said)?;
        std::fs::File::open(&tmp)
            .and_then(|f| f.sync_all())
            .map_err(said)?;
        std::fs::rename(&tmp, folder.join(FILE)).map_err(said)?;
        // The rename itself, where a folder can be flushed.
        if let Ok(d) = std::fs::File::open(folder) {
            let _ = d.sync_all();
        }
        Ok(())
    }

    /// The run a moment begins: its own, or the one after it where the day's
    /// is to begin again.
    pub fn run(&self, m: Moment) -> Moment {
        match self.again.get(&m.run) {
            Some((n, _)) => Moment {
                run: format!("{}-again{n}", m.run),
                ..m
            },
            None => m,
        }
    }

    /// Takes the hours `own`. For each shift moved by it, the shift's own run
    /// of the day that has begun (`begun`, by its id) and whose moment is now
    /// to come begins again there. Not what follows it in the shift, nor a
    /// shift that had no hours set before: nothing of it was moved.
    pub fn moved(
        &mut self,
        own: BTreeMap<String, Own>,
        file: &File,
        tenant: &str,
        now: i64,
        begun: impl Fn(&str) -> bool,
    ) {
        let before = std::mem::replace(&mut self.own, own);
        let hours_of = |o: &Own| (o.time, o.cron.clone(), o.every.clone(), o.zone.clone());
        let mut again = vec![];
        for w in &file.workflows {
            for (i, s) in w.body.schedules.iter().enumerate() {
                let Some(name) = s.shift.as_ref().filter(|_| s.at_shift) else {
                    continue;
                };
                let (Some(old), Some(new)) = (before.get(name), self.own.get(name)) else {
                    continue;
                };
                if hours_of(old) == hours_of(new) {
                    continue;
                }
                let coming = hours(file, w, i, s, self, tenant);
                for m in coming.following(now, now + 86_400_000, 100) {
                    let times = self.again.get(&m.run).map_or(0, |(n, _)| *n);
                    let key = m.run.clone();
                    if begun(&self.run(m).run) {
                        again.push((key, (times + 1, now)));
                    }
                }
            }
        }
        self.again.extend(again);
    }

    /// `{"shifts": {...}}`, as `PUT` takes it.
    pub fn json(&self) -> Value {
        let own: Map<String, Value> = self
            .own
            .iter()
            .map(|(n, o)| (n.clone(), o.json()))
            .collect();
        json!({ "shifts": own })
    }
}

/// One moment of a schedule for one tenant.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    /// When it comes, the tenant's share of the `spread` in it.
    pub at: i64,
    /// The id of the run it begins.
    pub run: String,
}

/// When one schedule begins for one tenant.
pub struct Hours<'a> {
    s: &'a Schedule,
    workflow: &'a str,
    index: usize,
    kind: Kind,
    /// The tenant's zone for it, or the program's.
    pub zone: Tz,
    /// Whether the tenant named that zone.
    pub own_zone: bool,
    spread: i64,
    /// `after`: by how much the tenant's first run is put off.
    share: i64,
    quiet: Option<Held>,
}

/// The hours a shift is quiet in, and the times of its day, so that what is
/// held back begins after them in the order it was written in.
struct Held {
    from: i64,
    to: i64,
    zone: Tz,
    /// The seconds of the day the shift's schedules come at, in its own zone.
    day: Vec<i64>,
}

impl Held {
    /// The quiet hours a moment falls in, from their start to their end.
    fn around(&self, at: i64) -> Option<(i64, i64)> {
        let local = Utc
            .timestamp_millis_opt(at)
            .single()?
            .with_timezone(&self.zone);
        let day = local.date_naive();
        [day - Duration::days(1), day].into_iter().find_map(|d| {
            let start = instant(d, self.from * 60, self.zone)?;
            let ends = d + Duration::days((self.to < self.from) as i64);
            let end = instant(ends, self.to * 60, self.zone)?;
            (start <= at && at < end).then_some((start, end))
        })
    }

    /// When the next quiet hours start.
    fn next(&self, at: i64) -> Option<i64> {
        let local = Utc
            .timestamp_millis_opt(at)
            .single()?
            .with_timezone(&self.zone);
        let day = local.date_naive();
        (0..3)
            .filter_map(|n| instant(day + Duration::days(n), self.from * 60, self.zone))
            .find(|t| *t > at)
    }

    /// Where a moment of the shift's day held back by the quiet hours comes:
    /// the first of the day at their end, the others after it as they were,
    /// or drawn closer where one that was not held back follows.
    fn after(&self, at: i64, (start, end): (i64, i64), zone: Tz) -> i64 {
        let Some(day) = Utc
            .timestamp_millis_opt(start)
            .single()
            .map(|t| t.with_timezone(&zone).date_naive() - Duration::days(1))
        else {
            return end;
        };
        let (mut first, mut room) = (at, i64::MAX);
        for n in 0..5 {
            for s in &self.day {
                let Some(t) = instant(day + Duration::days(n), *s, zone) else {
                    continue;
                };
                if start <= t && t < end {
                    first = first.min(t);
                } else if t >= end {
                    room = room.min(t);
                }
            }
        }
        let after = at - first;
        let whole = (end - first).max(1);
        let room = (room - end).max(0);
        // Whole seconds: a moment is one, and is compared as one.
        let after = if room >= whole {
            after
        } else {
            (after as i128 * room as i128 / whole as i128) as i64
        };
        end + after / 1000 * 1000
    }
}

enum Kind {
    Never,
    /// As written: a schedule in no shift.
    Written,
    /// On the grid of a duration.
    Every(i64),
    /// `step` after the last run ended, and each `step` from there as long as
    /// none begins. `first`: none was ever begun.
    After {
        base: i64,
        step: i64,
        first: bool,
    },
    /// Moments of days, in the tenant's zone.
    Days(Days),
}

struct Days {
    /// The moments, as the program writes them or as the tenant did.
    crons: Vec<Cron>,
    /// The zone the program wrote them in: what a moment is named by.
    written: Tz,
    /// Whether `crons` are the tenant's own, and the first time of day the
    /// program wrote for the shift.
    own: bool,
    base: Option<i64>,
    /// How a time of day the program wrote is moved.
    shift: Move,
    /// The days (0 is Sunday) the program's shift works and the tenant's does
    /// not: a moment on one is put off to the next that is not.
    off: [bool; 7],
}

/// From the shift's own time to the tenant's, in minutes, for the times of
/// day between the first and the last the program wrote in that shift.
#[derive(Clone, Copy)]
struct Move {
    from: i64,
    to: i64,
    first: i64,
    last: i64,
}

impl Move {
    /// The second of the day a written minute is moved to. The whole day of
    /// the shift moves by the same amount, so what follows a run still
    /// follows it; when that would push some of it past midnight, that side
    /// is drawn closer instead, in order, because a moment that changed day
    /// would be another weekday's.
    fn second(&self, t: i64) -> i64 {
        let Move {
            from,
            to,
            first,
            last,
        } = *self;
        let by = to - from;
        if t < from {
            if first + by >= 0 {
                (t + by) * 60
            } else {
                (t - first) * to * 60 / (from - first).max(1)
            }
        } else if last + by <= LAST_MINUTE {
            (t + by) * 60
        } else {
            to * 60 + (t - from) * (LAST_MINUTE - to) * 60 / (last - from).max(1)
        }
    }
}

/// The instant of a day and a second of it in a zone: a time the clocks skip
/// comes an hour later, one they repeat the first time.
fn instant(day: NaiveDate, second: i64, tz: Tz) -> Option<i64> {
    let local = day.and_hms_opt(0, 0, 0)? + Duration::seconds(second);
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t.timestamp_millis()),
        LocalResult::None => tz
            .from_local_datetime(&(local + Duration::hours(1)))
            .earliest()
            .map(|t| t.timestamp_millis()),
    }
}

/// The first and last times of day of a cron, in minutes.
fn ends(c: &Cron) -> Option<(i64, i64)> {
    let of = |h: Option<&u32>, m: Option<&u32>| Some(i64::from(*h?) * 60 + i64::from(*m?));
    Some((
        of(c.hours.first(), c.minutes.first())?,
        of(c.hours.last(), c.minutes.last())?,
    ))
}

/// The times of day of a cron, in minutes.
fn times(c: &Cron) -> Vec<i64> {
    c.hours
        .iter()
        .flat_map(|h| c.minutes.iter().map(|m| i64::from(*h) * 60 + i64::from(*m)))
        .collect()
}

fn works(crons: &[Cron]) -> [bool; 7] {
    let mut on = [false; 7];
    for c in crons {
        for (d, x) in on.iter_mut().enumerate() {
            *x |= c.any_weekday || c.weekdays.contains(&(d as u32));
        }
    }
    on
}

/// The moments of the `i`th schedule of `w` for a tenant that set `shifts`.
pub fn hours<'a>(
    file: &File,
    w: &'a Workflow,
    i: usize,
    s: &'a Schedule,
    shifts: &Shifts,
    tenant: &str,
) -> Hours<'a> {
    let written = s
        .zone
        .as_deref()
        .and_then(|z| z.parse::<Tz>().ok())
        .unwrap_or(Tz::UTC);
    let mut h = Hours {
        s,
        workflow: &w.name,
        index: i,
        kind: Kind::Written,
        zone: written,
        own_zone: false,
        spread: schedule::offset_ms(s, tenant),
        share: 0,
        quiet: None,
    };
    if matches!(s.when, When::After(_)) {
        // Unknown until `from_last` says how the last run stands.
        h.kind = Kind::Never;
        h.share = std::mem::take(&mut h.spread);
    }
    let Some(decl) = s
        .shift
        .as_ref()
        .and_then(|n| file.shifts.iter().find(|d| &d.name == n))
    else {
        return h;
    };
    let none = Own::default();
    let own = shifts.own.get(&decl.name).unwrap_or(&none);
    if let Some(z) = own.zone.as_deref().and_then(|z| z.parse::<Tz>().ok()) {
        h.zone = z;
        h.own_zone = true;
    }
    let (kind, day) = match kind(file, decl, own, s, written) {
        Some(found) if !own.off => found,
        _ => (Kind::Never, vec![]),
    };
    h.kind = kind;
    h.quiet = own.quiet.as_ref().map(|q| Held {
        from: q.from,
        to: q.to,
        zone: q
            .zone
            .as_deref()
            .and_then(|z| z.parse::<Tz>().ok())
            .unwrap_or(h.zone),
        day,
    });
    if let Kind::Every(step) = &h.kind {
        // A tenant may ask for an interval shorter than the spread.
        h.spread %= step;
    }
    h
}

fn kind(
    file: &File,
    decl: &ShiftDecl,
    own: &Own,
    s: &Schedule,
    written: Tz,
) -> Option<(Kind, Vec<i64>)> {
    let own_crons: Vec<Cron> = own
        .cron
        .iter()
        .filter_map(|c| schedule::cron(c).ok())
        .collect();
    let shift_cron = match &decl.when {
        When::Cron(c) => Some(schedule::cron(c).ok()?),
        _ => None,
    };
    let base = shift_cron.as_ref().and_then(ends).map(|(first, _)| first);
    let to = own.time.or_else(|| {
        own_crons
            .iter()
            .filter_map(ends)
            .map(|(first, _)| first)
            .min()
    });
    // The whole day of the shift, as the program writes it.
    let (mut first, mut last) = (LAST_MINUTE, 0);
    for x in file
        .workflows
        .iter()
        .flat_map(|w| &w.body.schedules)
        .filter(|x| x.shift.as_ref() == Some(&decl.name))
    {
        if let When::Cron(c) = &x.when {
            let (a, b) = ends(&schedule::cron(c).ok()?)?;
            (first, last) = (first.min(a), last.max(b));
        }
    }
    let shift = match (base, to) {
        (Some(from), Some(to)) => Move {
            from,
            to,
            first: first.min(from),
            last: last.max(from),
        },
        _ => Move {
            from: 0,
            to: 0,
            first: 0,
            last: 0,
        },
    };
    // The times of day of the whole shift, where the tenant has them.
    let mut day: Vec<i64> = vec![];
    for x in file
        .workflows
        .iter()
        .flat_map(|w| &w.body.schedules)
        .filter(|x| x.shift.as_ref() == Some(&decl.name))
    {
        if x.at_shift && own.every.is_some() {
            continue;
        }
        if x.at_shift && !own_crons.is_empty() {
            day.extend(own_crons.iter().flat_map(times).map(|t| t * 60));
        } else if let When::Cron(c) = &x.when {
            let c = schedule::cron(c).ok()?;
            day.extend(times(&c).into_iter().map(|t| shift.second(t)));
        }
    }
    day.sort_unstable();
    day.dedup();
    if s.at_shift {
        if let Some(d) = &own.every {
            return Some((Kind::Every(schedule::duration(d).ok()?), vec![]));
        }
    }
    let mut off = [false; 7];
    if !own_crons.is_empty() {
        let theirs = works(&own_crons);
        let ours = shift_cron
            .as_ref()
            .map_or([true; 7], |c| works(std::slice::from_ref(c)));
        for d in 0..7 {
            off[d] = ours[d] && !theirs[d];
        }
    }
    if s.at_shift && !own_crons.is_empty() {
        return Some((
            Kind::Days(Days {
                crons: own_crons,
                written,
                own: true,
                base,
                shift,
                off: [false; 7],
            }),
            day,
        ));
    }
    Some(match &s.when {
        // An interval held back goes on at the end of the quiet hours.
        When::Every(d) => (Kind::Every(schedule::duration(d).ok()?), vec![]),
        When::Cron(c) => (
            Kind::Days(Days {
                crons: vec![schedule::cron(c).ok()?],
                written,
                own: false,
                base,
                shift,
                off,
            }),
            day,
        ),
        When::At(_) | When::Start | When::After(_) => return None,
    })
}

impl Hours<'_> {
    /// `after 10m`: its moments are a run's. The run that is going, if one is:
    /// there is no moment until it has ended. `since`: from when the first run
    /// is due, where none was ever begun.
    pub fn from_last(&mut self, last: schedule::Last, since: i64) -> Option<String> {
        let When::After(d) = &self.s.when else {
            return None;
        };
        let step = schedule::duration(d).unwrap_or(i64::MAX / 4);
        let (base, first) = match last {
            schedule::Last::Going(id) => {
                self.kind = Kind::Never;
                return Some(id);
            }
            schedule::Last::Ended(at) => (at, false),
            schedule::Last::Never => (since + self.share - step, true),
        };
        self.kind = Kind::After { base, step, first };
        None
    }

    /// The moments after `after` and before `until`, in order, `most` at most.
    pub fn following(&self, after: i64, until: i64, most: usize) -> Vec<Moment> {
        match &self.quiet {
            None => self.written(after, until, most, self.spread),
            Some(q) => self.held(q, after, until, most),
        }
    }

    /// The same, those that fall in the quiet hours held back to their end:
    /// one of each schedule for the hours, however many fell in them.
    fn held(&self, q: &Held, after: i64, until: i64, most: usize) -> Vec<Moment> {
        /// How many written moments are looked at a time.
        const SOME: usize = 64;
        let mut out: Vec<Moment> = vec![];
        // Quiet hours last a day at most.
        let mut from = after - self.spread - 2 * 86_400_000;
        // The end of the last quiet hours one was held back by, and the last
        // moment, not kept until the one after it is known: its place, whether
        // it was held back, and the run.
        let mut done = None;
        let mut last: Option<(i64, bool, String)> = None;
        let mut keep = |(base, held, run): (i64, bool, String)| {
            // Its share of the spread takes it neither past its day nor into
            // the next quiet hours.
            let mut share = self.spread;
            if !held {
                if let Some(t) = q.next(base) {
                    share = share.min((t - base - 1000).max(0));
                }
                if let Some(t) = Utc.timestamp_millis_opt(base).single() {
                    let day = t.with_timezone(&self.zone).date_naive();
                    if let Some(end) = instant(day, LAST_SECOND, self.zone) {
                        share = share.min((end - base).max(0));
                    }
                }
            }
            let at = base + share;
            if at > after && at < until {
                out.push(Moment { at, run });
            }
            at < until && out.len() < most
        };
        'all: loop {
            let some = self.written(from, until, SOME, 0);
            let whole = some.len() < SOME;
            for m in some {
                from = m.at;
                let (base, held) = match q.around(m.at) {
                    None => (m.at, false),
                    Some(w) if done == Some(w.1) => continue,
                    Some(w) => {
                        done = Some(w.1);
                        (q.after(m.at, w, self.zone), true)
                    }
                };
                match &last {
                    // Held back to the very moment of the next one: that one.
                    Some((b, true, _)) if *b == base => {}
                    Some((b, false, _)) if *b == base => continue,
                    _ => {
                        if let Some(l) = last.take() {
                            if !keep(l) {
                                break 'all;
                            }
                        }
                    }
                }
                last = Some((base, held, m.run));
            }
            if whole {
                if let Some(l) = last.take() {
                    keep(l);
                }
                break;
            }
        }
        out
    }

    /// The moments as they are written for the tenant, each put off by
    /// `spread`.
    fn written(&self, after: i64, until: i64, most: usize, spread: i64) -> Vec<Moment> {
        let mut out = vec![];
        if most == 0 {
            return out;
        }
        match &self.kind {
            Kind::Never => {}
            Kind::Written => {
                let mut at = after - spread;
                while let Some(t) = schedule::next_after(self.s, at) {
                    if t + spread >= until || out.len() >= most {
                        break;
                    }
                    out.push(Moment {
                        at: t + spread,
                        run: self.name(t),
                    });
                    at = t;
                }
            }
            Kind::After { base, step, first } => {
                let mut n = ((after - base).div_euclid(*step) + 1).max(1);
                while base + n * step < until && out.len() < most {
                    let at = base + n * step;
                    // The first has one name, whichever server begins it.
                    let run = self.name(if *first { 0 } else { at });
                    out.push(Moment { at, run });
                    n += 1;
                }
            }
            Kind::Every(step) => {
                let mut t = (after - spread).div_euclid(*step) * step + step;
                while t + spread < until && out.len() < most {
                    out.push(Moment {
                        at: t + spread,
                        run: self.name(t),
                    });
                    t += step;
                }
            }
            Kind::Days(d) => self.days(d, (after, until, most), spread, &mut out),
        }
        out
    }

    pub fn next(&self, after: i64) -> Option<Moment> {
        self.following(after, i64::MAX, 1).into_iter().next()
    }

    fn name(&self, at: i64) -> String {
        schedule::moment_id(self.s, self.workflow, self.index, at)
    }

    fn days(
        &self,
        d: &Days,
        (after, until, most): (i64, i64, usize),
        spread: i64,
        out: &mut Vec<Moment>,
    ) {
        let Some(start) = Utc.timestamp_millis_opt(after).single() else {
            return;
        };
        // From before the days a moment can have been put off over.
        let mut day = start.with_timezone(&self.zone).date_naive() - Duration::days(8);
        // The moments of days not all looked at yet, by where they land: two
        // that land on the same one are one.
        let mut landed: BTreeMap<(NaiveDate, i64), (bool, String)> = BTreeMap::new();
        // Five years covers a 29 February.
        for _ in 0..(366 * 5 + 8) {
            let mut lands = day;
            for _ in 0..7 {
                if d.off[lands.weekday().num_days_from_sunday() as usize] {
                    lands += Duration::days(1);
                }
            }
            for (second, run) in self.on(d, day) {
                let put_off = lands != day;
                match landed.get(&(lands, second)) {
                    // The day's own moment names the run, not the one put
                    // off to it.
                    Some((true, _)) if !put_off => {}
                    Some(_) => continue,
                    None => {}
                }
                landed.insert((lands, second), (put_off, run));
            }
            // A later day lands no earlier than itself.
            while let Some(e) = landed.first_entry() {
                let (on, second) = *e.key();
                if on > day {
                    break;
                }
                let (_, run) = e.remove();
                // A share of the spread never takes a moment past its day.
                let share = spread.min((LAST_SECOND - second).max(0) * 1000);
                let Some(at) = instant(on, second, self.zone).map(|t| t + share) else {
                    continue;
                };
                if at >= until {
                    return;
                }
                if at > after {
                    out.push(Moment { at, run });
                    if out.len() >= most {
                        return;
                    }
                }
            }
            day += Duration::days(1);
        }
    }

    /// The moments written for a day: the second of the day each comes at,
    /// and the id of its run.
    fn on(&self, d: &Days, day: NaiveDate) -> Vec<(i64, String)> {
        let mut times: Vec<i64> = d
            .crons
            .iter()
            .filter(|c| c.day(day))
            .flat_map(|c| {
                c.hours
                    .iter()
                    .flat_map(|h| c.minutes.iter().map(|m| i64::from(*h) * 60 + i64::from(*m)))
            })
            .collect();
        times.sort_unstable();
        times.dedup();
        let named = |minute: i64| {
            instant(day, minute * 60, d.written)
                .map(|t| self.name(t))
                .unwrap_or_default()
        };
        times
            .into_iter()
            .enumerate()
            .map(|(k, t)| {
                if d.own {
                    // The first of the tenant's own day is the program's run
                    // of that day; the others are more of them.
                    let id = match (k, d.base) {
                        (0, base) => named(base.unwrap_or(t)),
                        (k, _) => format!("{}-{}", named(t), k + 1),
                    };
                    (t * 60, id)
                } else {
                    (d.shift.second(t), named(t))
                }
            })
            .collect()
    }

    /// A moment as people read it, in the zone it is kept in.
    pub fn show(&self, at: i64) -> String {
        match Utc.timestamp_millis_opt(at).single() {
            Some(t) => {
                let shape = match schedule::fine(self.s) {
                    true => "%Y-%m-%d %H:%M:%S %Z",
                    false => "%Y-%m-%d %H:%M %Z",
                };
                t.with_timezone(&self.zone).format(shape).to_string()
            }
            None => at.to_string(),
        }
    }
}
