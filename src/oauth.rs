//! Signing in to a service that asks for a short-lived token instead of a
//! key (`oauth { ... }` in a `tools` or `api` block, SPEC §3, *Signing in*).
//!
//! The engine asks the program's own sign-in address for a token (in its own
//! name, with a refresh token someone was given, with somebody's name and
//! password, for a token of somebody's, or with a statement it signs), keeps
//! it in memory until shortly before it runs out, and sends it where a key would
//! have gone. A token is a key: no journal, message or model sees it. Only a
//! refresh token that the service gave in place of the one it was sent is
//! written down, in a file for this user alone: the one before it is good for
//! nothing any more, and the next run would have no other.

use crate::ast::SecretIn;
use crate::login::Key;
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
    pub secret_in: SecretIn,
    /// The private key it signs with, the variable that holds it, and the
    /// name the key has at the service.
    pub signs: Option<(String, String)>,
    pub kid: Option<String>,
    pub behalf: Behalf,
    pub scopes: Vec<String>,
    /// The service the token is for (RFC 8707), and as others call it.
    pub resource: Option<String>,
    pub audience: Option<String>,
}

/// In whose name it asks.
#[derive(Default)]
pub enum Behalf {
    /// The program's own.
    #[default]
    Own,
    Refresh(String),
    Person {
        user: String,
        password: String,
    },
    /// The token held, and the kind it is; the same of who acts for them.
    Exchange {
        subject: (String, String),
        actor: Option<(String, String)>,
    },
    /// With what it signs: in its own name, or in that of a user it may act for.
    Signed(Option<String>),
    /// With the code that somebody came back from signing in with, where they
    /// came back to, and the proof that it is the same who sent them
    /// (`accounts.rs`).
    Code {
        code: String,
        back: String,
        proof: String,
    },
}

impl Asks {
    fn refresh(&self) -> Option<&String> {
        match &self.behalf {
            Behalf::Refresh(r) => Some(r),
            _ => None,
        }
    }

    /// What is asked, but for who asks: the fields of the form.
    fn grant(&self, refresh: Option<&str>) -> Result<Vec<(&'static str, String)>, String> {
        let mut form = vec![];
        let mut say = |k: &'static str, v: &str| form.push((k, v.to_string()));
        match &self.behalf {
            Behalf::Own => say("grant_type", "client_credentials"),
            Behalf::Refresh(first) => {
                say("grant_type", "refresh_token");
                say("refresh_token", refresh.unwrap_or(first));
            }
            Behalf::Person { user, password } => {
                say("grant_type", "password");
                say("username", user);
                say("password", password);
            }
            Behalf::Exchange { subject, actor } => {
                say(
                    "grant_type",
                    "urn:ietf:params:oauth:grant-type:token-exchange",
                );
                say("subject_token", &subject.0);
                say("subject_token_type", &subject.1);
                if let Some((token, kind)) = actor {
                    say("actor_token", token);
                    say("actor_token_type", kind);
                }
            }
            Behalf::Signed(user) => {
                say("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer");
                let scopes = self.scopes.join(" ");
                let stated = self.stated(user.as_deref(), Some(&scopes))?;
                say("assertion", &stated);
            }
            Behalf::Code { code, back, proof } => {
                say("grant_type", "authorization_code");
                say("code", code);
                say("redirect_uri", back);
                say("code_verifier", proof);
            }
        }
        // A signed statement says itself what it is asked for, and a code was
        // given for it.
        let said = matches!(self.behalf, Behalf::Signed(_) | Behalf::Code { .. });
        if !said && !self.scopes.is_empty() {
            say("scope", &self.scopes.join(" "));
        }
        if let Some(r) = &self.resource {
            say("resource", r);
        }
        if let Some(a) = &self.audience {
            say("audience", a);
        }
        Ok(form)
    }

    /// A statement of who asks, signed (RFC 7523): good for five minutes, and
    /// for this address alone.
    fn stated(&self, user: Option<&str>, scope: Option<&str>) -> Result<String, String> {
        let key = match (&self.signs, &self.secret) {
            (Some((key, var)), _) => Key::read(key, var)?,
            (None, Some(secret)) => Key::Shared(secret.as_bytes().to_vec()),
            (None, None) => return Err("there is nothing to sign with".into()),
        };
        let now = crate::inbox::now_ms() / 1000;
        let mut claims = serde_json::json!({
            "iss": self.client, "sub": user.unwrap_or(&self.client), "aud": self.at,
            "iat": now, "exp": now + 300, "jti": crate::login::own_number(),
        });
        if let Some(s) = scope.filter(|s| !s.is_empty()) {
            claims["scope"] = s.into();
        }
        key.sign(self.kid.as_deref(), &claims)
    }
}

struct Held {
    token: String,
    until: Instant,
    /// The refresh token the service gave in place of the one it was sent.
    refresh: Option<String>,
}

/// What a sign-in gave.
pub struct Given {
    pub token: String,
    /// How long it is good for, in seconds, where it says so.
    pub lasts: Option<u64>,
    pub refresh: Option<String>,
}

/// Why it gave nothing.
#[derive(Debug)]
pub struct No {
    pub why: String,
    /// What the sign-in calls it (`invalid_grant`), if it answered.
    pub code: Option<String>,
}

impl From<String> for No {
    fn from(why: String) -> No {
        No { why, code: None }
    }
}

type Slot = Arc<Mutex<Option<Held>>>;

