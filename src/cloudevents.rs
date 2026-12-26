//! CloudEvents, the form many services and brokers give an event: `webhook
//! "/events" from cloudevents key EVENTS_KEY as robot { ... }` hears them, and
//! an `events` block sends the program's signals as such.
//!
//! An event is whole in the body (`application/cloudevents+json`), or several
//! are (`application/cloudevents-batch+json`), or its attributes are headers
//! (`ce-id`, `ce-type`) and the body is its data. All three are read, by what
//! the call says it is.

use crate::attributes::About;
use crate::coded::{Raw, Sort};
use base64::Engine as _;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const ONE: &str = "application/cloudevents+json";
const VERSION: &str = "1.0";

/// What says of what sort the value is, `application/xml`: among the
/// `attributes` of a signal, as `dataschema` is, and every extension.
const OF_DATA: &str = "datacontenttype";

/// What holds the value: no attribute, whatever a header says.
const DATA: [&str; 2] = ["data", "data_base64"];

/// The extension that says until when an event is for anybody.
const EXPIRY: &str = "expirytime";

/// An event as it came.
#[derive(Debug, Clone, PartialEq)]
pub struct Came {
    pub kind: String,
    pub data: Value,
    /// Its data where that is neither JSON nor a text the program reads: in
    /// what, and the bytes.
    pub raw: Option<Raw>,
    /// With its id, and where it is from: together they name it.
    pub about: About,
    /// Where it says it has been: what stood in its attribute `trail`.
    pub trail: Option<String>,
}

impl Came {
    /// What names it: two services may give the same id.
    pub fn whole_id(&self) -> String {
        let of = |x: &Option<String>| x.clone().unwrap_or_default();
        format!("{} {}", of(&self.about.source), of(&self.about.id))
    }
}

fn is_json(kind: &str) -> bool {
    let of = kind.split(';').next().unwrap_or("").trim();
    of.is_empty() || of.eq_ignore_ascii_case("application/json") || of.ends_with("+json")
}

/// The events a call holds. `usual`: what their data is in, where they do not
/// say.
pub fn read(
    headers: &HashMap<String, String>,
    body: &[u8],
    usual: Option<Sort>,
) -> Result<Vec<Came>, String> {
    let kind = headers.get("content-type").map_or("", String::as_str);
    let of = kind.split(';').next().unwrap_or("").trim();
    if !of.starts_with("application/cloudevents") && headers.contains_key("ce-specversion") {
        return Ok(vec![by_headers(headers, kind, body, usual)?]);
    }
    if Sort::of_content(&of.replace("cloudevents+", "")).is_some() {
        return Err(format!(
            "it is `{of}`, a whole event in another form than JSON: its attributes as headers and its data as the body (`form: headers`) is what can be read"
        ));
    }
    let v: Value =
        serde_json::from_slice(body).map_err(|e| format!("the body is not JSON: {e}"))?;
    match v {
        Value::Array(all) => all.iter().map(|v| whole(v, usual)).collect(),
        one => Ok(vec![whole(&one, usual)?]),
    }
}

/// An event that is whole in the body.
fn whole(v: &Value, usual: Option<Sort>) -> Result<Came, String> {
    let Some(all) = v.as_object() else {
        return Err("an event is an object".into());
    };
    let mut said: HashMap<String, String> = HashMap::new();
    for (k, x) in all {
        let text = match x {
            Value::Null => continue,
            _ if k == "data" || k == "data_base64" => continue,
            Value::String(s) => s.clone(),
            Value::Bool(_) | Value::Number(_) => x.to_string(),
            _ => return Err(format!("the attribute `{k}` of an event is a plain value")),
        };
        said.insert(k.clone(), text);
    }
    let kind = said.get("datacontenttype").cloned().unwrap_or_default();
    let mut raw = None;
    let data = match (all.get("data"), all.get("data_base64")) {
        (None | Some(Value::Null), Some(Value::String(b))) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b.trim())
                .map_err(|_| "`data_base64` of the event is not base64")?;
            raw = in_bytes(&kind, &bytes, usual);
            match raw {
                Some(_) => Value::Null,
                None => held(&kind, &bytes)?,
            }
        }
        (d, _) => d.cloned().unwrap_or(Value::Null),
    };
    Ok(Came {
        raw,
        ..came(said, data)?
    })
}

