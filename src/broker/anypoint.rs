//! Anypoint MQ, MuleSoft's queues and exchanges. It is a web service (its
//! Broker API).
//!
//! ```text
//! url: "anypointmq://mq-us-east-1.anypoint.mulesoft.com/ORGANIZATION/ENVIRONMENT"
//! key: MQ_KEY               // client id:client secret, of its client app
//! ```
//!
//! A message goes to a queue or an exchange, and is heard from a queue, at
//! least once.

use super::cloud::{self, Brought, Web};
use super::{header_name, Address, Came, Hearer, Mark, Not, Out, Sender, Who, ANSWER};
use crate::live::encoded;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a message is kept from others once it was given, in milliseconds.
const HELD: u64 = 120_000;
/// How long the service waits for one before it says there is none: its most.
const ASKED: u64 = 20_000;
/// How long a token is used: one is good for an hour.
const GOOD: Duration = Duration::from_secs(45 * 60);

enum Key {
    /// One that was had elsewhere (`oauth`).
    Token(String),
    Client {
        id: String,
        secret: String,
        now: Mutex<Option<(String, Instant)>>,
    },
}

#[derive(Clone)]
struct Mule {
    web: Web,
    at: String,
    key: Arc<Key>,
}

/// Why something is not granted: the status, and what is said of it.
type No = (u16, String);

impl Mule {
    fn new(a: &Address) -> Result<Mule, String> {
        let parts: Vec<&str> = a.path.trim_matches('/').split('/').collect();
        let [org, env] = parts[..] else {
            return Err("its address names the organization and the environment: `anypointmq://mq-us-east-1.anypoint.mulesoft.com/ORGANIZATION/ENVIRONMENT`".into());
        };
        let key = match (&a.token, &a.user, &a.password) {
            (Some(t), ..) => Key::Token(t.clone()),
            (_, Some(id), Some(secret)) => Key::Client {
                id: id.clone(),
                secret: secret.clone(),
                now: Mutex::new(None),
            },
            _ => return Err(lacks_key().into()),
        };
        Ok(Mule {
            web: Web::new(a),
            at: format!(
                "/api/v1/organizations/{}/environments/{}/destinations",
                encoded(org),
                encoded(env)
            ),
            key: Arc::new(key),
        })
    }

    /// The one in use, or another where it is the one that was refused: of
    /// several threads that are told so at once, one asks for it.
    fn token(&self, refused: Option<&str>) -> Result<String, No> {
        let (id, secret, now) = match &*self.key {
            Key::Token(t) => return Ok(t.clone()),
            Key::Client { id, secret, now } => (id, secret, now),
        };
        let mut now = now.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, at)) = now.as_ref().filter(|(t, _)| refused != Some(t.as_str())) {
            if at.elapsed() < GOOD {
                return Ok(t.clone());
            }
        }
        let form = format!(
            "grant_type=client_credentials&client_id={}&client_secret={}",
            encoded(id),
            encoded(secret)
        );
        let kind = "application/x-www-form-urlencoded";
        let heads = [("content-type".to_string(), kind.to_string())];
        let said = (self.web)
            .ask("POST", "/api/v1/authorize", &heads, form.as_bytes(), ANSWER)
            .map_err(|m| (0, m))?;
        let host = self.web.host();
        let (code, text) = said.ok_or_else(|| (0, format!("{host} does not answer")))?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        match v["access_token"].as_str() {
            Some(t) if code == 200 => {
                *now = Some((t.to_string(), Instant::now()));
                Ok(t.to_string())
            }
            _ => Err((code, format!("{host}: {} ({code})", super::NOT_IN))),
        }
    }

    /// One thing asked of a destination, or none where nothing was said.
    fn ask(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        wait: Duration,
    ) -> Result<Option<(u16, Value)>, No> {
        let path = format!("{}/{path}", self.at);
        let body = body.map(Value::to_string).unwrap_or_default();
        let mut refused: Option<String> = None;
        loop {
            let token = self.token(refused.as_deref())?;
            let heads = [
                ("authorization".to_string(), format!("Bearer {token}")),
                ("content-type".into(), "application/json".into()),
            ];
            let said = (self.web)
                .ask(method, &path, &heads, body.as_bytes(), wait)
                .map_err(|m| (0, m))?;
            let Some((code, text)) = said else {
                return Ok(None);
            };
            // (A token that is over is not told apart from one that never
            // was: another is asked for, once.)
            let own = matches!(*self.key, Key::Client { .. });
            if matches!(code, 401 | 403) && own && refused.is_none() {
                refused = Some(token);
                continue;
            }
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if (200..300).contains(&code) {
                return Ok(Some((code, v)));
            }
            let host = self.web.host();
            let why = match (v["statusMessage"].as_str()).or_else(|| v["message"].as_str()) {
                Some(m) if code == 401 => format!("{host}: {}: {m} (401)", super::NOT_IN),
                Some(m) => format!("{host}: {m} ({code})"),
                None if matches!(code, 401 | 403) => {
                    format!("{host}: {} ({code})", super::NOT_IN)
                }
                None => format!("{host} answered {code}"),
            };
            return Err((code, why));
        }
    }
}

