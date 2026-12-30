//! A pass: a key to one run, for a few minutes, to look at it and nothing
//! else. The holder of an endpoint's key asks for one (`POST
//! /desk/runs/{id}/pass`), or the program makes one (`call pass(run: id, at:
//! "/desk")`), and gives it to a browser, which then follows the run without
//! having the key: `GET /desk/runs/{id}/events?pass=...`.
//!
//! It is signed with the secret of the server's runs folder, so that every
//! server that shares the folder takes it, and nothing of it is kept.

use base64::Engine;
use ring::hmac;
use std::sync::OnceLock;

const BEGINS: &str = "leash-pass";
/// How long one is good for, if nobody says, and the longest.
pub const MINUTES: i64 = 10;
pub const MOST: i64 = 24 * 60;

/// The runs folder of the server this process is.
static RUNS: OnceLock<String> = OnceLock::new();

pub fn a_server(runs: &str) {
    let _ = RUNS.set(runs.to_string());
}

fn signed(secret: &[u8], at: &str, run: &str, until: u64) -> String {
    let k = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let over = serde_json::json!(["leash pass", at, run, until]).to_string();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hmac::sign(&k, over.as_bytes()))
}

/// Whether a token is a pass, good or not.
pub fn is(token: &str) -> bool {
    token.starts_with(BEGINS)
}

fn minutes(said: Option<i64>) -> Result<i64, String> {
    let n = said.unwrap_or(MINUTES);
    match (1..=MOST).contains(&n) {
        true => Ok(n),
        false => Err(format!("a pass is good for 1 to {MOST} minutes, not {n}")),
    }
}

/// A pass to a run of the endpoint at `at`, and the moment it ends (ms).
pub fn make(
    secret: &[u8],
    at: &str,
    run: &str,
    said: Option<i64>,
    now: u64,
) -> Result<(String, u64), String> {
    let secs = now / 1000 + minutes(said)? as u64 * 60;
    let pass = format!("{BEGINS}.{secs}.{}", signed(secret, at, run, secs));
    Ok((pass, secs * 1000))
}

/// Whether it opens this run of the endpoint at `at`, now.
pub fn opens(secret: &[u8], pass: &str, at: &str, run: &str, now: u64) -> bool {
    let mut parts = pass.splitn(3, '.');
    let (name, until, mac) = (parts.next(), parts.next(), parts.next());
    let (Some(BEGINS), Some(until), Some(mac)) = (name, until, mac) else {
        return false;
    };
    let Ok(secs) = until.parse::<u64>() else {
        return false;
    };
    let good = crate::endpoint::same_token(mac, &signed(secret, at, run, secs));
    good && now / 1000 < secs
}

/// `call pass(run: id, at: "/desk", minutes: 5)`, a step of the program. In a
/// test (not `really`) it is one that opens nothing.
pub fn call(run: &str, at: &str, said: Option<i64>, really: bool) -> Result<String, String> {
    if !at.starts_with('/') {
        return Err(format!(
            "`at` is the path of the `expose` the run is looked at: \"/desk\", not {at:?}"
        ));
    }
    if run.is_empty() {
        return Err("`run` is the id of a run, as `spawn` gives it".into());
    }
    minutes(said)?;
    if !really {
        return Ok(format!("{BEGINS}.test"));
    }
    let runs = RUNS.get().ok_or(
        "only a server lets somebody in: a pass is made in a run that `leash serve` plays",
    )?;
    let secret = crate::serve::kept_secret(runs)?;
    make(&secret, at, run, said, crate::inbox::now_ms()).map(|(p, _)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_opens_one_run_at_one_address_until_its_time() {
        let (p, until) = make(b"s", "/desk", "e1-2", Some(5), 1_000_000).unwrap();
        assert_eq!(until, 1_300_000);
        assert!(is(&p) && opens(b"s", &p, "/desk", "e1-2", 1_299_000));
        assert!(!opens(b"s", &p, "/desk", "e1-2", 1_300_000));
        assert!(!opens(b"s", &p, "/desk", "e1-3", 1_000_000));
        assert!(!opens(b"s", &p, "/other", "e1-2", 1_000_000));
        assert!(!opens(b"t", &p, "/desk", "e1-2", 1_000_000));
        let longer = p.replacen("1300", "9300", 1);
        assert!(!opens(b"s", &longer, "/desk", "e1-2", 1_000_000));
        assert!(make(b"s", "/desk", "x", Some(0), 0).is_err());
        assert!(make(b"s", "/desk", "x", Some(MOST + 1), 0).is_err());
    }
}