/// An event whose attributes are headers, and whose data is the body.
fn by_headers(
    headers: &HashMap<String, String>,
    kind: &str,
    body: &[u8],
    usual: Option<Sort>,
) -> Result<Came, String> {
    let mut said: HashMap<String, String> = headers
        .iter()
        .filter_map(|(k, v)| Some((k.strip_prefix("ce-")?.to_string(), plain(v))))
        .collect();
    // In this form that is the business of the header every call has.
    said.remove(OF_DATA);
    if !kind.is_empty() {
        said.insert(OF_DATA.into(), kind.to_string());
    }
    let raw = in_bytes(kind, body, usual);
    let data = match body.is_empty() || raw.is_some() {
        true => Value::Null,
        false => held(kind, body)?,
    };
    Ok(Came {
        raw,
        ..came(said, data)?
    })
}

/// Bytes that are read by the type of a line, by what they are said to be.
/// `usual`: what they are, where nothing says it.
pub fn in_bytes(kind: &str, bytes: &[u8], usual: Option<Sort>) -> Option<Raw> {
    let of = kind.split(';').next().unwrap_or("").trim();
    let unsaid = of.is_empty() || of.eq_ignore_ascii_case("application/octet-stream");
    let sort = Sort::of_content(kind).or(usual.filter(|_| unsaid))?;
    Some(Raw {
        sort,
        bytes: Some(bytes.to_vec()),
        writer: None,
    })
}

