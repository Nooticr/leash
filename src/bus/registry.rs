//! A schema registry (Confluent's, and those that answer as it does: Redpanda,
//! Apicurio, Karapace), named by `registry:` of an `events` block.
//!
//! Its tools write before each value the number of the schema it was written
//! by. What comes is read by that one, whatever the program's own says
//! meanwhile; what goes says the number of the program's own, which must be
//! there: nothing is ever written to a registry.

use crate::ast::{EventsDecl, File};
use crate::avro::Schema;
use crate::coded::{self, Raw, Sort, Wire, Writer};
use crate::live::LiveHost;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ANSWER: Duration = Duration::from_secs(20);

/// One that did not have a schema is not asked again by the next message.
const REST: Duration = Duration::from_secs(5);

pub struct Registry {
    file: Arc<File>,
    live: LiveHost,
    what: String,
    url: String,
    /// `Authorization`, of a name and a password in the address.
    auth: Option<String>,
    writers: HashMap<(u32, Vec<usize>), Writer>,
    /// By where a message goes and what it is of.
    ids: HashMap<(String, String), u32>,
    gone: HashMap<String, (String, Instant)>,
}

/// Why a message is not read.
pub enum No {
    /// It never will be.
    Refused(String),
    /// The registry does not answer.
    Yet(String),
}

impl Registry {
    /// That of a block, if it has one.
    pub fn of(file: &Arc<File>, d: &EventsDecl) -> Result<Option<Registry>, String> {
        let url = match (&d.registry, &d.registry_var) {
            (Some(u), _) => u.clone(),
            (None, Some(v)) => super::var(v).ok_or_else(|| format!("`{v}` is not set"))?,
            _ => return Ok(None),
        };
        let mut at = url::Url::parse(url.trim())
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
            .ok_or_else(|| {
                format!(
                    "`registry`: {} is no web address, as a schema registry has: \"https://schemas.example.com\"",
                    crate::net::hide(&url)
                )
            })?;
        let part = |t: &str| crate::db::percent_decoded(t);
        let (user, password) = (part(at.username()), part(at.password().unwrap_or("")));
        let auth = (!user.is_empty() || !password.is_empty()).then(|| {
            use base64::Engine as _;
            let both =
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
            for key in [&both, &password] {
                crate::redact::register_tenant_key("registry", key);
            }
            format!("Basic {both}")
        });
        let _ = at.set_username("");
        let _ = at.set_password(None);
        Ok(Some(Registry {
            file: file.clone(),
            live: LiveHost::new(file),
            what: format!("events {}: its `registry`", d.name),
            url: at.as_str().trim_end_matches('/').to_string(),
            auth,
            writers: HashMap::new(),
            ids: HashMap::new(),
            gone: HashMap::new(),
        }))
    }

    /// What it answers at a path; none, where it has nothing there.
    fn ask(&self, path: &str) -> Result<Option<Value>, String> {
        let url = format!("{}{path}", self.url);
        let fence = crate::data_policy::Fence::new(&self.file, None, true);
        let _pin = fence.url(&self.what, &url).map_err(|r| r.why)?;
        let mut heads = vec![(
            "accept",
            "application/vnd.schemaregistry.v1+json, application/json".to_string(),
        )];
        heads.extend(self.auth.iter().map(|a| ("authorization", a.clone())));
        let (code, v) = (self.live.get_json(&url, &heads, ANSWER))
            .map_err(|m| format!("the schema registry: {m}"))?;
        match code {
            200..=299 if !v.is_null() => Ok(Some(v)),
            200..=299 => Err(format!(
                "the schema registry at {} did not answer in JSON",
                crate::net::hide(&self.url)
            )),
            404 => Ok(None),
            _ => Err(format!(
                "the schema registry at {} answered {code}{}",
                crate::net::hide(&self.url),
                match v["message"].as_str() {
                    Some(m) => format!(": {}", m.chars().take(200).collect::<String>()),
                    None => String::new(),
                }
            )),
        }
    }

    /// A schema as the registry has it, with those it names.
    fn read(&self, v: &Value) -> Result<Schema, No> {
        let one = |v: &Value| -> Result<Value, String> {
            let text = v["schema"].as_str().unwrap_or("");
            // (A plain type may stand without its quotes.)
            serde_json::from_str(text).or_else(|e| {
                match text.chars().all(|c| c.is_ascii_alphabetic()) {
                    true => Ok(json!(text)),
                    false => Err(format!("a schema that is no JSON: {e}")),
                }
            })
        };
        let refs =
            |v: &Value| -> Vec<Value> { v["references"].as_array().cloned().unwrap_or_default() };
        let mut left = refs(v);
        let mut away = None;
        let read = Schema::with(&one(v).map_err(No::Refused)?, &mut |name| {
            let Some(i) = left.iter().position(|r| r["name"] == name) else {
                return Ok(None);
            };
            let r = left.swap_remove(i);
            let (Some(subject), Some(version)) = (r["subject"].as_str(), r["version"].as_u64())
            else {
                return Ok(None);
            };
            let path = format!("/subjects/{}/versions/{version}", escaped(subject));
            let got = self.ask(&path).inspect_err(|m| away = Some(m.clone()))?;
            let Some(got) = got else { return Ok(None) };
            left.extend(refs(&got));
            one(&got).map(Some)
        });
        match (read, away) {
            (_, Some(m)) => Err(No::Yet(m)),
            (Ok(s), _) => Ok(s),
            (Err(m), _) => Err(No::Refused(format!("a schema of the registry: {m}"))),
        }
    }

