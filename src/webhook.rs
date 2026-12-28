//! What another service says happened: `webhook "/github" from github key
//! GITHUB_SECRET as robot { ... }`.
//!
//! GitHub, Stripe, Slack and the others call an address and cannot be given a
//! token to present: each signs its calls with a key both sides hold, in a way
//! of its own. Here a call is held to that signature, over the very bytes that
//! came, before anything in it is read; then the event it names finds the line
//! that hears it, and the line says a signal. What a signal does (begin the
//! workflows that listen, wake the runs that wait, once for one delivery) is
//! the same as for any other.

use crate::ast::{File, Heard, Webhook};
use crate::attributes::About;
use crate::coded::{Got, Raw, Sort};
use crate::inbox::Signal;
use crate::real::Real as _;
use base64::Engine as _;
use ring::hmac;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// The services whose way of signing is known by name.
pub const SENDERS: [&str; 10] = [
    "github", "stripe", "slack", "shopify", "linear", "gitlab", "telegram", "standard", EVENTS,
    AGENTS,
];

/// Whoever sends CloudEvents, and shows the key as a token.
pub const EVENTS: &str = "cloudevents";

/// An agent that speaks Agent2Agent, which says how a task it was given goes
/// on, and shows the key it was told with the task.
pub const AGENTS: &str = "a2a";

/// The header the key of a task comes back in. (Or `Authorization: Bearer`:
/// agents are told both, and do either.)
const TOLD: &str = "X-A2A-Notification-Token";

/// What an `events` block hears at a message broker: no address, no key.
pub const BROKER: &str = "broker";

/// The header that holds the key itself, for a service that sends it so and
/// signs nothing.
fn plain(hook: &Webhook) -> Option<&str> {
    match hook.from.as_str() {
        "gitlab" => Some("X-Gitlab-Token"),
        "telegram" => Some("X-Telegram-Bot-Api-Secret-Token"),
        "token" => Some(&hook.header),
        _ => None,
    }
}

/// Whether a key of a service that may send it plain is one it signs with:
/// GitLab does either, and a key of the second kind is written `whsec_...`.
fn signs(hook: &Webhook, key: &str) -> bool {
    hook.from == "gitlab" && key.trim().starts_with("whsec_")
}

/// How far from now the moment a call says it was signed at may be, in
/// seconds: a call kept by someone and sent again later is refused.
const FRESH: i64 = 5 * 60;

/// The headers of a call, their names in small letters.
pub type Headers = HashMap<String, String>;

/// A call whose signature held, read.
#[derive(Debug, PartialEq)]
pub struct Event {
    /// What the service calls it (`pull_request`, `invoice.paid`).
    pub name: String,
    /// The delivery, the same when the service sends it again.
    pub id: Option<String>,
    pub body: Value,
    /// Its value where that is in no JSON: read by the type of a line.
    pub raw: Option<Raw>,
    /// What it says of itself beside: what it is about, where it is from.
    pub about: About,
    /// Where it says it has been, of a CloudEvent.
    pub trail: Option<String>,
}

/// The signal a call says: its value, and what it says of itself.
#[derive(Debug)]
pub struct Told {
    pub value: Value,
    /// The id it is kept under: the same for the same event.
    pub id: Option<String>,
    pub about: About,
}

/// What a call comes to.
#[derive(Debug)]
pub enum Outcome<'f> {
    /// It says a signal, with this value.
    Says(&'f Heard, Box<Told>),
    /// No line of the webhook hears this event.
    Unheard,
}

fn header<'h>(headers: &'h Headers, name: &str) -> Option<&'h str> {
    headers
        .get(&name.to_ascii_lowercase())
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
}

/// The bytes a service signs with, from its key as the service shows it.
fn key_bytes(from: &str, key: &str) -> Result<Vec<u8>, String> {
    let key = key.trim();
    let standard = from == "standard" || from == "gitlab" && key.starts_with("whsec_");
    if !standard {
        return Ok(key.as_bytes().to_vec());
    }
    // `whsec_` and the key in base64.
    let text = key.strip_prefix("whsec_").unwrap_or(key);
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(text))
        .ok()
        .filter(|b| !b.is_empty())
        .ok_or_else(|| {
            "it is not a key of Standard Webhooks: `whsec_` and then letters, digits, `+` and `/`"
                .to_string()
        })
}

/// Whether a key can be one of this service's. Said as the server begins, not
/// at the first call.
pub fn key_ok(from: &str, key: &str) -> Result<(), String> {
    key_bytes(from, key).map(|_| ())
}

