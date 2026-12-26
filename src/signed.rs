//! Who a caller is, by what they signed in with (`signed_in:` of an endpoint
//! or a route, SPEC §7, *Callers who signed in*).
//!
//! An application's people sign in somewhere (Auth0, Entra, Keycloak, Clerk,
//! Google, one's own), and their application sends what they were given, a
//! token signed by that place (a JWT, RFC 7519; RFC 9068 where it is an
//! access token). It is held here to the program's words: signed with a key
//! that place publishes, by that place, for this program, and not run out.
//! What it says of its bearer is then known, and not only claimed.
//!
//! The keys are read at the address that place publishes them at, kept for a
//! while, and read again when a token names one that is not among them.

pub mod asked;

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use ring::signature as rs;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Someone who signed in: where, who they are there, and all it says of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Person {
    pub issuer: String,
    /// `sub`: their name at that place, which it gives to nobody else.
    pub subject: String,
    pub claims: Value,
    /// The token they came with, where they came with one.
    pub bearer: Option<Bearer>,
}

/// A token, which is not written out with the rest.
#[derive(Clone, PartialEq)]
pub struct Bearer(pub String);

impl std::fmt::Debug for Bearer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

/// Why a token opens nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum No {
    /// It is not one, not for here, or no longer: to sign in again helps.
    Token(String),
    /// Whether it is one cannot be known: its place does not answer.
    Away(String),
}

/// What an address answered: its status and its body.
pub type Answer = Result<(u16, String), String>;

/// A machine's clock is a little off, and so is the other's.
const LEEWAY: f64 = 60.0;
/// How long keys are used before they are read again, and how long they are
/// used where they cannot be.
const FRESH: Duration = Duration::from_secs(600);
const STALE: Duration = Duration::from_secs(3600);
/// A token that names a key nobody has makes the keys be read again no more
/// often than this: anyone can write such a token.
const AGAIN: Duration = Duration::from_secs(20);

struct Keys {
    /// As the place writes its own name: what its tokens say they are from.
    issuer: String,
    all: Vec<Value>,
    read: Instant,
}

#[derive(Default)]
struct Place {
    keys: Option<Arc<Keys>>,
    /// When they were last asked for, answered or not.
    asked: Option<Instant>,
}

/// The keys held, by place. Each has a lock of its own: two callers at once
/// have them read once, and one place that is slow keeps no other waiting.
fn place(issuer: &str) -> Arc<Mutex<Place>> {
    static ALL: OnceLock<Mutex<HashMap<String, Arc<Mutex<Place>>>>> = OnceLock::new();
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(issuer.to_string()).or_default().clone()
}

/// The bearer of `token`: signed in at `issuer`, for `audience`. `get` reads
/// an address.
pub fn person(
    issuer: &str,
    audience: &str,
    token: &str,
    get: &dyn Fn(&str) -> Answer,
) -> Result<Person, No> {
    let no = |m: &str| No::Token(m.to_string());
    let parts: Vec<&str> = token.split('.').collect();
    let [head, body, sig] = parts[..] else {
        return Err(no("it is not the token of a sign-in (a JWT)"));
    };
    let read = |part: &str| -> Option<Value> {
        let v: Value = serde_json::from_slice(&B64.decode(part).ok()?).ok()?;
        v.is_object().then_some(v)
    };
    let (Some(header), Some(claims)) = (read(head), read(body)) else {
        return Err(no("it is not the token of a sign-in (a JWT)"));
    };
    if !header["crit"].is_null() {
        return Err(no("it asks for something that is not known here (`crit`)"));
    }
    let Some(kind) = header["alg"].as_str().and_then(Kind::of) else {
        return Err(no(
            "it is signed in a way that is not checked here (RS, PS, ES and EdDSA are)",
        ));
    };
    let sig = B64
        .decode(sig)
        .map_err(|_| no("its signature is not one"))?;
    // Said before any key is asked for: no address is read for a token that
    // is of another place anyway.
    let same = |a: &str, b: &str| a.trim_end_matches('/') == b.trim_end_matches('/');
    let from = claims["iss"].as_str().unwrap_or("");
    if !same(from, issuer) {
        return Err(no("it is from another sign-in than this takes"));
    }
    let signed = format!("{head}.{body}");
    let place = place(issuer);
    let mut held = place.lock().unwrap_or_else(|e| e.into_inner());
    let kid = header["kid"].as_str();
    let mut keys = current(&mut held, issuer, get)?;
    if !keys.all.iter().any(|k| kind.fits(k, kid)) {
        // A key begun since: the place has just changed them.
        let lately = held.asked.is_some_and(|t| t.elapsed() < AGAIN);
        if !lately {
            if let Ok(new) = ask(&mut held, issuer, get) {
                keys = new;
            }
        }
    }
    drop(held);
    let good = keys
        .all
        .iter()
        .filter(|k| kind.fits(k, kid))
        .any(|k| kind.signed(k, signed.as_bytes(), &sig));
    if !good {
        return Err(no("its signature is not of the sign-in this takes"));
    }
    if from != keys.issuer {
        return Err(no("it is from another sign-in than this takes"));
    }
    // One place signs for many: a token for another program opens nothing.
    // Where none is named (Amazon Cognito's), the client it was given to is.
    let for_us = match &claims["aud"] {
        Value::Null => claims["client_id"] == audience,
        Value::Array(all) => all.iter().any(|a| a == audience),
        one => one == audience,
    };
    if !for_us {
        return Err(no("it is for another program than this one"));
    }
    if !claims["exp"].is_number() {
        return Err(no("it does not say until when it is good (`exp`)"));
    }
    in_time(&claims)?;
    let subject = match claims["sub"].as_str() {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => return Err(no("it does not say who its bearer is (`sub`)")),
    };
    Ok(Person {
        issuer: keys.issuer.clone(),
        subject,
        claims,
        bearer: None,
    })
}

