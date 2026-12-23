//! `wait n * 30s` and `wait until day`: how long a wait is, worked out as it
//! begins. The moment it ends goes on record with it, so a run played again
//! asks nothing twice.

use super::*;
use crate::ast::{Lasts, Wait};
use crate::number::Num;

/// The longest a run waits: 90 days.
const MOST_MS: u64 = 90 * 86_400_000;

impl<'a, 'h> Runtime<'a, 'h> {
    /// How long `w` is from now, in milliseconds, and how the record says it.
    pub(super) fn nap(&mut self, w: &Wait) -> R<(u64, String)> {
        let (ms, said) = match &w.how {
            Lasts::Fixed => (
                expr::duration_ms(&w.time).unwrap_or(0) as u64,
                w.time.clone(),
            ),
            Lasts::Times(e, unit) => {
                let one = expr::duration_ms(unit).unwrap_or(0);
                let times = self.ev(e)?;
                let ms = Num::read(&times)
                    .and_then(|n| n.times(&Num::read(&json!(one))?))
                    .map_err(|why| Stop::Failed(format!("`wait {}`: {why}", w.time)))?
                    .floor()
                    .clamp(0, i128::from(u64::MAX)) as u64;
                (ms, spelled(ms))
            }
            Lasts::Until(e) => {
                let day = self.ev(e)?;
                let text = day.as_str().unwrap_or("");
                let at = crate::keep::moment(text, self.zone_of_day().as_deref()).ok_or_else(|| {
                    Stop::Failed(format!(
                        "`wait {}` wants a date (2027-01-04) or a moment (2027-01-04T09:00:00Z), and got {text:?}",
                        w.time
                    ))
                })?;
                (at.saturating_sub(self.clock()), format!("until {text}"))
            }
        };
        if ms > MOST_MS {
            return Err(Stop::Failed(format!(
                "`wait {}` comes to {}, and a wait takes up to 90 days",
                w.time,
                spelled(ms)
            )));
        }
        Ok((ms, said))
    }
}

/// `90s`, `1h30m`, `2d`, `250ms`: a time worked out, as a person says it.
fn spelled(ms: u64) -> String {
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