fn hex(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn b64(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// What a call carries to be checked: the bytes that were signed, and the
/// signatures it came with, any of which may hold.
struct Signed {
    text: Vec<u8>,
    given: Vec<Vec<u8>>,
    /// The moment it says it was signed at, in seconds, when that is signed
    /// too.
    at: Option<i64>,
}

fn before(prefix: &str, body: &[u8]) -> Vec<u8> {
    let mut out = prefix.as_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

fn moment(text: &str, what: &str) -> Result<i64, String> {
    text.parse()
        .map_err(|_| format!("`{what}` is not a time in seconds"))
}

fn signed(hook: &Webhook, headers: &Headers, body: &[u8]) -> Result<Signed, String> {
    let need = |name: &str| {
        header(headers, name).ok_or_else(|| format!("the call is not signed: it has no `{name}`"))
    };
    match hook.from.as_str() {
        "github" => {
            let s = need("X-Hub-Signature-256")?;
            Ok(Signed {
                text: body.to_vec(),
                given: s
                    .strip_prefix("sha256=")
                    .and_then(hex)
                    .into_iter()
                    .collect(),
                at: None,
            })
        }
        "stripe" => {
            let s = need("Stripe-Signature")?;
            let parts: Vec<(&str, &str)> = s
                .split(',')
                .filter_map(|p| p.trim().split_once('='))
                .collect();
            let t = parts
                .iter()
                .find(|(k, _)| *k == "t")
                .map(|(_, v)| *v)
                .ok_or("`Stripe-Signature` does not say when it was signed")?;
            Ok(Signed {
                text: before(&format!("{t}."), body),
                // Only `v1`: another scheme is not a signature to go by.
                given: parts
                    .iter()
                    .filter(|(k, _)| *k == "v1")
                    .filter_map(|(_, v)| hex(v))
                    .collect(),
                at: Some(moment(t, "Stripe-Signature")?),
            })
        }
        "slack" => {
            let s = need("X-Slack-Signature")?;
            let t = need("X-Slack-Request-Timestamp")?;
            Ok(Signed {
                text: before(&format!("v0:{t}:"), body),
                given: s.strip_prefix("v0=").and_then(hex).into_iter().collect(),
                at: Some(moment(t, "X-Slack-Request-Timestamp")?),
            })
        }
        "shopify" => Ok(Signed {
            text: body.to_vec(),
            given: b64(need("X-Shopify-Hmac-Sha256")?).into_iter().collect(),
            at: None,
        }),
        "linear" => Ok(Signed {
            text: body.to_vec(),
            given: hex(need("Linear-Signature")?).into_iter().collect(),
            // In the body, which is signed, in milliseconds.
            at: serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|b| b["webhookTimestamp"].as_i64())
                .map(|ms| ms / 1000),
        }),
        "standard" | "gitlab" => {
            // The names of the standard, or those Svix gave them before it.
            let of = |name: &str| {
                header(headers, &format!("webhook-{name}"))
                    .or_else(|| header(headers, &format!("svix-{name}")))
                    .ok_or_else(|| format!("the call is not signed: it has no `webhook-{name}`"))
            };
            let (id, t, s) = (of("id")?, of("timestamp")?, of("signature")?);
            Ok(Signed {
                text: before(&format!("{id}.{t}."), body),
                given: s
                    .split_whitespace()
                    .filter_map(|x| x.strip_prefix("v1,"))
                    .filter_map(b64)
                    .collect(),
                at: Some(moment(t, "webhook-timestamp")?),
            })
        }
        _ => {
            let s = need(&hook.header)?;
            // `sha256=...` as well as the signature alone, in hexadecimal or
            // in base64.
            let bare = s.strip_prefix("sha256=").unwrap_or(s);
            Ok(Signed {
                text: body.to_vec(),
                given: [hex(bare), b64(bare)].into_iter().flatten().collect(),
                at: None,
            })
        }
    }
}

/// Whether a call is signed with one of the keys (the one in use, and the one
/// it replaces), at a moment near `now` (seconds since 1970).
pub fn verify(
    hook: &Webhook,
    keys: &[String],
    headers: &Headers,
    body: &[u8],
    now: i64,
) -> Result<(), String> {
    if matches!(hook.from.as_str(), EVENTS | AGENTS) {
        let its = keys.iter().map(|k| k.trim()).filter(|k| !k.is_empty());
        if let Some(t) = header(headers, TOLD).filter(|_| hook.from == AGENTS) {
            return match its.into_iter().any(|k| crate::access::same(t, k)) {
                true => Ok(()),
                false => Err(format!("`{TOLD}` does not hold the key")),
            };
        }
        let said = header(headers, "authorization");
        let token = said.and_then(|s| {
            let (word, token) = s.split_once(' ')?;
            word.eq_ignore_ascii_case("bearer").then(|| token.trim())
        });
        let mut keys = keys.iter().map(|k| k.trim()).filter(|k| !k.is_empty());
        return match token {
            Some(t) if keys.any(|k| crate::access::same(t, k)) => Ok(()),
            Some(_) => Err("`Authorization` does not hold the key".into()),
            None if hook.from == AGENTS => Err(format!("the call does not say the key: it has no `{TOLD}`, and no `Authorization: Bearer ...`")),
            None => Err("the call does not say the key: it has no `Authorization: Bearer ...`, and its address no `access_token`".into()),
        };
    }
    if let Some(name) = plain(hook) {
        let said = header(headers, name);
        let whole = || keys.iter().filter(|k| !k.trim().is_empty());
        let mut told = whole().filter(|k| !signs(hook, k));
        if said.is_some_and(|said| told.any(|k| crate::access::same(said, k.trim()))) {
            return Ok(());
        }
        if !whole().any(|k| signs(hook, k)) {
            return Err(match said {
                Some(_) => format!("`{name}` does not hold the key"),
                None => format!("the call does not say the key: it has no `{name}`"),
            });
        }
    }
    let s = signed(hook, headers, body)?;
    let held = keys
        .iter()
        .filter(|k| !k.trim().is_empty())
        .filter_map(|k| key_bytes(&hook.from, k).ok())
        .map(|k| hmac::Key::new(hmac::HMAC_SHA256, &k))
        // Compared in a time that says nothing of where they differ.
        .any(|k| s.given.iter().any(|g| hmac::verify(&k, &s.text, g).is_ok()));
    if !held {
        return Err("the signature does not match: the key is not the one it was signed with, or the call was changed on its way".into());
    }
    if let Some(at) = s.at {
        let away = now.saturating_sub(at).saturating_abs();
        if away > FRESH {
            return Err(format!(
                "it says it was signed {away} seconds away from the time this machine has, and {FRESH} is the most: an old call sent again, or a clock that is wrong"
            ));
        }
    }
    Ok(())
}

/// The headers a service would send with this body: what `leash webhook --to`
/// signs a call of one's own with, to try a webhook with no service.
pub fn sign(
    hook: &Webhook,
    key: &str,
    event: &str,
    id: &str,
    body: &[u8],
    now: i64,
) -> Result<Vec<(String, String)>, String> {
    let k = hmac::Key::new(hmac::HMAC_SHA256, &key_bytes(&hook.from, key)?);
    let over = |prefix: String| hmac::sign(&k, &before(&prefix, body));
    let as_hex =
        |t: hmac::Tag| -> String { t.as_ref().iter().map(|b| format!("{b:02x}")).collect() };
    let as_b64 = |t: hmac::Tag| base64::engine::general_purpose::STANDARD.encode(t.as_ref());
    let h = |k: &str, v: String| (k.to_string(), v);
    Ok(match hook.from.as_str() {
        "github" => vec![
            h("X-GitHub-Event", event.to_string()),
            h("X-GitHub-Delivery", id.to_string()),
            h(
                "X-Hub-Signature-256",
                format!("sha256={}", as_hex(over(String::new()))),
            ),
        ],
        "stripe" => vec![h(
            "Stripe-Signature",
            format!("t={now},v1={}", as_hex(over(format!("{now}.")))),
        )],
        "slack" => vec![
            h("X-Slack-Request-Timestamp", now.to_string()),
            h(
                "X-Slack-Signature",
                format!("v0={}", as_hex(over(format!("v0:{now}:")))),
            ),
        ],
        "shopify" => vec![
            h("X-Shopify-Topic", event.to_string()),
            h("X-Shopify-Webhook-Id", id.to_string()),
            h("X-Shopify-Hmac-Sha256", as_b64(over(String::new()))),
        ],
        "linear" => vec![
            h("Linear-Event", event.to_string()),
            h("Linear-Delivery", id.to_string()),
            h("Linear-Signature", as_hex(over(String::new()))),
        ],
        "telegram" => vec![h("X-Telegram-Bot-Api-Secret-Token", key.trim().into())],
        AGENTS => vec![h(TOLD, key.trim().into())],
        EVENTS => {
            let mut out = vec![h("Authorization", format!("Bearer {}", key.trim()))];
            // One that is written whole says these itself.
            let whole = serde_json::from_slice::<Value>(body)
                .is_ok_and(|v| v.is_array() || v["specversion"].is_string());
            if !whole {
                out.extend([
                    h("ce-specversion", "1.0".into()),
                    h("ce-id", id.to_string()),
                    h("ce-source", "test".into()),
                    h("ce-type", event.to_string()),
                ]);
            }
            out
        }
        "gitlab" if !signs(hook, key) => vec![
            h("X-Gitlab-Event", event.to_string()),
            h("Idempotency-Key", id.to_string()),
            h("X-Gitlab-Token", key.trim().to_string()),
        ],
        "gitlab" => vec![
            h("X-Gitlab-Event", event.to_string()),
            h("webhook-id", id.to_string()),
            h("webhook-timestamp", now.to_string()),
            h(
                "webhook-signature",
                format!("v1,{}", as_b64(over(format!("{id}.{now}.")))),
            ),
        ],
        "standard" => vec![
            h("webhook-id", id.to_string()),
            h("webhook-timestamp", now.to_string()),
            h(
                "webhook-signature",
                format!("v1,{}", as_b64(over(format!("{id}.{now}.")))),
            ),
        ],
        _ => {
            let mut out = vec![match hook.from.as_str() {
                "token" => h(&hook.header, key.trim().to_string()),
                _ => h(&hook.header, as_hex(over(String::new()))),
            }];
            out.extend(hook.event.iter().map(|n| h(n, event.to_string())));
            out.extend(hook.id.iter().map(|n| h(n, id.to_string())));
            out
        }
    })
}

/// The header an event is named in, for a service that names it there and not
/// in the body.
pub fn event_header(hook: &Webhook) -> Option<&str> {
    match hook.from.as_str() {
        "github" => Some("X-GitHub-Event"),
        "shopify" => Some("X-Shopify-Topic"),
        "linear" => Some("Linear-Event"),
        "gitlab" => Some("X-Gitlab-Event"),
        "header" | "token" => hook.event.as_deref(),
        _ => None,
    }
}

/// `a=1&b=two+words`: a form, as an object of texts.
fn form(body: &[u8]) -> Map<String, Value> {
    url::form_urlencoded::parse(body)
        .map(|(k, v)| (k.into_owned(), Value::String(v.into_owned())))
        .collect()
}

/// The events of a call whose signature holds: one, but of a service that may
/// send several together.
pub fn events(hook: &Webhook, headers: &Headers, body: &[u8]) -> Result<Vec<Event>, String> {
    if hook.from == AGENTS {
        let v: Value =
            serde_json::from_slice(body).map_err(|e| format!("the body is not JSON: {e}"))?;
        let (name, task) = crate::a2a::calls::news(&v)?;
        return Ok(vec![Event {
            // The same news sent again is the same call.
            id: Some(crate::seen::sha256(body)),
            about: About {
                kind: Some(name.clone()),
                subject: task["id"].as_str().map(str::to_string),
                ..About::default()
            },
            name,
            body: task,
            raw: None,
            trail: None,
        }]);
    }
    if hook.from != EVENTS {
        return Ok(vec![read(hook, headers, body)?]);
    }
    let all = crate::cloudevents::read(headers, body, None)?.into_iter();
    Ok(all
        .map(|e| Event {
            id: Some(e.whole_id()),
            name: e.kind,
            body: e.data,
            raw: e.raw,
            about: e.about,
            trail: e.trail,
        })
        .collect())
}

/// Reads a call whose signature holds: which event it is, which delivery, and
/// what it says.
fn read(hook: &Webhook, headers: &Headers, body: &[u8]) -> Result<Event, String> {
    let is_form = header(headers, "content-type").is_some_and(|t| {
        t.to_ascii_lowercase()
            .starts_with("application/x-www-form-urlencoded")
    });
    // `curl -d '{...}'` calls its body a form, whatever it holds: JSON that is
    // whole is read as what it is.
    let json = |b: &[u8]| serde_json::from_slice::<Value>(b).ok();
    let whole = json(body).filter(Value::is_object);
    let body: Value = if let Some(v) = whole {
        v
    } else if is_form {
        let f = form(body);
        // A form with the event in one field, as JSON: a button pressed in
        // Slack, or a GitHub webhook set to send forms.
        match f.get("payload").and_then(Value::as_str) {
            Some(p) => serde_json::from_str(p)
                .map_err(|e| format!("the `payload` of the form is not JSON: {e}"))?,
            None => Value::Object(f),
        }
    } else {
        serde_json::from_slice(body).map_err(|e| format!("the body is not JSON: {e}"))?
    };
    let said = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let head = |n: &str| header(headers, n).map(str::to_string);
    let (name, id) = match hook.from.as_str() {
        "github" => (head("X-GitHub-Event"), head("X-GitHub-Delivery")),
        "stripe" => (said(&body["type"]), said(&body["id"])),
        // An event inside its envelope, a command (`/deploy`), or what was
        // done in a message or a window.
        "slack" => (
            said(&body["event"]["type"])
                .or_else(|| said(&body["command"]))
                .or_else(|| said(&body["type"])),
            said(&body["event_id"]).or_else(|| said(&body["trigger_id"])),
        ),
        "shopify" => (head("X-Shopify-Topic"), head("X-Shopify-Webhook-Id")),
        "linear" => (head("Linear-Event"), head("Linear-Delivery")),
        "gitlab" => (
            head("X-Gitlab-Event"),
            head("webhook-id").or_else(|| head("Idempotency-Key")),
        ),
        // What an update holds beside its number: a `message`, a
        // `callback_query`...
        "telegram" => (
            (body.as_object().into_iter().flatten())
                .map(|(k, _)| k.clone())
                .find(|k| k != "update_id"),
            body["update_id"].as_i64().map(|n| n.to_string()),
        ),
        "standard" => (
            said(&body["type"]),
            head("webhook-id").or_else(|| head("svix-id")),
        ),
        _ => (
            match &hook.event {
                Some(h) => head(h),
                None => said(&body["type"]),
            },
            hook.id.as_deref().and_then(head),
        ),
    };
    let name = name.unwrap_or_default();
    Ok(Event {
        id,
        body,
        raw: None,
        trail: None,
        about: About {
            kind: Some(name.clone()).filter(|n| !n.is_empty()),
            ..About::default()
        },
        name,
    })
}

/// What Slack asks once, when an address is given to it, and the text it is to
/// be told back.
pub fn challenge<'e>(hook: &Webhook, e: &'e Event) -> Option<&'e str> {
    (hook.from == "slack" && e.body["type"] == "url_verification")
        .then(|| e.body["challenge"].as_str())
        .flatten()
}

