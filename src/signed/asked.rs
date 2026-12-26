//! Tokens that their place is asked about (`introspect:` of an endpoint or a
//! route, SPEC §7, *Callers who signed in*; RFC 7662).
//!
//! A token need not say anything itself (an opaque one), and one that does
//! goes on saying it after it was taken back. A door may have the place that
//! gave it asked, with the name and the secret it gave this program: whether
//! it is good now, whose it is, and for whom. What is answered is kept for a
//! moment, so that a caller's next request does not wait for it again.

use super::{describes, No, Person, FRESH};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How a door asks: as whom, where if the place does not say it, and how long
/// what was answered holds.
pub struct Asking {
    pub client: String,
    pub secret: String,
    pub at: Option<String>,
    pub keep: Duration,
}

/// What asks: an address, an `Authorization` header, a form.
pub type Ask<'a> = &'a dyn Fn(&str, Option<&str>, Option<&str>) -> super::Answer;

/// How many answers are held, and how many tokens are asked about at once:
/// anyone can send one.
const MOST: usize = 4096;
const AT_ONCE: usize = 32;
/// A place that does not answer is not asked again by the next caller.
const REST: Duration = Duration::from_secs(5);

/// Where a place is asked, and whether the secret goes in a header there,
/// where it says or it was found out.
#[derive(Clone)]
struct Place {
    /// As it writes its own name, which its people are held under.
    issuer: String,
    at: String,
    basic: Option<bool>,
}

#[derive(Default)]
struct Held {
    places: HashMap<String, (Place, Instant)>,
    /// When a place last did not answer, and why.
    away: HashMap<String, (String, Instant)>,
    said: HashMap<String, (Result<Person, String>, Instant)>,
}

fn held() -> std::sync::MutexGuard<'static, Held> {
    static ALL: OnceLock<Mutex<Held>> = OnceLock::new();
    (ALL.get_or_init(Default::default).lock()).unwrap_or_else(|e| e.into_inner())
}

/// Counts one that asks, while it does.
struct Turn;

impl Turn {
    fn take() -> Option<Turn> {
        let turn = Turn;
        (ASKING.fetch_add(1, Ordering::SeqCst) < AT_ONCE).then_some(turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        ASKING.fetch_sub(1, Ordering::SeqCst);
    }
}

static ASKING: AtomicUsize = AtomicUsize::new(0);

/// The bearer of `token`, as the place they signed in at says it now.
pub fn person(
    issuer: &str,
    audience: &str,
    token: &str,
    how: &Asking,
    ask: Ask,
) -> Result<Person, No> {
    let no = |m: &str| No::Token(m.to_string());
    if token.is_empty() || token.len() > 16_384 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(no("it is not the token of a sign-in"));
    }
    // What a token says itself is not believed, but one that says that it is
    // of another place, or over, is not worth a question.
    if let Some(says) = super::says(token) {
        let same = |a: &str| a.trim_end_matches('/') == issuer.trim_end_matches('/');
        if says["iss"].as_str().is_some_and(|i| !same(i)) {
            return Err(no("it is from another sign-in than this takes"));
        }
        super::in_time(&says)?;
    }
    let whole = format!(
        "{issuer}\n{audience}\n{}\n{}\n{token}",
        how.client,
        how.at.as_deref().unwrap_or("")
    );
    let name = crate::seen::sha256(whole.as_bytes());
    if let Some((said, when)) = held().said.get(&name) {
        if when.elapsed() < how.keep {
            let who = said.clone().map_err(No::Token)?;
            super::in_time(&who.claims)?;
            return Ok(who);
        }
    }
    let place = format!("{issuer}\n{}", how.at.as_deref().unwrap_or(""));
    if let Some((why, when)) = held().away.get(&place) {
        if when.elapsed() < REST {
            return Err(No::Away(why.clone()));
        }
    }
    let Some(_turn) = Turn::take() else {
        return Err(No::Away("too many tokens are asked about at once".into()));
    };
    let said = match answered(issuer, &place, token, how, ask) {
        Ok(v) => v,
        Err(why) => {
            held().away.insert(place, (why.clone(), Instant::now()));
            return Err(No::Away(why));
        }
    };
    let (name_there, said) = said;
    let who = whose(&name_there, audience, said);
    let mut held = held();
    if held.said.len() >= MOST {
        let old = Duration::from_secs(600);
        held.said.retain(|_, (_, when)| when.elapsed() < old);
        if held.said.len() >= MOST {
            held.said.clear();
        }
    }
    if !how.keep.is_zero() {
        held.said.insert(name, (who.clone(), Instant::now()));
    }
    who.map_err(No::Token)
}

/// Whether a place can be asked, and where.
pub fn ready(issuer: &str, how: &Asking, ask: Ask) -> Result<(), String> {
    let place = format!("{issuer}\n{}", how.at.as_deref().unwrap_or(""));
    found(issuer, &place, how, ask).map(|_| ())
}

