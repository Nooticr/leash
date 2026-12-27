//! Google Cloud Pub/Sub: a message goes to a topic, and is heard from a
//! subscription of it, at least once. It is a web service (its REST API).
//!
//! ```text
//! url: "pubsub://pubsub.googleapis.com/my-project"
//! key: GOOGLE_KEY           // the JSON of a service account, or an access token
//! ```
//!
//! A place that is heard is a topic, for which a subscription of this
//! server's own is made; or `topic/subscription`, one that has a name.

use super::cloud::{self, Brought, Web};
use super::{header_name, Address, Came, Hearer, Mark, Not, Out, Sender, Who, ANSWER};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a message is kept from others once it was given.
const HELD: u64 = 60;
/// How long the service is waited for when there is nothing.
const ASKED: Duration = Duration::from_secs(100);
/// The service a statement is signed for, wherever its door is.
const FOR: &str = "https://pubsub.googleapis.com/";

/// How it is told who asks.
enum Key {
    None,
    Token(String),
    /// A service account: it signs a statement of its own for the service,
    /// which is a token for an hour.
    Account {
        email: String,
        kid: Option<String>,
        key: Box<crate::login::Key>,
        now: Mutex<Option<(String, Instant)>>,
    },
}

#[derive(Clone)]
struct Google {
    web: Web,
    project: String,
    key: Arc<Key>,
}

/// Why something is not granted: the status, and what is said of it.
type No = (u16, String);

impl Google {
    fn new(a: &Address) -> Result<Google, String> {
        let project = a.path.trim_matches('/').to_string();
        if project.is_empty() || project.contains('/') {
            return Err(
                "its address names the project: `pubsub://pubsub.googleapis.com/my-project`".into(),
            );
        }
        let key = match a.key.as_deref().map(str::trim) {
            None => Key::None,
            Some(k) if k.starts_with('{') => {
                let v: Value = serde_json::from_str(k)
                    .map_err(|_| "its key begins as JSON and is none: the variable holds the whole file of a service account")?;
                let of = |n: &str| {
                    (v[n].as_str())
                        .ok_or_else(|| format!("its key has no `{n}`: the variable holds the whole file of a service account"))
                };
                Key::Account {
                    email: of("client_email")?.into(),
                    kid: v["private_key_id"].as_str().map(String::from),
                    key: Box::new(crate::login::Key::read(
                        of("private_key")?,
                        "its `private_key`",
                    )?),
                    now: Mutex::new(None),
                }
            }
            Some(k) => Key::Token(k.into()),
        };
        Ok(Google {
            web: Web::new(a),
            project,
            key: Arc::new(key),
        })
    }

    fn token(&self) -> Result<Option<String>, String> {
        let (email, kid, key, now) = match &*self.key {
            Key::None => return Ok(None),
            Key::Token(t) => return Ok(Some(t.clone())),
            Key::Account {
                email,
                kid,
                key,
                now,
            } => (email, kid, key, now),
        };
        let mut now = now.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, at)) = &*now {
            if at.elapsed() < Duration::from_secs(50 * 60) {
                return Ok(Some(t.clone()));
            }
        }
        let at = crate::inbox::now_ms() / 1000;
        let claims = json!({"iss": email, "sub": email, "aud": FOR, "iat": at, "exp": at + 3600});
        let t = key.sign(kid.as_deref(), &claims)?;
        *now = Some((t.clone(), Instant::now()));
        Ok(Some(t))
    }

    /// One thing asked, or none where nothing was said in this time.
    fn ask(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        wait: Duration,
    ) -> Result<Option<Value>, No> {
        let web = |m: String| (0, m);
        let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
        if let Some(t) = self.token().map_err(web)? {
            headers.push(("authorization".into(), format!("Bearer {t}")));
        }
        let path = format!("/v1/projects/{}/{path}", self.project);
        let body = body.map(Value::to_string).unwrap_or_default();
        let said = (self.web)
            .ask(method, &path, &headers, body.as_bytes(), wait)
            .map_err(web)?;
        let Some((code, text)) = said else {
            return Ok(None);
        };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if code == 200 {
            return Ok(Some(v));
        }
        let why = match v["error"]["message"].as_str() {
            Some(m) => format!("{m} ({code})"),
            None => format!("{} answered {code}", self.web.host()),
        };
        Err((code, why))
    }

    fn now(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, No> {
        let said = self.ask(method, path, body, ANSWER)?;
        said.ok_or_else(|| (0, format!("{} does not answer", self.web.host())))
    }

    fn of_a_subscription(&self, name: &str, what: &str, body: Value) -> Result<Value, No> {
        let path = format!("subscriptions/{}:{what}", crate::live::encoded(name));
        self.now("POST", &path, Some(&body))
    }
}