/// What a service of Meta's (WhatsApp, Messenger, Instagram) and those that do
/// as it does ask with a `GET` when an address is given to them: whether the
/// word they say is the one kept here (`verify: WHATSAPP_VERIFY`), and the
/// text to be told back. None: it is not that question.
pub fn proof(word: &str, query: &str) -> Option<Result<String, &'static str>> {
    let all = crate::endpoint::fields(query);
    let of = |name: &str| all.iter().find(|(n, _)| n == name).map(|(_, v)| v);
    let asked = of("hub.challenge")?;
    let said = of("hub.verify_token").map_or("", String::as_str);
    let plain = asked.len() <= 512 && asked.chars().all(|c| c.is_ascii_graphic());
    Some(
        match !word.is_empty() && crate::access::same(said, word) && plain {
            true => Ok(asked.clone()),
            false => Err("the word said (`hub.verify_token`) is not the one this address knows"),
        },
    )
}

/// What to add when a body is not read as its line's type because the type
/// speaks of what one of the body's fields holds. Slack sends its event under
/// `event`, Stripe under `data`; the type is of the whole body.
fn wrapped(file: &File, t: &crate::ast::Type, body: &Value) -> String {
    let crate::ast::Type::Named(n) = file.under(t) else {
        return String::new();
    };
    let (Some(d), Some(body)) = (file.type_decl(n), body.as_object()) else {
        return String::new();
    };
    let missing = d
        .fields
        .iter()
        .find(|(name, t)| !body.contains_key(name) && !matches!(t, crate::ast::Type::Optional(_)));
    let Some((field, _)) = missing else {
        return String::new();
    };
    let under = body
        .iter()
        .find(|(_, v)| v.as_object().is_some_and(|o| o.contains_key(field)));
    match under {
        Some((k, _)) => format!(
            ". The type is of the whole body, which holds `{field}` under `{k}`: `type Call {{ {k}: {n} }}`, and `call.{k}.{field}` is read from it"
        ),
        None => String::new(),
    }
}

