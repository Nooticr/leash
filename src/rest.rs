//! `rest: 10m after 5 failures`: an agent whose service failed so often in a
//! row, over all the runs of the program, is left alone for a while. A task
//! of its fails at once meanwhile, without a request, and goes on as its
//! `on fail` says. Then one task tries it again: what comes of that one ends
//! the rest, or begins another.
//!
//! What failed is the service: a model that does not answer, that refuses
//! the key or has no room. An answer that a check refuses is an answer.
//!
//! An `api` or a set of `tools` may say it too: its calls fail at once then.

use crate::failure::{FailKind, Failure};
use serde_json::{json, Map, Value};

/// The setting, as an agent has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Rest {
    /// How long, as written (`10m`).
    pub long: String,
    /// After how many failures in a row.
    pub after: u32,
}

impl Rest {
    pub fn ms(&self) -> u64 {
        crate::expr::duration_ms(&self.long).unwrap_or(0).max(0) as u64
    }
}

/// How the failure of a task begins whose agent was not asked.
pub const UNTIL: &str = "is left alone until ";

/// Whether this is one.
pub fn said(reason: &str) -> bool {
    let of = reason.strip_prefix('`').and_then(|r| r.split_once("` "));
    of.is_some_and(|(_, r)| r.starts_with(UNTIL))
}

/// Whether it says of the service that it does not work.
pub fn counts(f: &Failure) -> bool {
    f.tool.is_empty()
        && matches!(
            f.kind,
            FailKind::Transient | FailKind::Auth | FailKind::Quota | FailKind::Unavailable
        )
}

/// Whether a failed call says of the service that it does not work. A `403`
/// may be of the one thing asked for, and a `402` is its price.
pub fn down(f: &Failure) -> bool {
    f.unanswered() && !said(&f.reason) && !matches!(f.status, Some(402 | 403))
}

/// The name an `api` or a set of `tools` is kept under, beside the agents.
pub fn of_set(name: &str) -> String {
    format!("tools {name}")
}

/// The words for what is left alone, and why.
pub fn words(name: &str, until: u64, why: &Value) -> String {
    let until = chrono::DateTime::from_timestamp_millis(until as i64)
        .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_default();
    let why = why.as_str().unwrap_or("its service does not work");
    format!("`{name}` {UNTIL}{until}, and was not asked: {why}")
}

/// What a run does with what is kept of an agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Rop {
    /// How it stands: `{n, until, why}`.
    Look { agent: String },
    /// Its rest is over: `who` tries it, and nobody else until that ended
    /// (or so long after). Answers `{mine, until, why}`.
    Try {
        agent: String,
        who: String,
        rest: u64,
    },
    /// It failed. Answers `{n, until, began}`.
    Fell {
        agent: String,
        who: String,
        after: u32,
        rest: u64,
        why: String,
    },
    /// It answered.
    Well { agent: String },
}

impl Rop {
    pub fn changes(&self) -> bool {
        !matches!(self, Rop::Look { .. })
    }

    pub fn agent(&self) -> &str {
        match self {
            Rop::Look { agent }
            | Rop::Try { agent, .. }
            | Rop::Fell { agent, .. }
            | Rop::Well { agent } => agent,
        }
    }
}

pub fn apply(m: &mut Map<String, Value>, op: &Rop, now: u64) -> Result<Value, String> {
    if let Rop::Look { agent } = op {
        return Ok(m.get("rests").map_or(Value::Null, |r| r[agent].clone()));
    }
    let all = m.entry("rests").or_insert_with(|| json!({}));
    let all = all.as_object_mut().ok_or("what rests is not a record")?;
    let until = |v: &Value| v["until"].as_u64().unwrap_or(0);
    Ok(match op {
        Rop::Look { .. } => unreachable!("said above"),
        Rop::Well { agent } => {
            all.remove(agent);
            Value::Null
        }
        Rop::Try { agent, who, rest } => {
            let Some(it) = all.get_mut(agent) else {
                return Ok(json!({"mine": true}));
            };
            let tried = &it["tried"];
            let others = tried["who"] != who.as_str() && until(tried) > now;
            if until(it) <= now && !others {
                it["tried"] = json!({"who": who, "until": now + rest});
                return Ok(json!({"mine": true}));
            }
            json!({"mine": false, "until": until(it).max(until(&it["tried"])), "why": it["why"]})
        }
        Rop::Fell {
            agent,
            who,
            after,
            rest,
            why,
        } => {
            let it = all.entry(agent.clone()).or_insert_with(|| json!({}));
            let n = it["n"].as_u64().unwrap_or(0) + 1;
            it["n"] = json!(n);
            it["why"] = json!(why);
            let again = it["tried"]["who"] == who.as_str();
            // One that was under way when the rest began does not lengthen it.
            let began = until(it) <= now && (again || until(it) == 0 && n >= u64::from(*after));
            if began {
                it["until"] = json!(now + rest);
                it["tried"] = Value::Null;
                // The run that says so on its record, if it goes on.
                it["by"] = json!(who);
            }
            json!({"n": n, "until": until(it), "began": began})
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fell(m: &mut Map<String, Value>, who: &str, now: u64) -> bool {
        let op = Rop::Fell {
            agent: "w".into(),
            who: who.into(),
            after: 2,
            rest: 100,
            why: "503".into(),
        };
        apply(m, &op, now).unwrap()["began"] == true
    }

    fn tries(m: &mut Map<String, Value>, who: &str, now: u64) -> bool {
        let op = Rop::Try {
            agent: "w".into(),
            who: who.into(),
            rest: 100,
        };
        apply(m, &op, now).unwrap()["mine"] == true
    }

    #[test]
    fn it_rests_then_one_tries() {
        let mut m = Map::new();
        assert!(tries(&mut m, "a", 1));
        assert!(!fell(&mut m, "a", 10));
        assert!(fell(&mut m, "b", 20));
        // One that was under way.
        assert!(!fell(&mut m, "c", 30));
        assert!(!tries(&mut m, "a", 119));
        assert!(tries(&mut m, "a", 120));
        assert!(!tries(&mut m, "b", 121));
        // The same one again: its process was killed.
        assert!(tries(&mut m, "a", 122));
        assert!(fell(&mut m, "a", 130));
        assert!(!tries(&mut m, "b", 229));
        assert!(tries(&mut m, "b", 230));
        // Another that never came back holds it for one rest.
        assert!(!tries(&mut m, "a", 300));
        assert!(tries(&mut m, "a", 330));
        let well = Rop::Well { agent: "w".into() };
        apply(&mut m, &well, 331).unwrap();
        assert!(tries(&mut m, "b", 332) && !fell(&mut m, "b", 333));
    }
}