/// Who an answer is of: the token is good, from there, for this program.
fn whose(issuer: &str, audience: &str, said: Value) -> Result<Person, String> {
    if said["active"] != true {
        return Err("it is not good, or no longer: sign in again".into());
    }
    if let Some(from) = said["iss"].as_str() {
        if from.trim_end_matches('/') != issuer.trim_end_matches('/') {
            return Err("it is from another sign-in than this takes".into());
        }
    }
    // Some list nobody, and name the client it was given to.
    let nobody = match &said["aud"] {
        Value::Null => true,
        Value::Array(all) => all.is_empty(),
        _ => false,
    };
    let for_us = match &said["aud"] {
        _ if nobody => said["client_id"] == audience,
        Value::Array(all) => all.iter().any(|a| a == audience),
        one => one == audience,
    };
    if nobody && said["client_id"].is_null() {
        return Err("its place does not say for which program it is (`aud`)".into());
    }
    if !for_us {
        return Err("it is for another program than this one".into());
    }
    super::in_time(&said).map_err(|e| match e {
        No::Token(why) | No::Away(why) => why,
    })?;
    let subject = match said["sub"].as_str() {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => return Err("its place does not say who its bearer is (`sub`)".into()),
    };
    Ok(Person {
        issuer: issuer.to_string(),
        subject,
        claims: said,
        bearer: None,
    })
}

/// Where a place is asked: as the door says, or the place itself.
fn found(issuer: &str, name: &str, how: &Asking, ask: Ask) -> Result<Place, String> {
    let hide = crate::net::hide;
    let old = |most: Duration| {
        let held = held();
        let (p, read) = held.places.get(name)?;
        (read.elapsed() < most).then(|| p.clone())
    };
    if let Some(p) = old(FRESH) {
        return Ok(p);
    }
    let said = match (&how.at, describes(issuer, &|url| ask(url, None, None))) {
        (_, Ok(v)) => v,
        // It says nothing of itself, and the program knows where to ask.
        (Some(_), Err(_)) => Value::Null,
        (None, Err(why)) => return old(super::STALE).ok_or(why),
    };
    let at = match (&how.at, said["introspection_endpoint"].as_str()) {
        (Some(at), _) => at.clone(),
        (None, Some(at)) => at.to_string(),
        (None, None) => {
            return Err(format!(
                "{} does not say where it is asked about a token (`introspection_endpoint`): say it, `introspect: {{ … at: \"https://…\" }}`",
                hide(issuer)
            ))
        }
    };
    if !(at.starts_with("https://") || at.starts_with("http://") && crate::net::is_local(&at)) {
        return Err(format!(
            "where {} is asked about a token is not on https://",
            hide(issuer)
        ));
    }
    let ways = said["introspection_endpoint_auth_methods_supported"].as_array();
    let has = |way: &str| ways.is_some_and(|all| all.iter().any(|w| w == way));
    let basic = match (has("client_secret_basic"), has("client_secret_post")) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };
    let issuer = said["issuer"].as_str().unwrap_or(issuer).to_string();
    let p = Place { issuer, at, basic };
    held()
        .places
        .insert(name.to_string(), (p.clone(), Instant::now()));
    Ok(p)
}

/// The name of a place, and what it says of a token.
fn answered(
    issuer: &str,
    name: &str,
    token: &str,
    how: &Asking,
    ask: Ask,
) -> Result<(String, Value), String> {
    let place = found(issuer, name, how, ask)?;
    let mut last = 0;
    for basic in [true, false] {
        if place.basic.is_some_and(|b| b != basic) {
            continue;
        }
        let (header, form) = proved(how, token, basic);
        let (status, body) = ask(&place.at, header.as_deref(), Some(&form))?;
        // The secret is not taken this way: the other is tried once.
        if place.basic.is_none() && basic && (status == 400 || status == 401) {
            last = status;
            continue;
        }
        if status != 200 {
            last = status;
            break;
        }
        let said: Value = serde_json::from_str(&body)
            .map_err(|_| format!("{} did not answer in JSON", crate::net::hide(&place.at)))?;
        if !said["active"].is_boolean() {
            return Err(format!(
                "{} does not say whether a token is good (`active`)",
                crate::net::hide(&place.at)
            ));
        }
        if place.basic.is_none() {
            if let Some((p, _)) = held().places.get_mut(name) {
                p.basic = Some(basic);
            }
        }
        return Ok((place.issuer, said));
    }
    let at = crate::net::hide(&place.at);
    Err(match last {
        400 | 401 | 403 => {
            format!("HTTP {last} from POST {at}: it does not take the `client` and `secret` of `introspect`")
        }
        s => format!("HTTP {s} from POST {at}"),
    })
}

/// The question, and how who asks proves who it is.
fn proved(how: &Asking, token: &str, basic: bool) -> (Option<String>, String) {
    use base64::Engine as _;
    let mut form = vec![("token", token), ("token_type_hint", "access_token")];
    let coded =
        |s: &str| -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() };
    let header = basic.then(|| {
        let both = format!("{}:{}", coded(&how.client), coded(&how.secret));
        let both = base64::engine::general_purpose::STANDARD.encode(both);
        format!("Basic {both}")
    });
    if !basic {
        form.extend([
            ("client_id", how.client.as_str()),
            ("client_secret", how.secret.as_str()),
        ]);
    }
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(&form)
        .finish();
    (header, form)
}