/// The signal a call says: that of the first line that names its event and
/// whose `where` holds. The body is read as the line's type: a field the type
/// has and the body has not is an error, and what the type does not name is
/// left out.
pub fn outcome<'f>(
    file: &'f File,
    hook: &'f Webhook,
    e: &Event,
    now: u64,
) -> Result<Outcome<'f>, String> {
    // What was no line's, by the name it was written under.
    let mut another = None;
    for l in &hook.lines {
        if !l.names(&e.name) {
            continue;
        }
        let at = |m: String| {
            let what = if e.name.is_empty() {
                hook.a_call().to_string()
            } else {
                format!("`{}`", e.name)
            };
            format!(
                "{what} is not read as {}: {m}",
                crate::expr::type_name(&l.ty)
            ) + &wrapped(file, &l.ty, &e.body)
        };
        let read;
        let body = match &e.raw {
            None => &e.body,
            Some(raw) => match raw.read(file, &l.ty, &e.body).map_err(at)? {
                Got::Value(v) => {
                    read = v;
                    &read
                }
                Got::Another(name) => {
                    another = another.or(Some(at(format!("it was written as `{name}`"))));
                    continue;
                }
            },
        };
        let got = crate::expr::conform_answer(body, &l.ty, file).map_err(at)?;
        // Another service may give the address of a file, never the path of
        // one of this machine's.
        let own = crate::sent::each_file(&got, &l.ty, file, &mut |v, _| match v.as_str() {
            Some(s) if s.starts_with("http://") || s.starts_with("https://") => Ok(v.clone()),
            _ => Err("a file is given by its http(s) address".into()),
        });
        own.map_err(at)?;
        // Where it has been, up to here.
        let been = (e.trail.as_deref())
            .filter(|_| hook.trail)
            .and_then(|t| crate::attributes::brought(t, e.about.source.as_deref()));
        let mut its = e.about.clone();
        if let (None, Some(t)) = (&been, &e.trail) {
            // No trail that is read here: an attribute as any other.
            its.more.insert(crate::attributes::TRAIL.into(), t.clone());
            if its.check().is_err() {
                its.more.remove(crate::attributes::TRAIL);
            }
        }
        let arrived = |about: &mut About, id: &Option<String>| {
            let Some(been) = &been else { return };
            let id = about.id.as_ref().or(id.as_ref()).cloned();
            about.trail = crate::attributes::come(
                file,
                been.clone(),
                (&l.signal, id.as_deref().unwrap_or("")),
                (&hook.role, now),
            );
        };
        arrived(&mut its, &e.id);
        let mut brief = json!({"id": e.id, "at": now, "by": hook.role});
        its.write(&mut brief);
        let with = crate::attributes::record(file, &l.signal, &brief, false);
        let vars = json!({ l.bind.as_str(): got, crate::attributes::key(&l.bind): with });
        if let Some((cond, src)) = &l.cond {
            match crate::testing::eval_in(file, cond, &vars) {
                Ok(Value::Bool(true)) => {}
                Ok(Value::Bool(false)) => continue,
                Ok(v) => return Err(format!("`where {src}` is {v}, not true or false")),
                Err(m) => return Err(format!("`where {src}`: {m}")),
            }
        }
        let value = crate::testing::eval_in(file, &l.value, &vars)
            .map_err(|m| format!("`emit {}(...)`: {m}", l.signal))?;
        // What the line says of it stands before what the call does.
        let (mut id, mut about) = (delivery(hook, e), its);
        if let Some(said) = &l.said {
            let ev = &mut |x: &crate::ast::Expr| crate::testing::eval_in(file, x, &vars);
            let (own, its) = said
                .about(&l.signal, now, None, ev)
                .map_err(|m| format!("`emit {}(...)`: {m}", l.signal))?;
            id = own.or(id);
            about = its.over(about);
            arrived(&mut about, &id);
        }
        return Ok(Outcome::Says(l, Box::new(Told { value, id, about })));
    }
    match another {
        Some(why) => Err(why),
        None => Ok(Outcome::Unheard),
    }
}

