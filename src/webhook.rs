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
use base64::Engine as _;
use ring::hmac;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// The services whose way of signing is known by name.
pub const SENDERS: [&str; 8] = [
    "github", "stripe", "slack", "shopify", "linear", "gitlab", "telegram", "standard",
];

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
}

/// What a call comes to.
#[derive(Debug)]
pub enum Outcome<'f> {
    /// It says a signal, with this value.
    Says(&'f Heard, Value),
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

/// Reads a call whose signature holds: which event it is, which delivery, and
/// what it says.
pub fn read(hook: &Webhook, headers: &Headers, body: &[u8]) -> Result<Event, String> {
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
    Ok(Event {
        name: name.unwrap_or_default(),
        id,
        body,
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
    let crate::ast::Type::Named(n) = t else {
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
pub fn outcome<'f>(file: &'f File, hook: &'f Webhook, e: &Event) -> Result<Outcome<'f>, String> {
    for l in &hook.lines {
        if !l.names(&e.name) {
            continue;
        }
        let at = |m: String| {
            let what = if e.name.is_empty() {
                "a call".to_string()
            } else {
                format!("`{}`", e.name)
            };
            format!(
                "{what} is not read as {}: {m}",
                crate::expr::type_name(&l.ty)
            ) + &wrapped(file, &l.ty, &e.body)
        };
        let got = crate::expr::conform_answer(&e.body, &l.ty, file).map_err(at)?;
        // Another service may give the address of a file, never the path of
        // one of this machine's.
        let own = crate::sent::each_file(&got, &l.ty, file, &mut |v, _| match v.as_str() {
            Some(s) if s.starts_with("http://") || s.starts_with("https://") => Ok(v.clone()),
            _ => Err("a file is given by its http(s) address".into()),
        });
        own.map_err(at)?;
        let vars = json!({ l.bind.as_str(): got });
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
        return Ok(Outcome::Says(l, value));
    }
    Ok(Outcome::Unheard)
}

/// Reads a call that no service sent, as it would a true one: signed, and read
/// back, with a key of no account.
pub fn tried(
    hook: &Webhook,
    event: &str,
    id: &str,
    body: &[u8],
    now: i64,
) -> Result<Event, String> {
    let key = match hook.from.as_str() {
        "standard" => "whsec_bGVhc2g=",
        _ => "leash",
    };
    let mut headers: Headers = sign(hook, key, event, id, body, now)?
        .into_iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .collect();
    headers.insert("content-type".into(), kind_of(body).into());
    read(hook, &headers, body)
}

/// How a body is written: as JSON, or as a form.
pub fn kind_of(body: &[u8]) -> &'static str {
    match body.trim_ascii_start().starts_with(b"{") {
        true => "application/json",
        false => "application/x-www-form-urlencoded",
    }
}

/// What a call written in a test says: the signal, its value and the role it is
/// said as; nothing, when no line's `where` holds for it.
pub(crate) fn played(
    file: &File,
    call: &crate::ast::HookCall,
    now: u64,
) -> Result<Option<(String, Value, String)>, String> {
    use crate::ast::HookBody;
    let path = &call.path;
    let hook = find(file, path).ok_or_else(|| format!("no webhook at \"{path}\""))?;
    let body = match &call.body {
        HookBody::Said(e) => crate::testing::eval_in(file, e, &Value::Null)?
            .to_string()
            .into_bytes(),
        HookBody::File(at) => {
            std::fs::read(beside(file, at)?).map_err(|e| format!("\"{at}\": {e}"))?
        }
    };
    let id = crate::inbox::fresh_id("call");
    let e = tried(hook, &call.event, &id, &body, (now / 1000) as i64)?;
    if !hook.lines.iter().any(|l| l.names(&e.name)) {
        return Err(format!(
            "no line of webhook \"{path}\" hears {}",
            match e.name.is_empty() {
                true => "a call that names no event".to_string(),
                false => format!("`{}`", e.name),
            }
        ));
    }
    Ok(match outcome(file, hook, &e)? {
        Outcome::Says(line, value) => Some((line.signal.clone(), value, hook.role.clone())),
        Outcome::Unheard => None,
    })
}

/// The file a test names: one of the program's own folder.
pub(crate) fn beside(file: &File, at: &str) -> Result<std::path::PathBuf, String> {
    let root = file.root.clone().unwrap_or_else(|| ".".into());
    let found = root
        .join(at)
        .canonicalize()
        .map_err(|_| format!("there is no file \"{at}\" in the program's folder"))?;
    let inside = root.canonicalize().is_ok_and(|r| found.starts_with(r));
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
) -> Result<Value, String> {
    let path = &call.path;
    let (signal, value, _) = played(file, call, now)?.ok_or_else(|| {
        format!("webhook \"{path}\" says nothing of this call: no line's `where` holds for it")
    })?;
    let (w, l) = file
        .listeners(&signal)
        .into_iter()
        .find(|(w, _)| w.name == workflow)
        .ok_or_else(|| {
            format!("webhook \"{path}\" says `{signal}`, and `{workflow}` does not listen for it")
        })?;
    if let Some((bound, cond, src)) = &l.skip {
        if crate::events::skips(file, bound, cond, src, &value)? {
            return Err(format!(
                "webhook \"{path}\" says `{signal}`, and `{workflow}` skips it: `{src}`"
            ));
        }
    }
    let given = match l.gather.is_some() {
        true => json!([value]),
        false => value,
    };
    Ok(json!({ w.params[0].name.as_str(): given }))
}

/// A run that a webhook begins, in a test, has the role its workflow listens
/// as.
pub(crate) fn give_roles(file: &mut File) {
    let mut tests = std::mem::take(&mut file.tests);
    for t in &mut tests {
        t.plays_mut(&mut |t| {
            let Some(call) = &t.hook else { return };
            let says = find(file, &call.path).map_or(&[][..], |h| &h.lines[..]);
            let listens = says
                .iter()
                .flat_map(|l| file.listeners(&l.signal))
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
    let whole = format!("webhook {} {id}", hook.path);
    let plain = whole.len() <= 200 && !whole.chars().any(char::is_control);
    Some(if plain {
        whole
    } else {
        format!(
            "webhook {} {}",
            hook.path.chars().take(80).collect::<String>(),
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

    fn hook(from: &str) -> Webhook {
        Webhook {
            path: "/x".into(),
            from: from.into(),
            header: "X-Acme-Signature".into(),
            event: Some("X-Acme-Event".into()),
            id: Some("X-Acme-Id".into()),
            key: "K".into(),
            role: "robot".into(),
            verify: None,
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
            assert!(ok(&[key], b"{}", &h).is_err(), "{from}: another body");
            assert!(
                ok(&[key], body, &Headers::new()).is_err(),
                "{from}: unsigned"
            );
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