/// Whether what a token says, or its place of it, is of now.
fn in_time(claims: &Value) -> Result<(), No> {
    let no = |m: &str| Err(No::Token(m.to_string()));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    if claims["exp"].as_f64().is_some_and(|t| t + LEEWAY <= now) {
        return no("it has run out: sign in again");
    }
    if claims["nbf"].as_f64().is_some_and(|t| t - LEEWAY > now) {
        return no("it is not good yet");
    }
    Ok(())
}

/// What a token says itself, if it is one that does (a JWT).
fn says(token: &str) -> Option<Value> {
    let parts: Vec<&str> = token.split('.').collect();
    let [head, body, _] = parts[..] else {
        return None;
    };
    let read = |part: &str| -> Option<Value> {
        let v: Value = serde_json::from_slice(&B64.decode(part).ok()?).ok()?;
        v.is_object().then_some(v)
    };
    read(head).filter(|h| h["alg"].is_string())?;
    read(body)
}

/// The place answers: one that did not a moment ago is asked for its keys
/// again now.
pub fn answers(issuer: &str) {
    let place = place(issuer);
    let mut held = place.lock().unwrap_or_else(|e| e.into_inner());
    if held.keys.as_ref().is_none_or(|k| k.read.elapsed() >= FRESH) {
        held.asked = None;
    }
}

/// Whether the keys of a place can be read: they are, and kept.
pub fn ready(issuer: &str, get: &dyn Fn(&str) -> Answer) -> Result<(), String> {
    let place = place(issuer);
    let mut held = place.lock().unwrap_or_else(|e| e.into_inner());
    match current(&mut held, issuer, get) {
        Err(No::Away(why) | No::Token(why)) => Err(why),
        Ok(_) => Ok(()),
    }
}

/// The keys to hold a token to now: those held, or read again when they are
/// no longer fresh.
fn current(held: &mut Place, issuer: &str, get: &dyn Fn(&str) -> Answer) -> Result<Arc<Keys>, No> {
    if let Some(k) = held.keys.as_ref().filter(|k| k.read.elapsed() < FRESH) {
        return Ok(k.clone());
    }
    let old = held.keys.clone().filter(|k| k.read.elapsed() < STALE);
    // One that does not answer is not asked again by every caller.
    if held.asked.is_some_and(|t| t.elapsed() < AGAIN) {
        return old.ok_or_else(|| No::Away("where people sign in does not answer".into()));
    }
    ask(held, issuer, get).or_else(|why| old.ok_or(No::Away(why)))
}

fn ask(held: &mut Place, issuer: &str, get: &dyn Fn(&str) -> Answer) -> Result<Arc<Keys>, String> {
    held.asked = Some(Instant::now());
    let (issuer, all) = published(issuer, get)?;
    let keys = Arc::new(Keys {
        issuer,
        all,
        read: Instant::now(),
    });
    held.keys = Some(keys.clone());
    Ok(keys)
}