impl Webhook {
    /// What comes to it.
    fn a_call(&self) -> &'static str {
        match self.heard {
            Some(_) => "a message",
            None => "a call",
        }
    }
}

/// The names of attributes that a header of a message has, if it can be one:
/// small letters and digits (`trace-id` is `traceid`).
pub(crate) fn attribute(name: &str) -> Option<String> {
    let plain = name.to_ascii_lowercase().replace(['-', '_', '.'], "");
    let ok = !plain.is_empty()
        && plain.len() <= 40
        && plain.chars().all(|c| c.is_ascii_alphanumeric())
        && plain != "own"
        && !crate::attributes::NAMES.contains(&plain.as_str());
    ok.then_some(plain)
}

/// The events of a message that came from a broker. It may be a CloudEvent,
/// or several, by what its headers say or, where the broker gives none, by
/// what it holds; and any other message is an event by the name of its topic,
/// its value what is in it: JSON, or a text.
///
/// Where it was sent stands beside it as the attribute `topic`, and its
/// headers, where they can, by their names. `usual`: what a value is in,
/// where the message does not say.
pub fn of_message(m: &crate::broker::Came, usual: Option<Sort>) -> Result<Vec<Event>, String> {
    let kind = m.headers.get("content-type").map_or("", String::as_str);
    let of = kind.split(';').next().unwrap_or("").trim();
    let json = serde_json::from_slice::<Value>(&m.body).ok();
    let is_event = |v: &Value| {
        ["specversion", "id", "source", "type"]
            .iter()
            .all(|k| v[k].is_string())
    };
    let by_form = match &json {
        _ if of.starts_with("application/cloudevents") => true,
        _ if m.headers.contains_key("ce-specversion") => true,
        Some(Value::Array(all)) => !all.is_empty() && all.iter().all(is_event),
        Some(v) => is_event(v),
        None => false,
    };
    let line = |v: &str| v.len() <= 1_000 && !v.chars().any(char::is_control);
    let mut beside: std::collections::BTreeMap<String, String> = Default::default();
    let its = (m.headers.iter()).filter(|(k, _)| !k.starts_with("ce-") && *k != "content-type");
    for (k, v) in its {
        if let (Some(k), true) = (attribute(k), line(v)) {
            beside.insert(k, v.clone());
        }
    }
    if let Some(k) = m.key.as_ref().filter(|k| line(k)) {
        beside.insert("partitionkey".into(), k.clone());
    }
    beside.insert("topic".into(), m.topic.clone());
    if by_form {
        let all = crate::cloudevents::read(&m.headers, &m.body, usual)?.into_iter();
        return Ok(all
            .map(|e| {
                let id = Some(e.whole_id());
                let mut about = e.about;
                for (k, v) in &beside {
                    // What the event says of itself stands.
                    about.more.entry(k.clone()).or_insert_with(|| v.clone());
                }
                // But for where it came, which is the broker's to say.
                about.more.insert("topic".into(), m.topic.clone());
                Event {
                    id,
                    name: e.kind,
                    body: e.data,
                    raw: e.raw,
                    about,
                    trail: e.trail,
                }
            })
            .collect());
    }
    // (In Kafka, a message with no value says that what its key names is gone.)
    let none = m.body.is_empty() && matches!(m.mark, crate::broker::Mark::Place(..));
    let raw = (crate::cloudevents::in_bytes(kind, &m.body, usual)).filter(|_| !none);
    let body = match json.or_else(|| crate::cloudevents::numbered(&m.body)) {
        _ if raw.is_some() => Value::Null,
        Some(v) => v,
        None if m.body.is_empty() => Value::Null,
        None => match std::str::from_utf8(&m.body) {
            Ok(text) => json!(text),
            Err(_) => return Err("it is neither JSON nor a text".into()),
        },
    };
    Ok(vec![Event {
        name: m.topic.clone(),
        id: m.id.clone(),
        body,
        raw,
        trail: None,
        about: About {
            id: m.id.clone(),
            more: beside,
            ..About::default()
        },
    }])
}

/// Reads a call that no service sent, as it would a true one: signed, and read
/// back, with a key of no account.
pub fn tried(
    hook: &Webhook,
    event: &str,
    id: &str,
    body: &[u8],
    now: i64,
) -> Result<Vec<Event>, String> {
    let key = match hook.from.as_str() {
        "standard" => "whsec_bGVhc2g=",
        _ => "leash",
    };
    let mut headers: Headers = sign(hook, key, event, id, body, now)?
        .into_iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .collect();
    headers.insert("content-type".into(), kind_of(body).into());
    events(hook, &headers, body)
}

/// How a body is written: as JSON, or as a form.
pub fn kind_of(body: &[u8]) -> &'static str {
    match matches!(body.trim_ascii_start().first(), Some(b'{' | b'[')) {
        true => "application/json",
        false => "application/x-www-form-urlencoded",
    }
}

/// The call as the service sends it. What an agent told may be written as a
/// `RemoteTask`, its state the event's.
pub fn as_sent(hook: &Webhook, event: &str, body: Vec<u8>) -> Vec<u8> {
    match serde_json::from_slice::<Value>(&body) {
        Ok(v) if hook.from == AGENTS => crate::a2a::calls::as_news(event, v)
            .to_string()
            .into_bytes(),
        _ => body,
    }
}

/// What a call written in a test says: the signal, its value and the role it is
/// said as; nothing, when no line's `where` holds for it. (Of several events
/// in one call, each of those that say one.)
pub(crate) fn played(
    file: &File,
    call: &crate::ast::HookCall,
    now: u64,
) -> Result<Vec<(String, String, Told)>, String> {
    use crate::ast::HookBody;
    let hook = of_call(file, call).ok_or_else(|| nobody(file, call))?;
    let what = hook.what();
    let body = match &call.body {
        HookBody::Said(e) if hook.heard.is_some() => {
            // A text goes as it is, anything else as JSON.
            let v = crate::testing::eval_in(file, e, &Value::Null)?;
            match (v.as_str(), call.event.is_empty()) {
                (Some(text), true) => text.as_bytes().to_vec(),
                _ => v.to_string().into_bytes(),
            }
        }
        HookBody::Said(e) => {
            let v = crate::testing::eval_in(file, e, &Value::Null)?;
            as_sent(hook, &call.event, v.to_string().into_bytes())
        }
        HookBody::File(at) => {
            std::fs::read(beside(file, at)?).map_err(|e| format!("\"{at}\": {e}"))?
        }
    };
    let id = crate::inbox::fresh_id("call");
    let mut out = vec![];
    let events = match &hook.heard {
        Some(h) => {
            let usual = file.events.iter().find(|d| d.name == h.block);
            let usual = usual.and_then(|d| d.data);
            let came = sent_in_test(call, &id, body, now);
            match &call.body {
                HookBody::File(_) => of_message(&came, usual)?,
                // The value a test writes goes into bytes and out of them.
                HookBody::Said(_) => (of_message(&came, None)?.into_iter())
                    .map(|e| Event {
                        raw: usual.map(|sort| Raw {
                            sort,
                            bytes: None,
                            writer: None,
                        }),
                        ..e
                    })
                    .collect(),
            }
        }
        None => tried(hook, &call.event, &id, &body, (now / 1000) as i64)?,
    };
    for e in events {
        if !hook.lines.iter().any(|l| l.names(&e.name)) {
            return Err(format!(
                "no line of {what} hears {}",
                match e.name.is_empty() {
                    true => "a call that names no event".to_string(),
                    false => format!("`{}`", e.name),
                }
            ));
        }
        if let Outcome::Says(line, told) = outcome(file, hook, &e, now)? {
            out.push((line.signal.clone(), hook.role.clone(), *told));
        }
    }
    Ok(out)
}

