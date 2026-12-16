//! The time zone a run reads its day in. `today` is the day the run began
//! there: the zone a tenant's profile names, else the program's `zone`, else
//! UTC. The zone is written on the run's first line, so a run played again
//! reads the same day whatever the program or the profile say by then.

use chrono::TimeZone;
use chrono_tz::{Tz, TZ_VARIANTS};
use serde_json::Value;

use crate::ast::{File, Type};

/// The field of a tenant's profile that names its time zone.
pub const FIELD: &str = "zone";

/// A time zone of the IANA database, by its name, or why it is not one.
pub fn parse(name: &str) -> Result<Tz, String> {
    name.parse::<Tz>().map_err(|_| unknown(name))
}

/// Why `name` is not a time zone, with the one it most likely meant.
fn unknown(name: &str) -> String {
    let lower = name.to_lowercase();
    // The right name in other letters, or a city given without its region.
    let meant = TZ_VARIANTS
        .iter()
        .map(|t| t.name())
        .find(|n| {
            n.to_lowercase() == lower
                || n.rsplit('/')
                    .next()
                    .is_some_and(|city| city.to_lowercase() == lower.replace(' ', "_"))
        })
        .map(|n| format!(" (did you mean `{n}`?)"))
        .unwrap_or_else(|| crate::check::near(name, TZ_VARIANTS.iter().map(|t| t.name())));
    format!(
        "`{name}` is not a time zone of the IANA database{meant}: write it as `Europe/Paris`, `America/New_York`, `UTC`"
    )
}

/// The day, `YYYY-MM-DD`, it is at `ms` (milliseconds since 1970) in `zone`,
/// UTC when there is none or it is not a zone.
pub fn day_at(ms: i64, zone: Option<&str>) -> Option<String> {
    let tz = zone.and_then(|z| z.parse::<Tz>().ok()).unwrap_or(Tz::UTC);
    let t = tz.timestamp_millis_opt(ms).single()?;
    Some(t.format("%Y-%m-%d").to_string())
}

/// Whether the tenants' profile declares a time zone: a field `zone` of
/// text.
pub fn in_profile(file: &File) -> bool {
    file.tenant.as_ref().is_some_and(|d| {
        d.fields
            .iter()
            .any(|f| f.name == FIELD && matches!(f.ty.solid(), Type::Text))
    })
}

/// The zone a tenant's profile names, if the profile has one and it is not
/// empty.
pub fn of_profile(file: &File, profile: &Value) -> Option<String> {
    if !in_profile(file) {
        return None;
    }
    profile[FIELD]
        .as_str()
        .map(str::trim)
        .filter(|z| !z.is_empty())
        .map(str::to_string)
}

/// The zone a run that begins now reads its day in: its tenant's, else the
/// program's, else none (UTC).
pub fn of_run(file: &File, profile: &Value) -> Option<String> {
    of_profile(file, profile).or_else(|| file.zone.as_ref().map(|(z, _)| z.clone()))
}

/// The zone a run's first line says it reads its day in: none for a run
/// recorded before runs had one, or that began in UTC.
pub fn recorded(first: &Value) -> Option<String> {
    first["data"]["zone"].as_str().map(str::to_string)
}
