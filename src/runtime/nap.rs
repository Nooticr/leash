//! `wait n * 30s` and `wait until day`: how long a wait is, worked out as it
//! begins. The moment it ends goes on record with it, so a run played again
//! asks nothing twice.

use super::*;
use crate::ast::{Lasts, Wait, Within};
use crate::number::Num;
use crate::quiet::Limits;

/// The longest a run waits.
const MOST_MS: u64 = crate::ast::PARKED_MS as u64;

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

    /// `within: 2m`, `quiet: 20s`: how long an attempt or a try may take, and
    /// may say nothing, worked out as it begins.
    pub(super) fn limits_of(&mut self, w: Option<&Within>, q: Option<&Within>) -> R<Limits> {
        Ok(Limits {
            within: self.limit_of("within:", w)?,
            quiet: self.limit_of("quiet:", q)?,
        })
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

    fn limit_of(&mut self, word: &str, w: Option<&Within>) -> R<Option<u64>> {
        let Some(w) = w else { return Ok(None) };
        let takes = "a limit is of 1 second to 1 day";
        let (ms, said) = self.lasts(&w.how, &w.time, word, 86_400_000, takes)?;
        if ms < 1000 {
            return Err(Stop::Failed(format!(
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
                let one = expr::fine_ms(unit).unwrap_or(0);
                let times = self.ev(e)?;
                let ms = Num::read(&times)
                    .and_then(|n| n.times(&Num::read(&json!(one))?))
                    .map_err(|why| Stop::Failed(format!("`{word} {time}`: {why}")))?
                    .floor()
                    .clamp(0, i128::from(u64::MAX)) as u64;
                (ms, spelled(ms))
            }
            Lasts::Until(e) => {
                let day = self.ev(e)?;
                let text = day.as_str().unwrap_or("");
                let at = crate::keep::moment(text, self.zone_of_day().as_deref()).ok_or_else(|| {
                    Stop::Failed(format!(
                        "`{word} {time}` wants a date (2027-01-04) or a moment (2027-01-04T09:00:00Z), and got {text:?}"
                    ))
                })?;
                (at.saturating_sub(self.clock()), format!("until {text}"))
            }
        };
        if ms > most {
            return Err(Stop::Failed(format!(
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