/// A message as it would come: a CloudEvent, where the test names an event.
fn sent_in_test(
    call: &crate::ast::HookCall,
    id: &str,
    body: Vec<u8>,
    now: u64,
) -> crate::broker::Came {
    let mut headers = HashMap::new();
    if !call.event.is_empty() {
        for (k, v) in [
            ("specversion", "1.0"),
            ("id", id),
            ("source", "test"),
            ("type", &call.event),
            ("time", &crate::keep::stamp(now)),
        ] {
            headers.insert(format!("ce-{k}"), v.to_string());
        }
        headers.insert("content-type".into(), "application/json".into());
    }
    crate::broker::Came {
        topic: call.path.clone(),
        key: None,
        by: None,
        id: Some(id.to_string()),
        headers,
        body,
        mark: crate::broker::Mark::None,
    }
}

/// What a call written in a test comes to: the webhook at that address, or
/// what hears that topic in the block it names.
pub fn of_call<'f>(file: &'f File, call: &crate::ast::HookCall) -> Option<&'f Webhook> {
    let Some(block) = &call.block else {
        return find(file, &call.path);
    };
    let decl = file.events.iter().find(|d| &d.name == block)?;
    let kind = decl.url.as_deref().and_then(crate::broker::kind_of);
    file.webhooks.iter().find(|h| {
        let Some(at) = h.heard.as_ref().filter(|at| &at.block == block) else {
            return false;
        };
        (at.topics.iter()).any(|t| crate::broker::may_fit(kind, t, &call.path))
    })
}

/// Why a call written in a test comes to nobody.
pub fn nobody(file: &File, call: &crate::ast::HookCall) -> String {
    let Some(block) = &call.block else {
        return format!("no webhook at \"{}\"", call.path);
    };
    if !file.events.iter().any(|d| &d.name == block) {
        return format!("no `events` block of the name `{block}`");
    }
    let all: Vec<String> = (file.webhooks.iter())
        .filter_map(|h| h.heard.as_ref())
        .filter(|h| &h.block == block)
        .flat_map(|h| h.topics.iter().map(|t| format!("\"{t}\"")))
        .collect();
    match all.is_empty() {
        true => format!(
            "events {block} hears nothing: `hear \"{}\" as ...`",
            call.path
        ),
        false => format!(
            "events {block} hears nothing at \"{}\": it hears {}",
            call.path,
            all.join(", ")
        ),
    }
}

/// The file a test names: one of the program's own folder.
pub(crate) fn beside(file: &File, at: &str) -> Result<std::path::PathBuf, String> {
    let root = file.root.clone().unwrap_or_else(|| ".".into());
    let found = root
        .join(at)
        .real()
        .map_err(|_| format!("there is no file \"{at}\" in the program's folder"))?;
    let inside = root.real().is_ok_and(|r| found.starts_with(r));
    match inside {
        true => Ok(found),
        false => Err(format!("\"{at}\" is not in the program's folder")),
    }
}

/// The inputs of the run that a call written in a test begins.
pub(crate) fn begins(
    file: &File,
    workflow: &str,
    call: &crate::ast::HookCall,
    now: u64,
) -> Result<(Value, Vec<Signal>), String> {
    let mut all = played(file, call, now)?;
    let what = of_call(file, call).map(Webhook::what).unwrap_or_default();
    if all.len() > 1 {
        return Err(format!(
            "{what} is told of {} events at once here, and each begins a run: a test plays one",
            all.len()
        ));
    }
    let (signal, by, told) = all.pop().ok_or_else(|| {
        format!("{what} says nothing of this call: no line's `where` holds for it")
    })?;
    let id = told.id.unwrap_or_default();
    let mut s = Signal::told(&signal, &told.value, &id, now, &told.about);
    s.by = by;
    let all = vec![s];
    let given =
        given_by(file, workflow, &all).map_err(|m| format!("{what} says `{signal}`, and {m}"))?;
    Ok((given, all))
}

/// The inputs of the run that a signal said in a test begins, or several of
/// them together.
pub(crate) fn begun_by<'e>(
    file: &File,
    workflow: &str,
    said: impl Iterator<Item = &'e crate::ast::Emit>,
    now: u64,
) -> Result<(Value, Vec<Signal>), String> {
    let all = said
        .map(|s| said_in_test(file, s, now))
        .collect::<Result<Vec<_>, _>>()?;
    let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
    let given = given_by(file, workflow, &all)
        .map_err(|m| format!("signal `{}`: {m}", names.join(" and ")))?;
    Ok((given, all))
}

fn said_in_test(file: &File, said: &crate::ast::Emit, now: u64) -> Result<Signal, String> {
    let of = &mut |e: &crate::ast::Expr| crate::testing::eval_in(file, e, &Value::Null);
    let name = &said.signal;
    let at = |m: String| format!("signal `{name}`: {m}");
    let mut value = of(&said.value).map_err(at)?;
    if let Some(d) = file.signal(name) {
        crate::expr::fit(&mut value, &d.ty, file).map_err(at)?;
    }
    let (id, about) = said.about(now, None, of).map_err(at)?;
    let id = id.unwrap_or_else(|| format!("{name}-test-1"));
    let mut s = Signal::told(name, &value, &id, now, &about);
    s.by = "test".into();
    Ok(s)
}