impl Asks {
    /// What else tells one that asks from another.
    fn more(&self) -> Vec<&str> {
        let mut out: Vec<&str> = vec![];
        out.extend(self.signs.iter().map(|(k, _)| k.as_str()));
        out.extend(self.audience.as_deref());
        match &self.behalf {
            Behalf::Own | Behalf::Refresh(_) | Behalf::Code { .. } => {}
            Behalf::Person { user, password } => out.extend(["person", user, password]),
            Behalf::Exchange { subject, actor } => {
                out.extend(["exchange", &subject.0, &subject.1]);
                out.extend(actor.iter().flat_map(|(t, k)| [t.as_str(), k.as_str()]));
            }
            Behalf::Signed(user) => out.extend(["signed", user.as_deref().unwrap_or("")]),
        }
        out
    }
}

/// Who asked for what, as one name: no part of it can be read back.
fn name_of(a: &Asks) -> String {
    let mut h = Sha256::new();
    let scopes = a.scopes.join(" ");
    for part in [
        a.at.as_str(),
        &a.client,
        a.secret.as_deref().unwrap_or(""),
        a.refresh().map_or("", String::as_str),
        &scopes,
        a.resource.as_deref().unwrap_or(""),
    ]
    .into_iter()
    .chain(a.more())
    {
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
    let _turn = a.refresh().and_then(|_| {
        folders.iter().find_map(|f| {
            let lock = f.join(format!("{KEPT_FILE}.lock"));
            crate::durable::hold(&lock, Duration::from_secs(120), "the sign-in").ok()
        })
    });
    let refresh = a.refresh().map(|first| {
        kept(&name, folders)
            .or_else(|| held.as_ref().and_then(|h| h.refresh.clone()))
            .unwrap_or_else(|| first.clone())
    });
    let new = ask(a, refresh.as_deref(), post).map_err(|n| n.why)?;
    // Without a time, it is used for half an hour, or until it is refused.
    let lasts = new.lasts.unwrap_or(1800).min(86_400);
    let new = Held {
        token: new.token,
        until: Instant::now() + Duration::from_secs(lasts - early(lasts)),
        refresh: new.refresh,
    };
    let token = new.token.clone();
    let next = new.refresh.filter(|_| a.refresh().is_some());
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

/// How long before its end a token is asked for again: a call that begins now
/// ends with it.
pub fn early(lasts: u64) -> u64 {
    60.min(lasts / 2)
}

/// Asks the sign-in address once, whoever keeps what it gives.
pub fn ask(
    a: &Asks,
    refresh: Option<&str>,
    post: impl Fn(&str, Option<&str>) -> Answer,
) -> Result<Given, No> {
    let mut form = a.grant(refresh)?;
    // The client's name and secret go in a header, as every server must take
    // them (RFC 6749, 2.3.1); some only read them in the form.
    use base64::Engine as _;
    let in_header = matches!(a.secret_in, SecretIn::Any | SecretIn::Header);
    let basic = a.secret.as_ref().filter(|_| in_header).map(|secret| {
        let both = format!("{}:{}", encoded(&a.client), encoded(secret));
        let both = base64::engine::general_purpose::STANDARD.encode(both);
        format!("Basic {both}")
    });
    let signed_for = matches!(a.behalf, Behalf::Signed(_));
    if basic.is_none() && !signed_for {
        form.push(("client_id", a.client.clone()));
    }
    match (&a.secret, a.secret_in) {
        (Some(secret), SecretIn::Form) => form.push(("client_secret", secret.clone())),
        // Who asks is signed too: with a key of its own, or with the secret.
        (Some(_), SecretIn::Signature) | (None, _)
            if !signed_for && (a.signs.is_some() || a.secret.is_some()) =>
        {
            form.push((
                "client_assertion_type",
                "urn:ietf:params:oauth:client-assertion-type:jwt-bearer".into(),
            ));
            form.push(("client_assertion", a.stated(None, None)?));
        }
        _ => {}
    }
    let mut said = post(&written(&form), basic.as_deref())?;
    let either = a.secret.as_ref().filter(|_| a.secret_in == SecretIn::Any);
    if let Some(secret) = either.filter(|_| matches!(said.0, 400 | 401)) {
        form.push(("client_id", a.client.clone()));
        form.push(("client_secret", secret.clone()));
        let again = post(&written(&form), None)?;
        if again.0 < 300 || said.0 == 401 {
            said = again;
        }
    }
    read(said, &a.at)
}

/// The service did not take this token: the next call asks for another.
pub fn forget(a: &Asks, token: &str) {
    let slot = slot(&name_of(a));
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = held.as_mut().filter(|h| h.token == token) {
        h.until = Instant::now();
    }
}

fn read((status, body): (u16, String), at: &str) -> Result<Given, No> {
    let at = crate::net::hide(at);
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if status >= 300 {
        let why = match (v["error"].as_str(), v["error_description"].as_str()) {
            (Some(e), Some(d)) => format!("{e} ({d})"),
            (Some(e), None) => e.to_string(),
            _ => "it did not say why".into(),
        };
        return Err(No {
            why: format!("HTTP {status} from the sign-in at {at}: {why}"),
            code: v["error"].as_str().map(str::to_string),
        });
    }
    let token = v["access_token"]
        .as_str()
        .filter(|t| !t.is_empty() && t.bytes().all(|b| (0x21..0x7f).contains(&b)))
        .ok_or_else(|| format!("the sign-in at {at} answered without a token"))?;
    if let Some(kind) = v["token_type"].as_str() {
        if !kind.eq_ignore_ascii_case("bearer") {
            return Err(format!(
                "the sign-in at {at} gave a token of the kind `{kind}`: only `Bearer` is sent"
            )
            .into());
        }
    }
    let lasts = &v["expires_in"];
    Ok(Given {
        token: token.to_string(),
        lasts: (lasts.as_u64()).or_else(|| lasts.as_str().and_then(|s| s.parse().ok())),
        refresh: v["refresh_token"].as_str().map(str::to_string),
    })
}

fn encoded(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn written(form: &[(&str, String)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish()
}