/// The data of an event: JSON as what it is, any other text as a text, and
/// what is no text in base64.
fn held(kind: &str, bytes: &[u8]) -> Result<Value, String> {
    if is_json(kind) {
        if let Some(v) = numbered(bytes) {
            return Ok(v);
        }
        return serde_json::from_slice(bytes)
            .map_err(|e| format!("the data of the event is not JSON: {e}"));
    }
    Ok(json!(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

/// JSON with the number of its schema before it, as a registry's tools write
/// it. (JSON itself never begins with a 0 that is no digit.)
pub fn numbered(bytes: &[u8]) -> Option<Value> {
    let (_, rest) = crate::coded::head(bytes)?;
    serde_json::from_slice(rest).ok()
}

fn came(mut said: HashMap<String, String>, data: Value) -> Result<Came, String> {
    let version = said.remove("specversion").unwrap_or_default();
    if version != VERSION {
        return Err(match version.is_empty() {
            true => "it is no CloudEvent: it says no `specversion`".into(),
            false => format!("a CloudEvent of version {version:?}, and {VERSION} is what is read"),
        });
    }
    let mut need = |k: &str| {
        said.remove(k)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("the event says no `{k}`"))
    };
    let (id, source, kind) = (need("id")?, need("source")?, need("type")?);
    let moment = |k: &str, v: Option<String>| {
        v.map(|t| {
            crate::keep::moment(&t, None)
                .ok_or_else(|| format!("`{k}` of the event is {t:?}, no moment"))
        })
        .transpose()
    };
    let trail = said.remove(crate::attributes::TRAIL);
    let about = About {
        id: Some(id),
        kind: Some(kind.clone()),
        source: Some(source),
        subject: said.remove("subject").filter(|s| !s.is_empty()),
        time: moment("time", said.remove("time"))?,
        until: moment(EXPIRY, said.remove(EXPIRY))?,
        more: said
            .into_iter()
            .filter(|(k, v)| !DATA.contains(&k.as_str()) && !v.is_empty())
            .collect(),
        trail: vec![],
    };
    about.check()?;
    Ok(Came {
        kind,
        data,
        raw: None,
        about,
        trail,
    })
}

/// A value of a `ce-` header, whose signs that a header cannot hold are
/// written `%C3%A9`; it may stand between quotes.
fn plain(v: &str) -> String {
    let v = v.trim();
    let quoted = v.len() >= 2 && v.starts_with('"') && v.ends_with('"');
    let v = if quoted { &v[1..v.len() - 1] } else { v };
    let (bytes, mut out, mut i) = (v.as_bytes(), vec![], 0);
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b'\\', _) if quoted && i + 1 < bytes.len() => {
                out.push(bytes[i + 1]);
                i += 2;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The same the other way: what a header can hold of a value.
pub(crate) fn in_header(v: &str) -> String {
    let mut out = String::new();
    for b in v.bytes() {
        match b {
            b' ' | b'"' | b'%' | 0..=0x1f | 0x7f.. => out.push_str(&format!("%{b:02X}")),
            _ => out.push(b as char),
        }
    }
    out
}

/// An event to send.
pub struct Sent<'v> {
    /// Never another's from the same source.
    pub id: &'v str,
    pub source: &'v str,
    pub kind: &'v str,
    /// When it happened, in ms since 1970.
    pub at: u64,
    pub about: &'v About,
    /// Where it has been, in one line (`attributes::written`).
    pub trail: Option<String>,
    pub data: &'v Value,
    /// Its data as bytes, where it goes in no JSON, and what they are.
    pub bytes: Option<(&'static str, Vec<u8>)>,
}

impl Sent<'_> {
    /// Its attributes, each with its name.
    fn attributes(&self) -> Vec<(String, String)> {
        let stamp = crate::keep::stamp_ms;
        let mut all = vec![
            ("specversion".to_string(), VERSION.to_string()),
            ("id".into(), self.id.into()),
            (
                "source".into(),
                self.about.source.clone().unwrap_or(self.source.into()),
            ),
            ("type".into(), self.kind.into()),
            ("time".into(), stamp(self.about.time.unwrap_or(self.at))),
        ];
        all.extend(self.about.subject.clone().map(|s| ("subject".into(), s)));
        all.extend(self.about.until.map(|t| (EXPIRY.into(), stamp(t))));
        let trail = crate::attributes::TRAIL;
        let more = self.about.more.clone().into_iter();
        all.extend(more.filter(|(k, _)| k != OF_DATA && (k != trail || self.trail.is_none())));
        all.extend(self.trail.clone().map(|t| (trail.into(), t)));
        all
    }

    /// Of what sort its value is, and whether it goes as the text it is, not
    /// as JSON. Only a text can be of a sort that is not JSON.
    fn sort(&self) -> Result<(String, bool), String> {
        if let Some((kind, _)) = &self.bytes {
            // (Another name for the same: `avro/binary`.)
            return match self.about.more.get(OF_DATA) {
                Some(own) if Sort::of_content(own) != Sort::of_content(kind) => Err(format!(
                    "its `{OF_DATA}` is {own:?}, and its value goes as {kind}"
                )),
                Some(own) => Ok((own.clone(), false)),
                None => Ok((kind.to_string(), false)),
            };
        }
        let Some(kind) = self.about.more.get(OF_DATA) else {
            return Ok(("application/json".into(), false));
        };
        match (is_json(kind), self.data.is_string()) {
            (true, _) => Ok((kind.clone(), false)),
            (false, true) => Ok((kind.clone(), true)),
            (false, false) => Err(format!(
                "its `{OF_DATA}` is {kind:?}, and its value is no text: what is not a `Text` goes as JSON"
            )),
        }
    }

    /// Whole in the body: what the body is, and the body.
    pub fn whole(&self) -> Result<(&'static str, Vec<u8>), String> {
        let (kind, _) = self.sort()?;
        let mut v = json!({});
        for (k, x) in self.attributes() {
            v[k] = json!(x);
        }
        v[OF_DATA] = json!(kind);
        match &self.bytes {
            Some((_, b)) => {
                v["data_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(b));
            }
            None => v["data"] = self.data.clone(),
        }
        Ok((ONE, v.to_string().into_bytes()))
    }

    /// Its attributes as headers, and its data as the body.
    pub fn by_headers(&self) -> Result<(Headers, Vec<u8>), String> {
        let (kind, plain) = self.sort()?;
        let all = self.attributes().into_iter();
        let heads = all.map(|(k, v)| (format!("ce-{k}"), in_header(&v)));
        let heads = heads.chain([("content-type".to_string(), kind)]);
        let body = match (plain, self.data.as_str(), &self.bytes) {
            (_, _, Some((_, b))) => b.clone(),
            (true, Some(text), _) => text.to_string().into_bytes(),
            _ => self.data.to_string().into_bytes(),
        };
        Ok((heads.collect(), body))
    }
}

impl Sent<'_> {
    /// Its value alone, a text as it is.
    pub fn plain(&self) -> Result<(Headers, Vec<u8>), String> {
        if let Some((_, b)) = &self.bytes {
            return Ok((vec![("content-type".into(), self.sort()?.0)], b.clone()));
        }
        let said = self.about.more.contains_key(OF_DATA);
        let (kind, body) = match (said, self.data.as_str()) {
            (false, Some(text)) => ("text/plain".to_string(), text.to_string()),
            _ => match (self.sort()?, self.data.as_str()) {
                ((kind, true), Some(text)) => (kind, text.to_string()),
                ((kind, _), _) => (kind, self.data.to_string()),
            },
        };
        Ok((vec![("content-type".into(), kind)], body.into_bytes()))
    }
}

type Headers = Vec<(String, String)>;

#[cfg(test)]
mod tests {
    use super::*;

    fn heads(all: &[(&str, &str)]) -> HashMap<String, String> {
        let own = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        all.iter().map(own).collect()
    }

    /// The example of the specification's JSON format.
    #[test]
    fn an_event_is_read_whole_and_by_its_headers() {
        let body = br#"{"specversion":"1.0","type":"com.example.someevent","source":"/mycontext",
            "subject":null,"id":"C234-1234-1234","time":"2018-04-05T17:31:00Z",
            "comexampleextension1":"value","comexampleothervalue":5,
            "datacontenttype":"application/json","data":{"appinfoA":"abc","appinfoB":123}}"#;
        let one = read(&heads(&[("content-type", ONE)]), body, None).unwrap();
        assert_eq!(one.len(), 1);
        let e = &one[0];
        assert_eq!(e.kind, "com.example.someevent");
        assert_eq!(e.data, json!({"appinfoA": "abc", "appinfoB": 123}));
        assert_eq!(e.about.subject, None);
        assert_eq!(e.about.time, Some(1_522_949_460_000));
        assert_eq!(e.about.more["comexampleothervalue"], "5");
        assert_eq!(e.whole_id(), "/mycontext C234-1234-1234");
        let by = heads(&[
            ("content-type", "application/json"),
            ("ce-specversion", "1.0"),
            ("ce-type", "com.example.someevent"),
            ("ce-source", "/mycontext"),
            ("ce-id", "C234-1234-1234"),
            ("ce-time", "2018-04-05T17:31:00Z"),
            ("ce-comexampleextension1", "value"),
            ("ce-comexampleothervalue", "5"),
        ]);
        let two = read(&by, br#"{"appinfoA":"abc","appinfoB":123}"#, None).unwrap();
        assert_eq!(two, one);
    }

    #[test]
    fn several_come_at_once_and_data_is_what_it_says_it_is() {
        let body = br#"[{"specversion":"1.0","id":"1","source":"a","type":"t",
                "datacontenttype":"text/xml","data":"<much wow=\"xml\"/>"},
            {"specversion":"1.0","id":"2","source":"a","type":"t","data_base64":"eyJhIjoxfQ=="},
            {"specversion":"1.0","id":"3","source":"a","type":"t",
                "datacontenttype":"image/png","data_base64":"/9j/"}]"#;
        let all = read(
            &heads(&[("content-type", "application/cloudevents-batch+json")]),
            body,
            None,
        )
        .unwrap();
        assert_eq!(all[0].data, json!("<much wow=\"xml\"/>"));
        assert_eq!(all[1].data, json!({"a": 1}));
        assert_eq!(all[2].data, json!("/9j/"));
    }

    #[test]
    fn what_is_no_event_is_refused_with_what_it_lacks() {
        let of = |b: &str| read(&heads(&[]), b.as_bytes(), None).unwrap_err();
        assert!(of("{\"id\": \"1\"}").contains("no `specversion`"));
        assert!(of("{\"specversion\": \"0.1\"}").contains("\"0.1\""));
        let part = "{\"specversion\": \"1.0\", \"id\": \"1\", \"type\": \"t\"}";
        assert!(of(part).contains("no `source`"));
        assert!(of("nothing").contains("not JSON"));
    }

    #[test]
    fn what_is_sent_is_read_back_the_same_either_way() {
        let about = About {
            subject: Some("orders/\"7\"".into()),
            until: Some(1_800_000_000_123),
            more: [("region".to_string(), "île".to_string())].into(),
            ..About::default()
        };
        let data = json!({"n": 1, "of": "é"});
        let e = Sent {
            trail: None,
            bytes: None,
            id: "order_placed/A 1%é",
            source: "https://shop.example",
            kind: "order_placed",
            at: 1_700_000_000_456,
            about: &about,
            data: &data,
        };
        let (kind, body) = e.whole().unwrap();
        let one = read(&heads(&[("content-type", kind)]), &body, None)
            .unwrap()
            .remove(0);
        let (by, body) = e.by_headers().unwrap();
        assert!(by.iter().all(|(_, v)| v.is_ascii()));
        let two = read(&by.into_iter().collect(), &body, None)
            .unwrap()
            .remove(0);
        assert_eq!(one, two);
        assert_eq!(one.data, data);
        assert_eq!(one.about.id.as_deref(), Some("order_placed/A 1%é"));
        assert_eq!(one.about.subject, about.subject);
        assert_eq!(one.about.until, about.until);
        assert_eq!(one.about.more["region"], "île");
        assert_eq!(one.about.more["datacontenttype"], "application/json");
        assert_eq!(one.about.kind.as_deref(), Some("order_placed"));
        assert_eq!(one.about.time, Some(1_700_000_000_456));
        assert_eq!(one.about.source.as_deref(), Some("https://shop.example"));
    }

    #[test]
    fn a_text_goes_as_what_its_sender_says_it_is() {
        let of = |kind: &str, data: &Value| {
            let about = About {
                more: [(OF_DATA.to_string(), kind.to_string())].into(),
                ..About::default()
            };
            let e = Sent {
                trail: None,
                bytes: None,
                id: "1",
                source: "https://shop.example",
                kind: "t",
                at: 0,
                about: &about,
                data,
            };
            Ok::<_, String>((e.whole()?, e.by_headers()?))
        };
        let xml = json!("<order id=\"7\"/>");
        let ((kind, whole), (by, body)) = of("application/xml", &xml).unwrap();
        assert_eq!(body, b"<order id=\"7\"/>");
        let said: Vec<_> = by.iter().filter(|(k, _)| k.contains("content")).collect();
        assert_eq!(said, [&("content-type".into(), "application/xml".into())]);
        let one = read(&heads(&[("content-type", kind)]), &whole, None).unwrap();
        let two = read(&by.into_iter().collect(), &body, None).unwrap();
        assert_eq!(one, two);
        assert_eq!(one[0].data, xml);
        assert_eq!(one[0].about.more[OF_DATA], "application/xml");
        // A kind of JSON is sent as JSON; what is no text cannot be XML.
        let (_, (_, body)) = of("application/vnd.shop+json", &json!([1])).unwrap();
        assert_eq!(body, b"[1]");
        assert!(of("application/xml", &json!([1]))
            .unwrap_err()
            .contains("no text"));
    }
}