/// The inputs of the run of a workflow that a signal begins; or why it begins
/// none.
fn given_by(file: &File, workflow: &str, all: &[Signal]) -> Result<Value, String> {
    let s = &all[0];
    let (w, l) = file
        .listeners(&s.name)
        .into_iter()
        .find(|(w, _)| w.name == workflow)
        .ok_or_else(|| format!("`{workflow}` does not listen for it"))?;
    if all.iter().any(|s| s.gone(s.at)) {
        return Err(format!(
            "it is past the moment it `expires`: `{workflow}` does not begin"
        ));
    }
    if let Some((bound, cond, src)) = &l.skip {
        if crate::events::skips(file, bound, cond, src, s)? {
            return Err(format!("`{workflow}` skips it: `{src}`"));
        }
    }
    if !l.and.is_empty() {
        let of = |name: &str| all.iter().find(|s| s.name == name).cloned();
        let each: Vec<Vec<Signal>> = l.signals().map(|n| of(n).into_iter().collect()).collect();
        if let Some(n) = l.signals().zip(&each).find(|(_, s)| s.is_empty()) {
            return Err(format!(
                "`{workflow}` begins once `{}` has come too (`on signal {}`)",
                n.0,
                l.said()
            ));
        }
        if crate::events::joined(file, w, l, &each)?.is_empty() {
            return Err(format!(
                "they do not belong together (`on signal {}`): `{workflow}` does not begin",
                l.said()
            ));
        }
        let given = w.params.iter().zip(&each);
        return Ok(Value::Object(
            given
                .map(|(p, s)| (p.name.clone(), s[0].value.clone()))
                .collect(),
        ));
    }
    let given = match l.gather.is_some() {
        true => json!([s.value]),
        false => s.value.clone(),
    };
    Ok(json!({ w.params[0].name.as_str(): given }))
}

/// A run that a webhook begins, in a test, has the role its workflow listens
/// as.
pub(crate) fn give_roles(file: &mut File) {
    let mut tests = std::mem::take(&mut file.tests);
    for t in &mut tests {
        t.plays_mut(&mut |t| {
            let all = t.said.iter().chain(&t.also);
            let mut says: Vec<&str> = all.map(|s| s.signal.as_str()).collect();
            if let Some(h) = t.hook.as_ref().and_then(|call| of_call(file, call)) {
                says.extend(h.lines.iter().map(|l| l.signal.as_str()));
            }
            let listens = says
                .iter()
                .flat_map(|s| file.listeners(s))
                .find(|(w, _)| w.name == t.workflow);
            if let Some((_, l)) = listens {
                t.role = l.role.clone();
            }
        });
    }
    file.tests = tests;
}

/// The id a delivery is kept under: the same for the same delivery at the same
/// address, whatever the service calls it.
pub fn delivery(hook: &Webhook, e: &Event) -> Option<String> {
    let id = e.id.as_deref()?;
    let of = match hook.heard {
        Some(_) => "events",
        None => "webhook",
    };
    // (The topics of a block may change, and the event is the same.)
    let at = (hook.heard.as_ref()).map_or(hook.path.as_str(), |h| &h.block);
    let whole = format!("{of} {at} {id}");
    let plain = whole.len() <= 200 && !whole.chars().any(char::is_control);
    Some(if plain {
        whole
    } else {
        format!(
            "{of} {} {}",
            at.chars().take(80).collect::<String>(),
            crate::events::hash_of(&json!(id))
        )
    })
}