    /// Takes off what stands before a value, and says what it was written by.
    pub fn open(&mut self, raw: &mut Raw) -> Result<(), No> {
        let Some(bytes) = &raw.bytes else {
            return Ok(());
        };
        let Some((id, rest)) = coded::head(bytes) else {
            return Ok(());
        };
        let (steps, rest) = match raw.sort {
            Sort::Avro => (vec![], rest),
            Sort::Protobuf => coded::steps(rest)
                .ok_or_else(|| No::Refused("it does not say which message it is".into()))?,
        };
        let key = (id, steps);
        if !self.writers.contains_key(&key) {
            let v = self.schema(id)?;
            let kind = v["schemaType"].as_str().unwrap_or("AVRO");
            let writer = match (raw.sort, kind) {
                (Sort::Avro, "AVRO") => Writer::Avro(self.read(&v)?),
                (Sort::Protobuf, "PROTOBUF") => {
                    let text = v["schema"].as_str().unwrap_or("");
                    Writer::Message(coded::at_steps(text, &key.1).map_err(No::Refused)?)
                }
                _ => {
                    return Err(No::Refused(format!(
                        "it was written by the registry's schema {id}, which is {kind}, and the message is read as {}",
                        raw.sort.name()
                    )))
                }
            };
            if self.writers.len() > 2_000 {
                self.writers.clear();
            }
            self.writers.insert(key.clone(), writer);
        }
        raw.writer = self.writers.get(&key).cloned();
        raw.bytes = Some(rest.to_vec());
        Ok(())
    }

    /// A schema by its number: the same for ever, and kept.
    fn schema(&mut self, id: u32) -> Result<Value, No> {
        let path = format!("/schemas/ids/{id}");
        if let Some(v) = kept(&self.url, id) {
            return Ok(v);
        }
        match self.ask(&path).map_err(No::Yet)? {
            Some(v) => {
                keep(&self.url, id, &v);
                Ok(v)
            }
            None => Err(No::Refused(format!(
                "it was written by a schema {id} that the registry at {} does not have",
                crate::net::hide(&self.url)
            ))),
        }
    }

    /// The number the registry has the program's own schema under, for what
    /// goes to a place. By the name most tools give it: `parcels-value`.
    pub fn id(&mut self, place: &str, name: &str, wire: &Wire) -> Result<u32, String> {
        let key = (place.to_string(), name.to_string());
        if let Some(id) = self.ids.get(&key) {
            return Ok(*id);
        }
        let subject = format!("{place}-value");
        if let Some((why, when)) = self.gone.get(&subject) {
            if when.elapsed() < REST {
                return Err(why.clone());
            }
        }
        let at = format!("/subjects/{}/versions", escaped(&subject));
        let all = self.ask(&at)?.unwrap_or_default();
        let all = all.as_array().into_iter().flatten();
        let all: Vec<u64> = all.filter_map(Value::as_u64).collect();
        // The newest first: that is what it is, but for those that go on with
        // an older one for a while.
        for version in all.iter().rev().take(50) {
            let Some(v) = self.ask(&format!("{at}/{version}"))? else {
                continue;
            };
            let same = match (wire, v["schemaType"].as_str().unwrap_or("AVRO")) {
                (Wire::Avro(own), "AVRO") => match self.read(&v) {
                    Ok(s) => s.writes_as(own),
                    Err(No::Yet(m)) => return Err(m),
                    Err(No::Refused(_)) => false,
                },
                (Wire::Message(m, own), "PROTOBUF") => {
                    coded::same_messages(m, own, v["schema"].as_str().unwrap_or(""))
                }
                _ => false,
            };
            if let (true, Some(id)) = (same, v["id"].as_u64()) {
                self.ids.insert(key, id as u32);
                return Ok(id as u32);
            }
        }
        let there = match all.len() {
            0 => "has nothing under that name".to_string(),
            1 => "has another there".into(),
            n => format!("has {n} others there"),
        };
        let why = format!(
            "the schema of `{name}` is not registered as \"{subject}\": the registry at {} {there}, and a program registers none itself. It goes once it is there",
            crate::net::hide(&self.url)
        );
        self.gone.insert(subject, (why.clone(), Instant::now()));
        Err(why)
    }
}

fn escaped(t: &str) -> String {
    crate::live::encoded(t)
}

type Kept = std::sync::Mutex<HashMap<(String, u32), Value>>;

/// Those that were read, for every listener of the process.
fn all() -> std::sync::MutexGuard<'static, HashMap<(String, u32), Value>> {
    static ALL: std::sync::OnceLock<Kept> = std::sync::OnceLock::new();
    (ALL.get_or_init(Default::default).lock()).unwrap_or_else(|e| e.into_inner())
}

fn kept(url: &str, id: u32) -> Option<Value> {
    all().get(&(url.to_string(), id)).cloned()
}

fn keep(url: &str, id: u32, v: &Value) {
    let mut all = all();
    if all.len() > 2_000 {
        all.clear();
    }
    all.insert((url.to_string(), id), v.clone());
}