/// Where a place says what it is: OpenID Connect's address, then OAuth's
/// (RFC 8414), which goes between its host and its path, as OpenID Connect's
/// does at some.
pub fn described_at(issuer: &str) -> [String; 3] {
    let at = issuer.trim_end_matches('/');
    let (root, path) = match at.split_once("://") {
        Some((s, rest)) => match rest.split_once('/') {
            Some((host, path)) => (format!("{s}://{host}"), format!("/{path}")),
            None => (at.to_string(), String::new()),
        },
        None => (at.to_string(), String::new()),
    };
    [
        format!("{at}/.well-known/openid-configuration"),
        format!("{root}/.well-known/oauth-authorization-server{path}"),
        format!("{root}/.well-known/openid-configuration{path}"),
    ]
}

pub(crate) fn read(url: &str, get: &dyn Fn(&str) -> Answer) -> Result<Value, String> {
    let hide = crate::net::hide;
    let (status, body) = get(url)?;
    if status != 200 {
        return Err(format!("HTTP {status} from GET {}", hide(url)));
    }
    serde_json::from_str(&body).map_err(|_| format!("{} is not JSON", hide(url)))
}

/// What a place says of itself, under the name it is known by here.
pub fn describes(issuer: &str, get: &dyn Fn(&str) -> Answer) -> Result<Value, String> {
    let hide = crate::net::hide;
    let read = |url: &str| read(url, get);
    let [first, second, third] = described_at(issuer);
    let said = read(&first).or_else(|why| {
        let or = read(&second);
        // Without a path the third is the first.
        let or = or.or_else(|no| {
            if third == first {
                Err(no)
            } else {
                read(&third)
            }
        });
        or.map_err(|_| why)
    })?;
    let name = said["issuer"].as_str().unwrap_or("");
    if name.trim_end_matches('/') != issuer.trim_end_matches('/') {
        return Err(format!(
            "{} says that it is \"{}\"",
            hide(issuer),
            hide(name)
        ));
    }
    Ok(said)
}

/// The name a place gives itself, and the keys it signs with.
fn published(issuer: &str, get: &dyn Fn(&str) -> Answer) -> Result<(String, Vec<Value>), String> {
    let hide = crate::net::hide;
    let said = describes(issuer, get)?;
    let name = said["issuer"].as_str().unwrap_or("");
    let at = said["jwks_uri"]
        .as_str()
        .ok_or_else(|| format!("{} does not say where its keys are", hide(issuer)))?;
    if !(at.starts_with("https://") || at.starts_with("http://") && crate::net::is_local(at)) {
        return Err(format!("the keys of {} are not on https://", hide(issuer)));
    }
    let keys = read(at, get)?;
    let all: Vec<Value> = keys["keys"].as_array().cloned().unwrap_or_default();
    if all.is_empty() {
        return Err(format!("{} holds no key", hide(at)));
    }
    Ok((name.to_string(), all))
}

/// How a token is signed.
enum Kind {
    Rsa(&'static rs::RsaParameters, &'static str),
    Ec(
        &'static rs::EcdsaVerificationAlgorithm,
        &'static str,
        &'static str,
        usize,
    ),
    Ed,
}

impl Kind {
    fn of(alg: &str) -> Option<Kind> {
        Some(match alg {
            "RS256" => Kind::Rsa(&rs::RSA_PKCS1_2048_8192_SHA256, "RS256"),
            "RS384" => Kind::Rsa(&rs::RSA_PKCS1_2048_8192_SHA384, "RS384"),
            "RS512" => Kind::Rsa(&rs::RSA_PKCS1_2048_8192_SHA512, "RS512"),
            "PS256" => Kind::Rsa(&rs::RSA_PSS_2048_8192_SHA256, "PS256"),
            "PS384" => Kind::Rsa(&rs::RSA_PSS_2048_8192_SHA384, "PS384"),
            "PS512" => Kind::Rsa(&rs::RSA_PSS_2048_8192_SHA512, "PS512"),
            "ES256" => Kind::Ec(&rs::ECDSA_P256_SHA256_FIXED, "ES256", "P-256", 32),
            "ES384" => Kind::Ec(&rs::ECDSA_P384_SHA384_FIXED, "ES384", "P-384", 48),
            "EdDSA" => Kind::Ed,
            // `none`, and those of a shared secret, which anybody who can
            // check one can write.
            _ => return None,
        })
    }

