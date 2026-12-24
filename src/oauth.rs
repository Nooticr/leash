//! Signing in to a service that asks for a short-lived token instead of a
//! key (`oauth { ... }` in a `tools` or `api` block, SPEC §3, *Signing in*).
//!
//! The engine asks the program's own sign-in address for a token (OAuth 2.1:
//! client credentials, or a refresh token someone was given), keeps it in
//! memory until shortly before it runs out, and sends it where a key would
//! have gone. A token is a key: no journal, message or model sees it. Only a
//! refresh token that the service gave in place of the one it was sent is
//! written down, in a file for this user alone: the one before it is good for
//! nothing any more, and the next run would have no other.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Who asks, for what, with the values in hand.
pub struct Asks {
    /// The sign-in address (the token endpoint).
    pub at: String,
    pub client: String,
    /// None: a client that keeps none, and is known by its name alone (a
    /// public client, OAuth 2.1).
    pub secret: Option<String>,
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

/// Who asked for what, as one name: no part of it can be read back.
fn name_of(a: &Asks) -> String {
    let mut h = Sha256::new();
    let scopes = a.scopes.join(" ");
    for part in [
        a.at.as_str(),
        &a.client,
        a.secret.as_deref().unwrap_or(""),
        a.refresh.as_deref().unwrap_or(""),
        &scopes,
        a.resource.as_deref().unwrap_or(""),
    ] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The tokens held by this process, by who asked for what. Each has a lock of
/// its own: steps side by side that need the same one ask for it once.
fn slot(name: &str) -> Slot {
    static ALL: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(name.to_string()).or_default().clone()
}

/// The refresh tokens that services gave in place of those they were sent, by
/// who asked for what: in the program's `.leash`, and beside the runs.
pub const KEPT_FILE: &str = ".signins.json";

fn kept_in(folder: &Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(folder.join(KEPT_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// The last one kept, wherever it was.
fn kept(name: &str, folders: &[PathBuf]) -> Option<String> {
    let all = folders.iter().filter_map(|f| kept_in(f).remove(name));
    all.max_by_key(|e| e["at"].as_u64())
        .and_then(|e| e["refresh"].as_str().map(str::to_string))
}

/// Written whole and moved into place, under the lock that `token` holds.
/// Two runs side by side may still have another folder in common than the one
/// that is locked: the last one written is read (`kept`).
fn keep(name: &str, refresh: &str, folder: &Path) -> Result<(), String> {
    let mut all = kept_in(folder);
    let entry = serde_json::json!({"refresh": refresh, "at": crate::inbox::now_ms()});
    all.insert(name.to_string(), entry);
    let tmp = folder.join(format!("{KEPT_FILE}.tmp"));
    crate::private::write(&tmp, Value::Object(all).to_string())
        .and_then(|_| std::fs::rename(&tmp, folder.join(KEPT_FILE)))
        .map_err(|e| format!("{}: {e}", folder.join(KEPT_FILE).display()))
}

/// What a sign-in address answered: its status and its body.
pub type Answer = Result<(u16, String), String>;

/// The token to send now: the one held, or a new one. `post` sends a form to
/// the sign-in address, with the value of an `Authorization` header if any.
/// A refresh token that takes the place of the one sent is kept in each of
/// `folders` that can be written, and the last one is looked for in all.
pub fn token(
    a: &Asks,
    folders: &[PathBuf],
    post: impl Fn(&str, Option<&str>) -> Answer,
) -> Result<String, String> {
    let name = name_of(a);
    let slot = slot(&name);
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = held.as_ref().filter(|h| h.until > Instant::now()) {
        return Ok(h.token.clone());
    }
    // Another process may be doing the same: a refresh token that is good
    // once is sent by one of them, and the other reads what it was given.
    let _turn = a.refresh.as_ref().and_then(|_| {
        folders.iter().find_map(|f| {
            let lock = f.join(format!("{KEPT_FILE}.lock"));
            crate::durable::hold(&lock, Duration::from_secs(120), "the sign-in").ok()
        })
    });
    let refresh = a.refresh.as_ref().map(|first| {
        kept(&name, folders)
            .or_else(|| held.as_ref().and_then(|h| h.refresh.clone()))
            .unwrap_or_else(|| first.clone())
    });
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
    let basic = a.secret.as_ref().map(|secret| {
        let both = format!("{}:{}", encoded(&a.client), encoded(secret));
        let both = base64::engine::general_purpose::STANDARD.encode(both);
        format!("Basic {both}")
    });
    if basic.is_none() {
        form.push(("client_id", &a.client));
    }
    let mut said = post(&written(&form), basic.as_deref())?;
    if let Some(secret) = a.secret.as_ref().filter(|_| matches!(said.0, 400 | 401)) {
        form.push(("client_id", &a.client));
        form.push(("client_secret", secret));
        let again = post(&written(&form), None)?;
        if again.0 < 300 || said.0 == 401 {
            said = again;
        }
    }
    let new = read(said, &a.at)?;
    let token = new.token.clone();
    let next = new.refresh.filter(|_| a.refresh.is_some());
    if let Some(r) = next.as_ref().filter(|r| Some(*r) != refresh.as_ref()) {
        crate::redact::register_tenant_key("refresh token", r);
        let done: Vec<_> = folders.iter().map(|f| keep(&name, r, f)).collect();
        if !done.iter().any(Result::is_ok) {
            let why = done.into_iter().find_map(Result::err);
            let why = why.unwrap_or_else(|| "it has no folder".into());
            eprintln!(
                "leash: the sign-in at {} gave a new refresh token in place of the one it was sent, and it cannot be kept ({why}): once this process ends, somebody has to sign in again",
                crate::net::hide(&a.at)
            );
        }
    }
    *held = Some(Held {
        refresh: next.or(refresh),
        ..new
    });
    Ok(token)
}

/// The service did not take this token: the next call asks for another.
pub fn forget(a: &Asks, token: &str) {
    let slot = slot(&name_of(a));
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