pub struct Sending {
    g: Google,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending { g: Google::new(a)? })
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let heads = m.headers.iter().filter(|(_, v)| !v.is_empty());
        let heads: serde_json::Map<String, Value> =
            heads.map(|(k, v)| (k.clone(), json!(v))).collect();
        if m.body.is_empty() && heads.is_empty() {
            return Err(Not::Refused("a message there has something in it".into()));
        }
        let mut one = json!({"data": B64.encode(m.body), "attributes": heads});
        if let Some(k) = m.key {
            one["orderingKey"] = json!(k);
        }
        let path = format!("topics/{}:publish", crate::live::encoded(m.to));
        let said = (self.g).now("POST", &path, Some(&json!({ "messages": [one] })));
        said.map(|_| ()).map_err(|(code, why)| match code {
            400 | 413 => Not::Refused(why),
            _ => Not::Yet(format!("\"{}\": {why}", m.to)),
        })
    }
}

/// The name a subscription of this server's own has.
fn own(who: &Who, topic: &str) -> String {
    let whole = crate::events::hash_of(&json!([who.name(), topic]));
    let plain: String = (who.name().chars())
        .map(
            |c| match c.is_ascii_alphanumeric() || "-_.~+%".contains(c) {
                true => c,
                false => '_',
            },
        )
        .take(200)
        .collect();
    let plain = match plain.starts_with(|c: char| c.is_ascii_alphabetic()) {
        // (No name there begins with `goog`.)
        true if !plain.starts_with("goog") => plain,
        _ => format!("leash-{plain}"),
    };
    format!("{plain}-{}", &whole[whole.len() - 8..])
}

fn came(m: &Value, topic: &str, i: usize) -> Option<Came> {
    let (at, m) = (m["ackId"].as_str()?, &m["message"]);
    let heads = m["attributes"].as_object().into_iter().flatten();
    let heads = heads.filter_map(|(k, v)| Some((header_name(k), v.as_str()?.to_string())));
    Some(Came {
        topic: topic.to_string(),
        key: (m["orderingKey"].as_str())
            .filter(|k| !k.is_empty())
            .map(String::from),
        by: Some(i),
        id: m["messageId"].as_str().map(String::from),
        headers: heads.collect::<HashMap<_, _>>(),
        body: B64.decode(m["data"].as_str().unwrap_or("")).ok()?,
        mark: Mark::Text(format!("{i} {at}")),
    })
}

pub struct Hearing {
    g: Google,
    /// Each subscription that is asked.
    subs: Vec<String>,
    brought: Brought,
    given: Option<String>,
}

fn let_go(g: &Google, sub: &str, all: Vec<&str>) {
    if !all.is_empty() {
        let want = json!({"ackIds": all, "ackDeadlineSeconds": 0});
        let _ = g.of_a_subscription(sub, "modifyAckDeadline", want);
    }
}