    /// Whether a published key may have signed it: of the kind, for that way
    /// of signing where it says one, and the one it names.
    fn fits(&self, key: &Value, kid: Option<&str>) -> bool {
        let (kty, alg, crv) = match self {
            Kind::Rsa(_, alg) => ("RSA", *alg, None),
            Kind::Ec(_, alg, crv, _) => ("EC", *alg, Some(*crv)),
            Kind::Ed => ("OKP", "EdDSA", Some("Ed25519")),
        };
        key["kty"] == kty
            && crv.is_none_or(|c| key["crv"] == c)
            && (key["alg"].is_null()
                || key["alg"] == alg
                || matches!(self, Kind::Ed) && key["alg"] == "Ed25519")
            && (key["use"].is_null() || key["use"] == "sig")
            && kid.is_none_or(|k| key["kid"] == k)
    }

    fn signed(&self, key: &Value, what: &[u8], sig: &[u8]) -> bool {
        let part = |n: &str| key[n].as_str().and_then(|s| B64.decode(s).ok());
        match self {
            Kind::Rsa(how, _) => {
                let (Some(n), Some(e)) = (part("n"), part("e")) else {
                    return false;
                };
                // Some write a zero before the number.
                let n = &n[n.iter().take_while(|b| **b == 0).count()..];
                rs::RsaPublicKeyComponents { n, e: &e[..] }
                    .verify(how, what, sig)
                    .is_ok()
            }
            Kind::Ec(how, _, _, size) => {
                let (Some(x), Some(y)) = (part("x"), part("y")) else {
                    return false;
                };
                if x.len() != *size || y.len() != *size {
                    return false;
                }
                let point = [&[4u8][..], &x, &y].concat();
                rs::UnparsedPublicKey::new(*how, point)
                    .verify(what, sig)
                    .is_ok()
            }
            Kind::Ed => part("x").is_some_and(|x| {
                rs::UnparsedPublicKey::new(&rs::ED25519, x)
                    .verify(what, sig)
                    .is_ok()
            }),
        }
    }
}

/// What a token says under a name: the name as it is (`sub`,
/// `https://example.com/groups`), or, where there is none, the parts of it
/// one inside the other (`realm_access.roles`).
pub fn claim<'v>(claims: &'v Value, name: &str) -> &'v Value {
    match claims.get(name) {
        Some(v) => v,
        None => name
            .split('.')
            .try_fold(claims, |v, part| v.get(part))
            .unwrap_or(&Value::Null),
    }
}

/// A claim as the value of an input: as it is, or, for a list, the words of
/// a text (`scope` is written so, `"read write"`).
pub fn given(v: &Value, list: bool) -> Value {
    match v {
        Value::String(s) if list => json!(s.split_whitespace().collect::<Vec<_>>()),
        v => v.clone(),
    }
}

/// Reads an address of a sign-in: what a server does with `person`.
pub fn get(certs: &crate::tls::Certs, url: &str) -> Answer {
    request(certs, url, None, None)
}

/// The same with an `Authorization` header, or sending a form.
pub fn request(
    certs: &crate::tls::Certs,
    url: &str,
    header: Option<&str>,
    form: Option<&str>,
) -> Answer {
    static FAR: OnceLock<ureq::Agent> = OnceLock::new();
    static NEAR: OnceLock<ureq::Agent> = OnceLock::new();
    let new = |far: bool| {
        let client = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(10));
        match far {
            true => crate::net::proxied(client),
            false => client.resolver(crate::net::found),
        }
    };
    let far = crate::net::by_proxy(url).is_some();
    let own = certs.agent(url, || new(far))?;
    let agent = match (&own, far) {
        (Some(a), _) => a,
        (None, false) => NEAR.get_or_init(|| new(false).build()),
        (None, true) => FAR.get_or_init(|| new(true).build()),
    };
    let r = match form {
        Some(_) => agent.post(url),
        None => agent.get(url),
    };
    let r = r.set("accept", "application/json");
    let r = match header {
        Some(h) => r.set("authorization", h),
        None => r,
    };
    let r = match form {
        Some(f) => r
            .set("content-type", "application/x-www-form-urlencoded")
            .send_string(f),
        None => r.call(),
    };
    let r = match r {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => {
            let why = e.to_string().replace(url, &crate::net::hide(url));
            return Err(crate::redact::text(&why));
        }
    };
    if let Some(why) = crate::net::redirected(url, &r) {
        return Err(why);
    }
    let status = r.status();
    let mut body = String::new();
    use std::io::Read as _;
    r.into_reader()
        .take(1 << 20)
        .read_to_string(&mut body)
        .map_err(|e| format!("{}: {e}", crate::net::hide(url)))?;
    Ok((status, body))
}