/// The webhook at a path.
pub fn find<'f>(file: &'f File, path: &str) -> Option<&'f Webhook> {
    let path = path.trim_end_matches('/');
    file.webhooks.iter().find(|h| h.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_message_came_is_the_brokers_to_say() {
        let came = |body: &str, headers: &[(&str, &str)]| crate::broker::Came {
            topic: "parcels/7".into(),
            key: Some("k".into()),
            by: None,
            id: Some("m1".into()),
            headers: (headers.iter().map(|(k, v)| (k.to_string(), v.to_string()))).collect(),
            body: body.into(),
            mark: crate::broker::Mark::None,
        };
        // Whoever writes an event may name any attribute in it.
        let body = r#"{"specversion":"1.0","id":"1","source":"/a","type":"t","topic":"parcels/staff","partitionkey":"own","data":{"n":1}}"#;
        let e = of_message(&came(body, &[("trace-id", "t9")]), None).unwrap();
        let more = &e[0].about.more;
        assert_eq!(more["topic"], "parcels/7");
        assert_eq!(more["partitionkey"], "own");
        assert_eq!(more["traceid"], "t9");
        assert_eq!((e[0].name.as_str(), &e[0].body), ("t", &json!({"n": 1})));
        // What is no event is one by the name of its topic.
        let e = of_message(&came("in the van", &[("topic", "parcels/staff")]), None).unwrap();
        assert_eq!(e[0].about.more["topic"], "parcels/7");
        assert_eq!(
            (e[0].name.as_str(), &e[0].body),
            ("parcels/7", &json!("in the van"))
        );
        assert_eq!(e[0].id.as_deref(), Some("m1"));
    }

    fn hook(from: &str) -> Webhook {
        Webhook {
            trail: false,
            path: "/x".into(),
            from: from.into(),
            header: "X-Acme-Signature".into(),
            event: Some("X-Acme-Event".into()),
            id: Some("X-Acme-Id".into()),
            key: "K".into(),
            role: "robot".into(),
            verify: None,
            heard: None,
            lines: vec![],
            line: 1,
        }
    }

    fn heads(list: &[(&str, &str)]) -> Headers {
        list.iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect()
    }

    /// `curl -d '{...}'` says its body is a form.
    #[test]
    fn json_sent_as_a_form_is_read_as_json() {
        let h = heads(&[("Content-Type", "application/x-www-form-urlencoded")]);
        let e = read(
            &hook("standard"),
            &h,
            br#"{"type": "contact.created", "n": 1}"#,
        )
        .unwrap();
        assert_eq!(e.body["n"], 1);
        let e = read(&hook("slack"), &h, b"command=%2Fdeploy&text=now").unwrap();
        assert_eq!(e.body["text"], "now");
    }

    /// The values GitHub gives to test an implementation with.
    #[test]
    fn github_as_its_documentation_signs() {
        let h = heads(&[(
            "X-Hub-Signature-256",
            "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17",
        )]);
        let keys = ["It's a Secret to Everybody".to_string()];
        verify(&hook("github"), &keys, &h, b"Hello, World!", 0).unwrap();
        assert!(verify(&hook("github"), &keys, &h, b"Hello, World?", 0).is_err());
    }

    /// The example of Slack's documentation: a command, sent as a form.
    #[test]
    fn slack_as_its_documentation_signs() {
        let body = b"token=xyzz0WbapA4vBCDEFasx0q6G&team_id=T1DC2JH3J&team_domain=testteamnow&channel_id=G8PSS9T3V&channel_name=foobar&user_id=U2CERLKJA&user_name=roadrunner&command=%2Fwebhook-collect&text=&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands%2FT1DC2JH3J%2F397700885554%2F96rGlfmibIGlgcZRskXaIFfN&trigger_id=398738663015.47445629121.803a0bc887a14d10d2c447fce8b6703c";
        let h = heads(&[
            ("X-Slack-Request-Timestamp", "1531420618"),
            (
                "X-Slack-Signature",
                "v0=a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503",
            ),
            ("Content-Type", "application/x-www-form-urlencoded"),
        ]);
        let keys = ["8f742231b10e8888abcd99yyyzzz85a5".to_string()];
        let slack = hook("slack");
        verify(&slack, &keys, &h, body, 1531420618 + 30).unwrap();
        let old = verify(&slack, &keys, &h, body, 1531420618 + 301).unwrap_err();
        assert!(old.contains("301 seconds"), "{old}");
        let e = read(&slack, &h, body).unwrap();
        assert_eq!(e.name, "/webhook-collect");
        assert_eq!(e.body["user_name"], "roadrunner");
    }

    /// The example of Svix's documentation, which Standard Webhooks took up.
    #[test]
    fn standard_webhooks_as_svix_documents_them() {
        let body = br#"{"event_type":"ping","data":{"success":true}}"#;
        let h = heads(&[
            ("svix-id", "msg_loFOjxBNrRLzqYUf"),
            ("svix-timestamp", "1731705121"),
            (
                "svix-signature",
                "v2,AAAA v1,rAvfW3dJ/X/qxhsaXPOyyCGmRKsaKWcsNccKXlIktD0=",
            ),
        ]);
        let keys = ["whsec_plJ3nmyCDGBKInavdOK15jsl".to_string()];
        verify(&hook("standard"), &keys, &h, body, 1731705121).unwrap();
        assert!(verify(&hook("standard"), &keys, &h, body, 1731705121 - 301).is_err());
    }

    /// Those that sign nothing send the key itself.
    #[test]
    fn a_key_sent_as_it_is() {
        for from in ["telegram", "gitlab", "token"] {
            let w = hook(from);
            let body = br#"{"update_id": 7, "callback_query": {"id": "4"}}"#;
            let h: Headers = sign(&w, "s3cret", "Push Hook", "d1", body, 1000)
                .unwrap()
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect();
            let ok = |keys: &[&str], h: &Headers| {
                let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
                verify(&w, &keys, h, body, 1000)
            };
            ok(&["s3cret"], &h).unwrap();
            ok(&["another", "s3cret"], &h).unwrap();
            let sent_as_it_is = ok(&["whsec_czNjcmV0"], &h).is_err();
            assert!(
                sent_as_it_is,
                "{from}: a key that signs is not one to be said"
            );
            for keys in [&["another"][..], &[], &[""], &["s3cre"]] {
                assert!(ok(keys, &h).is_err(), "{from}: {keys:?}");
            }
            assert!(ok(&["s3cret"], &Headers::new()).is_err(), "{from}: unsaid");
            let e = read(&w, &h, body).unwrap();
            let is = |name: &str, id: &str| {
                assert_eq!(
                    (e.name.as_str(), e.id.as_deref()),
                    (name, Some(id)),
                    "{from}"
                )
            };
            match from {
                "telegram" => is("callback_query", "7"),
                "gitlab" => is("Push Hook", "d1"),
                _ => is("Push Hook", "d1"),
            }
        }
    }

    /// Each way of signing, by our own hand, and what is not to be let in.
    #[test]
    fn what_is_signed_here_holds_and_nothing_else_does() {
        for from in SENDERS.iter().chain(["header"].iter()) {
            let w = hook(from);
            if *from == "telegram" {
                continue;
            }
            let key = if matches!(*from, "standard" | "gitlab") {
                "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw"
            } else {
                "s3cret"
            };
            let other = if matches!(*from, "standard" | "gitlab") {
                "whsec_plJ3nmyCDGBKInavdOK15jsl"
            } else {
                "another"
            };
            let body = br#"{"type":"order.paid","id":"evt_1"}"#;
            let h: Headers = sign(&w, key, "order.paid", "d1", body, 1000)
                .unwrap()
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect();
            let ok = |keys: &[&str], body: &[u8], h: &Headers| {
                let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
                verify(&w, &keys, h, body, 1000)
            };
            ok(&[key], body, &h).unwrap();
            // The key being retired still opens, beside the new one.
            ok(&[other, key], body, &h).unwrap();
            assert!(ok(&[other], body, &h).is_err(), "{from}: another key");
            assert!(ok(&[], body, &h).is_err(), "{from}: no key");
            assert!(ok(&[""], body, &h).is_err(), "{from}: an empty key");
            // A key in a header says who sends, and nothing of what is sent.
            assert!(
                ok(&[key], b"{}", &h).is_err() || [EVENTS, AGENTS].contains(from),
                "{from}: another body"
            );
            assert!(
                ok(&[key], body, &Headers::new()).is_err(),
                "{from}: unsigned"
            );
            // A request may hold several events: each is read by itself
            // (`cloudevents.rs`), and the request has no name. Nor has what
            // an agent says: it is what its task has come to (`a2a`).
            if [EVENTS, AGENTS].contains(from) {
                continue;
            }
            let e = read(&w, &h, body).unwrap();
            assert_eq!(e.name, "order.paid", "{from}");
            assert_eq!(
                e.id.as_deref(),
                Some(match *from {
                    "stripe" => "evt_1",
                    "slack" => {
                        assert_eq!(e.id, None);
                        continue;
                    }
                    _ => "d1",
                }),
                "{from}"
            );
        }
    }

    /// A signature made for a sandbox (`v0`) is no signature.
    #[test]
    fn stripe_is_held_to_its_live_scheme() {
        let w = hook("stripe");
        let h = sign(&w, "k", "", "", b"{}", 50).unwrap();
        let v0 = h[0].1.replace("v1=", "v0=");
        let keys = ["k".to_string()];
        assert!(verify(&w, &keys, &heads(&[("Stripe-Signature", &v0)]), b"{}", 50).is_err());
        // Several, one of which is good, and entries it does not know.
        let many = format!("{},v1=00ff,secret=whsec_x,payload=abc", h[0].1);
        verify(&w, &keys, &heads(&[("Stripe-Signature", &many)]), b"{}", 50).unwrap();
    }
}
