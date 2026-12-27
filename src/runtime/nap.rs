//! `wait n * 30s` and `wait until day`: how long a wait is, worked out as it
//! begins. The moment it ends goes on record with it, so a run played again
//! asks nothing twice.

use super::*;
use crate::ast::{Lasts, Wait, Within};
use crate::quiet::Limits;

/// The longest a run waits.
const MOST_MS: u64 = crate::ast::PARKED_MS as u64;

/// How long past the time of the steps it is one of a call is given up: the
/// others are told to stop first.
pub(super) const PAST_MS: u64 = 200;

/// A value worked out for a setting that does not take it: `within`, `parallel`,
/// `wait until`. It is told apart by the code of an expression.
pub(super) fn not_taken(why: String) -> Stop {
    Stop::Failed(crate::failure::coded(crate::failure::EXPRESSION, why))
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// How long `w` is from now, in milliseconds, and how the record says it.
    pub(super) fn nap(&mut self, w: &Wait) -> R<(u64, String)> {
        self.lasts(
            &w.how,
            &w.time,
            "wait",
            MOST_MS,
            "a wait takes up to 10 years (3650d)",
        )
    }

    /// How long a signal is waited for, worked out once: a run played again
    /// waits until the moment it wrote down.
    pub(super) fn heard_for(&mut self, w: &WaitSignal, a: &str) -> R<(u64, String)> {
        if self.journal.recorded(a, "signal.waiting", 0).is_some() {
            return Ok((0, w.timeout.clone()));
        }
        let takes = "a signal is waited for up to 10 years (3650d)";
        self.lasts(&w.long, &w.timeout, "timeout", MOST_MS, takes)
    }

    /// How long a `listen` goes on, or may be quiet.
    pub(super) fn heard_within(&mut self, how: &Lasts, time: &str, word: &str) -> R<u64> {
        let takes = "a signal is waited for up to 10 years (3650d)";
        Ok(self.lasts(how, time, word, MOST_MS, takes)?.0)
    }

    /// `within: 2m`, `quiet: 20s`: how long an attempt or a try may take, and
    /// may say nothing, worked out as it begins.
    pub(super) fn limits_of(&mut self, w: Option<&Within>, q: Option<&Within>) -> R<Limits> {
        let mut all = Limits {
            within: self.limit_of("within:", w)?,
            quiet: self.limit_of("quiet:", q)?,
            of: None,
        };
        // The steps it is one of have a time together: what is left of it,
        // and a moment more, for it to be the time that is over first.
        if let Some((until, long)) = self.until {
            let left = until.saturating_sub(self.clock()) + PAST_MS;
            if all.within.is_none_or(|own| left < own) {
                (all.within, all.of) = (Some(left), Some(long));
            }
        }
        Ok(all)
    }

    /// `try within 10m { ... }`: until when, and how long that is. Written
    /// down by its `wait`: a run picked up again has what is left.
    pub(super) fn held_until(&mut self, w: &'a Wait, addr: &str, idx: &str) -> R<(u64, u64)> {
        let a = format!("{addr}.{}{idx}", w.num);
        let begun = self.journal.recorded(&a, "wait.started", 0);
        if let Some(e) = begun {
            let until = e["data"]["until"].as_u64().unwrap_or(0);
            let long = until.saturating_sub(e["ts"].as_u64().unwrap_or(0));
            return Ok((until, long));
        }
        let (long, said) = self.nap(w)?;
        if long < 10 {
            return Err(not_taken(format!(
                "`within {}` comes to {said}, and steps are given 10ms or more",
                w.time
            )));
        }
        Ok((self.clock() + long, long))
    }

    /// How long a `hold` waits for its locks, and in words.
    pub(super) fn patience(&mut self, h: &crate::ast::Hold) -> R<(u64, String)> {
        let usual = Within {
            time: crate::lock::PATIENCE.to_string(),
            how: Lasts::Fixed,
        };
        let w = h.within.as_ref().unwrap_or(&usual);
        let takes = "a lock is waited for up to 10 years (3650d)";
        self.lasts(&w.how, &w.time, "within", MOST_MS, takes)
    }

    pub(super) fn limit_of(&mut self, word: &str, w: Option<&Within>) -> R<Option<u64>> {
        let Some(w) = w else { return Ok(None) };
        let takes = "a limit is of 10ms to 1 day";
        let (ms, said) = self.lasts(&w.how, &w.time, word, 86_400_000, takes)?;
        if ms < 10 {
            return Err(not_taken(format!(
                "`{word} {}` comes to {said}, and {takes}",
                w.time
            )));
        }
        Ok(Some(ms))
    }

    pub(super) fn lasts(
        &mut self,
        how: &Lasts,
        time: &str,
        word: &str,
        most: u64,
        takes: &str,
    ) -> R<(u64, String)> {
        let (ms, said) = match how {
            Lasts::Fixed => (expr::fine_ms(time).unwrap_or(0) as u64, time.to_string()),
            Lasts::Times(e, unit) => {
                let times = self.ev(e)?;
                let ms = crate::number::times(&times, unit)
                    .map_err(|why| not_taken(format!("`{word} {time}`: {why}")))?;
                let said = match times.as_f64() {
                    Some(n) if n < 0.0 => format!("less than no time ({times} times {unit})"),
                    _ => spelled(ms),
                };
                (ms, said)
            }
            Lasts::Until(e) => {
                let day = self.ev(e)?;
                let text = day.as_str().unwrap_or("");
                let at = crate::keep::moment(text, self.zone_of_day().as_deref()).ok_or_else(|| {
                    not_taken(format!(
                        "`{word} {time}` wants a date (2027-01-04) or a moment (2027-01-04T09:00:00Z), and got {text:?}"
                    ))
                })?;
                (at.saturating_sub(self.clock()), format!("until {text}"))
            }
        };
        if ms > most {
            return Err(not_taken(format!(
                "`{word} {time}` comes to {}, and {takes}",
                spelled(ms)
            )));
        }
        Ok((ms, said))
    }
}

/// `90s`, `1h30m`, `2d`, `250ms`: a time worked out, as a person says it.
pub(crate) fn spelled(ms: u64) -> String {
    if ms == 0 {
        return "0s".into();
    }
    let mut left = ms;
    let mut out = String::new();
    for (unit, name) in [
        (86_400_000, "d"),
        (3_600_000, "h"),
        (60_000, "m"),
        (1_000, "s"),
        (1, "ms"),
    ] {
        if left >= unit {
            out.push_str(&format!("{}{name}", left / unit));
            left %= unit;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_is_said_in_its_units() {
        for (ms, said) in [
            (0, "0s"),
            (250, "250ms"),
            (90_000, "1m30s"),
            (5_400_000, "1h30m"),
            (172_800_000, "2d"),
        ] {
            assert_eq!(super::spelled(ms), said);
        }
    }
}
