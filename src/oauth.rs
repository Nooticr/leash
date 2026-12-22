//! Signing in to a service that asks for a short-lived token instead of a
//! key (`oauth { ... }` in a `tools` or `api` block, SPEC §3, *Signing in*).
//!
//! The engine asks the program's own sign-in address for a token (OAuth 2.1:
//! client credentials, or a refresh token someone was given), keeps it in
//! memory until shortly before it runs out, and sends it where a key would
//! have gone. A token is a key: no journal, message or model sees it, and
//! nothing writes it down.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Who asks, for what, with the values in hand.
pub struct Asks {
    /// The sign-in address (the token endpoint).
    pub at: String,
    pub client: String,
    pub secret: String,
    pub refresh: Option<String>,
    pub scopes: Vec<String>,
    /// The service the token is for (RFC 8707).
    pub resource: Option<String>,
}

struct Held {
    token: String,
    until: Instant,
    /// The refresh token the service gave in place of the one it was sent.
    refresh: Option<String>,
}

type Slot = Arc<Mutex<Option<Held>>>;

/// The tokens held by this process, by who asked for what. Each has a lock of
/// its own: steps side by side that need the same one ask for it once.
fn slot(a: &Asks) -> Slot {
    static ALL: OnceLock<Mutex<HashMap<[u8; 32], Slot>>> = OnceLock::new();
    let mut h = Sha256::new();
    let scopes = a.scopes.join(" ");
    for part in [
        a.at.as_str(),
        &a.client,
        &a.secret,
        a.refresh.as_deref().unwrap_or(""),
        &scopes,
        a.resource.as_deref().unwrap_or(""),
    ] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(h.finalize().into()).or_default().clone()
}

/// What a sign-in address answered: its status and its body.
pub type Answer = Result<(u16, String), String>;

/// The token to send now: the one held, or a new one. `post` sends a form to
/// the sign-in address, with the value of an `Authorization` header if any.
pub fn token(a: &Asks, post: impl Fn(&str, Option<&str>) -> Answer) -> Result<String, String> {
    let slot = slot(a);
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = held.as_ref().filter(|h| h.until > Instant::now()) {
        return Ok(h.token.clone());
    }
    let refresh = held
        .as_ref()
        .and_then(|h| h.refresh.clone())
        .or_else(|| a.refresh.clone());
    let mut form = match &refresh {
        Some(r) => vec![("grant_type", "refresh_token"), ("refresh_token", r)],
        None => vec![("grant_type", "client_credentials")],
    };
    let scopes = a.scopes.join(" ");
    if !scopes.is_empty() {
        form.push(("scope", &scopes));
    }
    if let Some(r) = &a.resource {
        form.push(("resource", r));
    }
    // The client's name and secret go in a header, as every server must take
    // them (RFC 6749, 2.3.1); some only read them in the form.
    use base64::Engine as _;
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!(
            "{}:{}",
            encoded(&a.client),
            encoded(&a.secret)
        ))
    );
    let mut said = post(&written(&form), Some(&basic))?;
    if matches!(said.0, 400 | 401) {
        form.push(("client_id", &a.client));
        form.push(("client_secret", &a.secret));
        let again = post(&written(&form), None)?;
        if again.0 < 300 || said.0 == 401 {
            said = again;
        }
    }
    let new = read(said, &a.at)?;
    let token = new.token.clone();
    *held = Some(Held {
        refresh: new.refresh.or(refresh.filter(|_| a.refresh.is_some())),
        ..new
    });
    Ok(token)
}

/// The service did not take this token: the next call asks for another.
pub fn forget(a: &Asks, token: &str) {
    let slot = slot(a);
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = held.as_mut().filter(|h| h.token == token) {
        h.until = Instant::now();
    }
}

fn read((status, body): (u16, String), at: &str) -> Result<Held, String> {
    let at = crate::net::hide(at);
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if status >= 300 {
        let why = match (v["error"].as_str(), v["error_description"].as_str()) {
            (Some(e), Some(d)) => format!("{e} ({d})"),
            (Some(e), None) => e.to_string(),
            _ => "it did not say why".into(),
        };
        return Err(format!("HTTP {status} from the sign-in at {at}: {why}"));
    }
    let token = v["access_token"]
        .as_str()
        .filter(|t| !t.is_empty() && t.bytes().all(|b| (0x21..0x7f).contains(&b)))
        .ok_or_else(|| format!("the sign-in at {at} answered without a token"))?;
    if let Some(kind) = v["token_type"].as_str() {
        if !kind.eq_ignore_ascii_case("bearer") {
            return Err(format!(
                "the sign-in at {at} gave a token of the kind `{kind}`: only `Bearer` is sent"
            ));
        }
    }
    // Without a time, it is used for half an hour, or until it is refused.
    let lasts = v["expires_in"]
        .as_u64()
        .or_else(|| v["expires_in"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(1800)
        .min(86_400);
    // Asked for again a minute early: a call that begins now ends with it.
    let early = 60.min(lasts / 2);
    Ok(Held {
        token: token.to_string(),
        until: Instant::now() + Duration::from_secs(lasts - early),
        refresh: v["refresh_token"].as_str().map(str::to_string),
    })
}

fn encoded(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn written(form: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish()
}
