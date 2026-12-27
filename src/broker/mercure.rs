//! A Mercure hub: what is sent to a topic is told to who listens there, over
//! server-sent events. The hub keeps what was sent for as long as it is set
//! to, and is asked for what came after the last message that was taken.
//!
//! ```text
//! url: "mercure://hub.example/.well-known/mercure"
//! key: HUB_TOKEN                // a JWT that lets this program send, or listen
//! ```
//!
//! What is sent is private: only who may listen there is told. An address
//! that ends in `?private=off` says it to everybody.
//!
//! The protocol changed on its way to a standard: a hub of before 1.0 is
//! asked by `topic`, a later one by `match`, and none takes both at once. It
//! is asked the new way first.

use super::cloud::{self, Brought, Web};
use super::{Address, Came, Hearer, Mark, Not, Out, Sender, Who, ANSWER};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where a hub is that does not say so.
const USUAL: &str = ".well-known/mercure";
/// How long a hub may be silent: it says every 40 seconds that it is there.
const SILENT: Duration = Duration::from_secs(100);

#[derive(Clone)]
struct Hub {
    web: Web,
    path: String,
    /// What stands after the `?` of the address, but for what is read here.
    query: String,
    open: bool,
    key: Option<String>,
}

impl Hub {
    fn new(a: &Address) -> Result<Hub, String> {
        let path = match a.path.trim_matches('/') {
            "" => USUAL,
            _ => a.path.as_str(),
        };
        let all = a.query.split('&').filter(|q| !q.is_empty());
        let (own, rest): (Vec<&str>, Vec<&str>) = all.partition(|q| q.starts_with("private="));
        let open = match own.first() {
            None | Some(&"private=on") => false,
            Some(&"private=off") => true,
            Some(_) => return Err("its address says `private=off`, or nothing of it".into()),
        };
        // (`key:` holds the token alone. A hub knows no names.)
        let key = a.token.clone().or_else(|| a.key.clone());
        if key
            .as_ref()
            .is_some_and(|k| k.chars().any(char::is_control))
        {
            return Err("the key is of more than one line".into());
        }
        Ok(Hub {
            web: Web::new(a),
            path: format!("/{path}"),
            query: rest.join("&"),
            open,
            key,
        })
    }

    fn heads(&self) -> Vec<(String, String)> {
        let key = self.key.iter();
        key.map(|k| ("authorization".into(), format!("Bearer {k}")))
            .collect()
    }

    fn at(&self, more: &str) -> String {
        let all = [self.query.as_str(), more];
        let all: Vec<&str> = all.into_iter().filter(|q| !q.is_empty()).collect();
        match all.is_empty() {
            true => self.path.clone(),
            false => format!("{}?{}", self.path, all.join("&")),
        }
    }

    fn no(&self, place: &str, code: u16, said: &str) -> String {
        let said = said.trim().lines().next().unwrap_or("");
        let said: String = said.chars().take(300).collect();
        let host = self.web.host();
        match code {
            401 | 403 => format!("{host}: \"{place}\": {} ({code} {said})", super::NOT_IN),
            _ => format!("{host}: \"{place}\": it answered {code} {said}")
                .trim_end()
                .to_string(),
        }
    }
}

/// Whether a hub takes this as the name of a message.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('#')
        && id != "earliest"
        && id.chars().all(|c| c.is_ascii_graphic() || c == ' ')
        && id.trim() == id
}

pub struct Sending {
    hub: Hub,
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending { hub: Hub::new(a)? })
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let data = std::str::from_utf8(m.body)
            .map_err(|_| Not::Refused("a message of a hub is a text, and this is none".into()))?;
        let mut form = vec![("topic", m.to), ("data", data)];
        if is_id(m.id) {
            form.push(("id", m.id));
        }
        if !self.hub.open {
            form.push(("private", "on"));
        }
        let form: Vec<String> = (form.iter())
            .map(|(k, v)| format!("{k}={}", crate::live::encoded(v)))
            .collect();
        let mut heads = self.hub.heads();
        heads.push((
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        ));
        let at = self.hub.at("");
        let said = (self.hub.web)
            .ask("POST", &at, &heads, form.join("&").as_bytes(), ANSWER)
            .map_err(Not::Yet)?;
        match said {
            Some((200..=299, _)) => Ok(()),
            Some((code @ (400 | 413), t)) => Err(Not::Refused(self.hub.no(m.to, code, &t))),
            Some((code, t)) => Err(Not::Yet(self.hub.no(m.to, code, &t))),
            None => Err(Not::Yet(format!(
                "{}: it does not say that it has the message",
                self.hub.web.host()
            ))),
        }
    }
}