pub(super) fn lacks_key() -> &'static str {
    "a client app's id and secret are needed: `id:secret`, in the variable of `key:`"
}

pub struct Sending {
    m: Mule,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending { m: Mule::new(a)? })
    }
}

/// What a message is known by there, which stands in its address: the
/// event's id, or another that is always the same for it.
fn known(id: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let fine = !id.is_empty() && id.len() <= 100 && id.chars().all(plain);
    match fine && !matches!(id, "." | "..") {
        true => id.to_string(),
        false => crate::uuid::of(&format!("leash {id}")),
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let body = std::str::from_utf8(m.body)
            .map_err(|_| Not::Refused("a message there is a text, and this is none".into()))?;
        let id = known(m.id);
        let own = m.headers.iter().filter(|(_, v)| !v.is_empty());
        let own: serde_json::Map<String, Value> = own.map(|(k, v)| (k.clone(), json!(v))).collect();
        let mut want = json!({"headers": {"messageId": id}, "properties": own, "body": body});
        if m.to.ends_with(".fifo") {
            want["headers"]["messageGroupId"] = json!(known(m.key.unwrap_or("all")));
        }
        let path = format!("{}/messages/{}", encoded(m.to), encoded(&id));
        match self.m.ask("PUT", &path, Some(&want), ANSWER) {
            Ok(Some((_, v))) if v["status"] == "failure" => {
                let why = v["statusMessage"].as_str().unwrap_or("it did not take it");
                Err(Not::Yet(format!("\"{}\": {why}", m.to)))
            }
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(Not::Yet(format!(
                "{}: it does not say that it has the message",
                self.m.web.host()
            ))),
            Err((400 | 413, why)) => Err(Not::Refused(why)),
            Err((_, why)) => Err(Not::Yet(format!("\"{}\": {why}", m.to))),
        }
    }
}

fn came(m: &Value, place: &str, i: usize) -> Option<Came> {
    let (id, lock) = (
        m["headers"]["messageId"].as_str()?,
        m["headers"]["lockId"].as_str().unwrap_or(""),
    );
    let text = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        v => Some(v.to_string()),
    };
    let own = m["properties"].as_object().into_iter().flatten();
    let mut headers: HashMap<String, String> = own
        .filter_map(|(k, v)| Some((header_name(k), text(v)?)))
        .collect();
    // (As Mule's own connector names it.)
    let kind = headers.remove("amq_message_content_type");
    if let Some(kind) = kind.or_else(|| headers.remove("contenttype")) {
        headers.entry("content-type".into()).or_insert(kind);
    }
    let body = match &m["body"] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    Some(Came {
        topic: place.to_string(),
        key: m["headers"]["messageGroupId"].as_str().map(String::from),
        by: Some(i),
        id: Some(id.to_string()),
        headers,
        body: body.into_bytes(),
        mark: Mark::Text(format!("{i}\n{lock}\n{id}")),
    })
}

pub struct Hearing {
    m: Mule,
    queues: Vec<String>,
    brought: Brought,
    given: Option<Mark>,
}