fn handles(all: &[Came]) -> Vec<&str> {
    let of = |m: &'_ Came| match &m.mark {
        Mark::Text(m) => m.split_once(' ').map(|(_, h)| h.len()),
        _ => None,
    };
    (all.iter())
        .filter_map(|m| {
            let n = of(m)?;
            match &m.mark {
                Mark::Text(t) => Some(&t[t.len() - n..]),
                _ => None,
            }
        })
        .collect()
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], who: &Who) -> Result<Hearing, String> {
        let g = Google::new(a)?;
        let (mut subs, mut names) = (vec![], vec![]);
        for t in topics {
            let at = |(_, m): No| format!("\"{t}\": {m}");
            let (topic, sub) = match t.split_once('/') {
                Some((t, s)) => (t, Some(s)),
                None => (t.as_str(), None),
            };
            let whole = format!("projects/{}/topics/{topic}", g.project);
            let name = sub.map_or_else(|| own(who, topic), String::from);
            let path = format!("subscriptions/{}", crate::live::encoded(&name));
            // One that is there is taken as it is. (Who may only pull from it
            // may not look at it: the first pull says what is wrong.)
            let there = match g.now("GET", &path, None) {
                Ok(v) => match v["topic"].as_str() {
                    Some(its) if its == whole => true,
                    its => {
                        let its = its.unwrap_or("nothing");
                        return Err(format!("\"{t}\": `{name}` is a subscription to {its}"));
                    }
                },
                Err((404, _)) => false,
                Err((403, _)) if sub.is_some() => true,
                Err(no) => return Err(at(no)),
            };
            if !there {
                let want = json!({
                    "topic": whole,
                    "ackDeadlineSeconds": HELD,
                    "enableMessageOrdering": true,
                    // It does not end while this server is down for long.
                    "expirationPolicy": {},
                });
                match g.now("PUT", &path, Some(&want)) {
                    Ok(_) | Err((409, _)) => {}
                    Err(no) => return Err(at(no)),
                }
            }
            subs.push(name);
            names.push(topic.to_string());
        }
        let (by, at, said) = (g.clone(), subs.clone(), topics.to_vec());
        let get = move |i: usize| {
            let path = format!("subscriptions/{}:pull", crate::live::encoded(&at[i]));
            let got = by
                .ask("POST", &path, Some(&json!({"maxMessages": 16})), ASKED)
                // (What it says when its own time for a question is over.)
                .or_else(|(code, m)| match code {
                    504 => Ok(None),
                    _ => Err(format!("\"{}\": {m}", said[i])),
                })?;
            let got = got.unwrap_or(Value::Null);
            let all = got["receivedMessages"].as_array().into_iter().flatten();
            Ok(all.filter_map(|m| came(m, &names[i], i)).collect())
        };
        let (by, at) = (g.clone(), subs.clone());
        let back = move |i: usize, all: Vec<Came>| let_go(&by, &at[i], handles(&all));
        Ok(Hearing {
            brought: cloud::each(topics.len(), get, back),
            g,
            subs,
            given: None,
        })
    }

    fn of<'m>(&self, mark: &'m str) -> Option<(&String, &'m str)> {
        let (i, at) = mark.split_once(' ')?;
        Some((self.subs.get(i.parse::<usize>().ok()?)?, at))
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        let left = self
            .brought
            .left()
            .into_iter()
            .filter_map(|m| match m.mark {
                Mark::Text(m) => Some(m),
                _ => None,
            });
        for m in self.given.take().into_iter().chain(left) {
            if let Some((sub, at)) = self.of(&m) {
                let_go(&self.g, sub, vec![at]);
            }
        }
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        let got = self.brought.next(wait)?;
        if let Some(Mark::Text(m)) = got.as_ref().map(|m| &m.mark) {
            self.given = Some(m.clone());
        }
        Ok(got)
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        self.given = None;
        let Mark::Text(mark) = m else { return Ok(()) };
        let Some((sub, at)) = self.of(mark) else {
            return Ok(());
        };
        (self.g)
            .of_a_subscription(sub, "acknowledge", json!({ "ackIds": [at] }))
            .map(|_| ())
            .map_err(|(_, m)| m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subscription_has_a_name_that_is_allowed() {
        let of = |own: &str, group: Option<&str>| Who {
            own: own.into(),
            group: group.map(String::from),
            keeps: None,
        };
        let one = super::own(&of("leash-ab/c d", None), "orders");
        assert!(one.starts_with("leash-ab_c_d-"), "{one}");
        assert_eq!(one, super::own(&of("leash-ab/c d", None), "orders"));
        assert_ne!(one, super::own(&of("leash-ab/c d", None), "parcels"));
        assert!(super::own(&of("x", Some("7up")), "t").starts_with("leash-7up-"));
        assert!(super::own(&of("google", None), "t").starts_with("leash-google-"));
        assert!(super::own(&of(&"x".repeat(400), None), "t").len() < 255);
    }
}