/// One message, as the stream writes it.
#[derive(Debug, Default, PartialEq)]
struct Event {
    id: Option<String>,
    data: String,
}

/// Reads up to the end of the next event. None where the stream ended.
fn event(r: &mut dyn BufRead) -> std::io::Result<Option<Event>> {
    let mut e = Event::default();
    let mut any = false;
    let mut line = vec![];
    loop {
        line.clear();
        // (One line longer than a message may be is none.)
        let n =
            std::io::Read::take(&mut *r, super::MOST as u64 * 2).read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(None);
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        let text = String::from_utf8_lossy(&line);
        if text.is_empty() {
            if any {
                e.data.pop();
                return Ok(Some(e));
            }
            // (An id alone, or a word that it is there.)
            e = Event::default();
            continue;
        }
        let (name, value) = text.split_once(':').unwrap_or((&text, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "data" => {
                any = true;
                if e.data.len() + value.len() > super::MOST {
                    return Err(std::io::Error::other(format!(
                        "a message of more than {} bytes",
                        super::MOST
                    )));
                }
                e.data.push_str(value);
                e.data.push('\n');
            }
            "id" if !value.contains('\0') => e.id = Some(value.to_string()),
            _ => {}
        }
    }
}

type Stream = Box<dyn BufRead + Send>;

/// What is known of one place that is heard.
struct Place {
    name: String,
    /// The last message that was read there, or taken by a server before.
    last: Option<String>,
    /// The word this hub is asked by.
    word: &'static str,
    stream: Option<Stream>,
}

impl Place {
    fn open(&mut self, hub: &Hub) -> Result<(), String> {
        let place = crate::live::encoded(&self.name);
        let mut heads = hub.heads();
        heads.push(("accept".into(), "text/event-stream".into()));
        if let Some(id) = &self.last {
            heads.push(("last-event-id".into(), id.clone()));
        }
        let ask = |word: &str| {
            let at = hub.at(&format!("{word}={place}"));
            (hub.web).open("GET", &at, &heads, SILENT)
        };
        let mut r = ask(self.word)?;
        if r.status() == 400 && self.word == "match" {
            let old = ask("topic")?;
            if old.status() == 200 {
                (r, self.word) = (old, "topic");
            }
        }
        let code = r.status();
        if code != 200 {
            let said = r.into_string().unwrap_or_default();
            return Err(hub.no(&self.name, code, &said));
        }
        let from = (r.header("mercure-last-event-id")).or_else(|| r.header("last-event-id"));
        let from = from.filter(|f| is_id(f) || *f == "earliest");
        match (&self.last, from) {
            (Some(l), Some(f)) if l != f => eprintln!(
                "leash: {}: \"{}\": what was sent there after the last message that was taken is not kept any more: some may be lost",
                hub.web.host(),
                self.name
            ),
            (None, Some(f)) if f != "earliest" => self.last = Some(f.to_string()),
            _ => {}
        }
        self.stream = Some(Box::new(std::io::BufReader::new(r.into_reader())));
        Ok(())
    }

    fn next(&mut self, hub: &Hub) -> Result<Option<Event>, String> {
        if self.stream.is_none() {
            self.open(hub)?;
        }
        let stream = self.stream.as_mut().expect("it is open");
        match event(stream.as_mut()) {
            Ok(Some(e)) => {
                if let Some(id) = e.id.clone().filter(|i| !i.is_empty()) {
                    self.last = Some(id);
                }
                Ok(Some(e))
            }
            // (A hub ends each connection after some minutes, and one that
            // was silent for long may be gone: it is asked again.)
            _ => {
                self.stream = None;
                Ok(None)
            }
        }
    }
}

pub struct Hearing {
    brought: Brought,
    /// Where the last message of each place is written down.
    kept: Vec<Option<PathBuf>>,
}

/// The file that says how far a place was heard.
fn kept(who: &Who, place: &str) -> Option<PathBuf> {
    let at = who.keeps.as_ref()?;
    let of = crate::events::hash_of(&serde_json::json!(place));
    let name = at.file_name()?.to_string_lossy();
    Some(at.with_file_name(format!("{name}.{of}.last")))
}

impl Hearing {
    pub fn open(a: &Address, places: &[String], who: &Who) -> Result<Hearing, String> {
        let hub = Hub::new(a)?;
        let files: Vec<Option<PathBuf>> = places.iter().map(|p| kept(who, p)).collect();
        let mut all = vec![];
        for (p, file) in places.iter().zip(&files) {
            let last = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
            let last = last.map(|l| l.trim_end_matches('\n').to_string());
            let mut place = Place {
                name: p.clone(),
                last: last.filter(|l| is_id(l)),
                word: "match",
                stream: None,
            };
            place.open(&hub)?;
            all.push(Mutex::new(place));
        }
        let all = Arc::new(all);
        let get = move |i: usize| {
            let mut place = all[i].lock().unwrap_or_else(|e| e.into_inner());
            let Some(e) = place.next(&hub)? else {
                return Ok(vec![]);
            };
            Ok(vec![Came {
                topic: place.name.clone(),
                key: None,
                by: Some(i),
                mark: match &e.id {
                    Some(id) => Mark::Place(id.clone(), i as i32, 0),
                    None => Mark::None,
                },
                id: e.id,
                headers: HashMap::new(),
                body: e.data.into_bytes(),
            }])
        };
        Ok(Hearing {
            brought: cloud::each(places.len(), get, |_, _| {}),
            kept: files,
        })
    }
}

impl Hearer for Hearing {
    fn next(&mut self, wait: Duration) -> Result<Option<Came>, String> {
        self.brought.next(wait)
    }

    fn took(&mut self, m: &Mark) -> Result<(), String> {
        let Mark::Place(id, i, _) = m else {
            return Ok(());
        };
        let Some(Some(file)) = self.kept.get(*i as usize) else {
            return Ok(());
        };
        crate::durable::replace(file, format!("{id}\n").as_bytes())
            .map_err(|e| format!("{}: {e}", file.display()))
    }

    fn note(&self) -> Option<String> {
        Some("a Mercure hub keeps what was sent for as long as it is set to: what is sent while this server is down for longer is lost".into())
    }
}

pub fn bad_place(place: &str) -> Option<String> {
    let odd = |c: char| c.is_control() || c.is_whitespace();
    (place.contains(odd) || place == "*" || place.len() > 1000).then(|| {
        "a topic of a Mercure hub is one name, most often an address: `\"https://shop.example/orders\"`".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_read() {
        let mut r: &[u8] =
            b":\n\nid: 7\nevent: x\ndata: a\ndata:b\n\nid: 8\n\ndata\r\n\r\ndata: cut";
        let e = event(&mut r).unwrap().unwrap();
        assert_eq!((e.id.as_deref(), e.data.as_str()), (Some("7"), "a\nb"));
        let e = event(&mut r).unwrap().unwrap();
        assert_eq!((e.id, e.data.as_str()), (None, ""));
        assert_eq!(event(&mut r).unwrap(), None);
    }

    #[test]
    fn an_address_says_where_the_hub_is() {
        let of = |u: &str| Hub::new(&Address::read(u, Some("t")).unwrap());
        for (url, at, open) in [
            ("mercure://h", "/.well-known/mercure", false),
            ("mercure://h/", "/.well-known/mercure", false),
            ("mercure://h/hub?private=off", "/hub", true),
            ("mercure://h/hub?a=1&private=on", "/hub?a=1", false),
        ] {
            let hub = of(url).unwrap();
            assert_eq!((hub.at("").as_str(), hub.open), (at, open), "{url}");
        }
        assert!(of("mercure://h/hub?private=no").is_err());
        assert!(is_id("a/1") && !is_id("#a") && !is_id("earliest") && !is_id("é"));
    }
}