/// What a mark says: which queue, the lock and the id.
fn parts(m: &Mark) -> Option<(usize, &str, &str)> {
    let Mark::Text(m) = m else { return None };
    let (i, rest) = m.split_once('\n')?;
    let (lock, id) = rest.split_once('\n')?;
    Some((i.parse().ok()?, lock, id))
}

/// Lets others have at once what was given and nobody dealt with.
fn let_go(m: &Mule, queue: &str, lock: &str, id: &str) {
    let path = format!(
        "{}/messages/{}/locks/{}",
        encoded(queue),
        encoded(id),
        encoded(lock)
    );
    let _ = m.ask("DELETE", &path, None, Duration::from_secs(3));
}

impl Hearing {
    pub fn open(a: &Address, places: &[String], _: &Who) -> Result<Hearing, String> {
        let m = Mule::new(a)?;
        for p in places {
            // Whether it is there, and may be read: said before anything
            // waits for it.
            let path = format!(
                "{}/messages?pollingTime=0&batchSize=1&lockTtl=0",
                encoded(p)
            );
            m.ask("GET", &path, None, ANSWER)
                .map_err(|(_, m)| format!("\"{p}\": {m}"))?;
        }
        let (by, names) = (m.clone(), places.to_vec());
        let get = move |i: usize| {
            let path = format!(
                "{}/messages?pollingTime={ASKED}&batchSize=10&lockTtl={HELD}",
                encoded(&names[i])
            );
            let wait = Duration::from_millis(ASKED) + ANSWER;
            let got = by
                .ask("GET", &path, None, wait)
                .map_err(|(_, m)| format!("\"{}\": {m}", names[i]))?;
            let got = got.map_or(Value::Null, |(_, v)| v);
            let all = got.as_array().into_iter().flatten();
            Ok(all.filter_map(|m| came(m, &names[i], i)).collect())
        };
        let (by, names) = (m.clone(), places.to_vec());
        let back = move |_, all: Vec<Came>| {
            for (i, lock, id) in all.iter().filter_map(|m| parts(&m.mark)) {
                let_go(&by, &names[i], lock, id);
            }
        };
        Ok(Hearing {
            brought: cloud::each(places.len(), get, back),
            m,
            queues: places.to_vec(),
            given: None,
        })
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        let left = self.brought.left().into_iter().map(|m| m.mark);
        for m in self.given.take().into_iter().chain(left) {
            if let Some((i, lock, id)) = parts(&m) {
                let_go(&self.m, &self.queues[i], lock, id);
            }
        }
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let got = self.brought.next(wait)?;
        if let Some(m) = &got {
            self.given = Some(m.mark.clone());
        }
        Ok(got)
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        self.given = None;
        let Some((i, lock, id)) = parts(m) else {
            return Ok(());
        };
        let path = format!("{}/messages/{}", encoded(&self.queues[i]), encoded(id));
        (self
            .m
            .ask("DELETE", &path, Some(&json!({ "lockId": lock })), ANSWER))
        .map(|_| ())
        .map_err(|(_, m)| m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_has_a_name_that_stands_in_an_address() {
        assert_eq!(known("A-7"), "A-7");
        let odd = known("order_placed/A 7");
        assert_eq!((odd.len(), &odd), (36, &known("order_placed/A 7")));
        assert_ne!(odd, known("order_placed/A 8"));
        assert_eq!(known("..").len(), 36);
    }

    #[test]
    fn a_message_is_read() {
        let m = json!({
            "headers": {"messageId": "m\n1", "lockId": "l", "messageGroupId": "ana"},
            "properties": {"AMQ_MESSAGE_CONTENT_TYPE": "application/json", "ce-type": "x", "n": 1},
            "body": "{}",
        });
        let c = came(&m, "orders", 2).unwrap();
        assert_eq!(parts(&c.mark), Some((2, "l", "m\n1")));
        assert_eq!(c.headers["content-type"], "application/json");
        assert_eq!(
            (c.headers["n"].as_str(), c.body.as_slice()),
            ("1", &b"{}"[..])
        );
        assert_eq!(c.key.as_deref(), Some("ana"));
        assert!(Mule::new(&Address::read("anypointmq://h/org", Some("a:b")).unwrap()).is_err());
        assert!(Mule::new(&Address::read("anypointmq://h/o/e", Some("a")).unwrap()).is_err());
    }
}
