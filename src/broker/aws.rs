//! Amazon's: a message goes to a queue of SQS, and is heard there; or to a
//! topic of SNS, which gives it to its queues. Both are web services, whose
//! requests are signed (Signature Version 4) and never hold the secret.
//!
//! ```text
//! url: "sqs://sqs.eu-west-1.amazonaws.com/123456789012"
//! key: AWS_KEY                                  // ACCESS_KEY_ID:SECRET[:SESSION_TOKEN]
//! ```

use super::cloud::{self, Brought, Web};
use super::{header_name, Address, Came, Hearer, Kind, Mark, Not, Out, Sender, Who, ANSWER};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

/// How long a message is kept from others once it was given.
const HELD: u64 = 60;
/// How long the service waits for one to come.
const ASKED: u64 = 20;
/// The most attributes a message has.
const MOST: usize = 10;

#[derive(Clone)]
struct Aws {
    web: Web,
    /// `sqs` or `sns`, as a signature names it.
    service: &'static str,
    region: String,
    /// The number of the account, and what stands around it.
    account: String,
    id: String,
    secret: String,
    session: Option<String>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn mac(key: &[u8], over: &str) -> Vec<u8> {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    ring::hmac::sign(&k, over.as_bytes()).as_ref().to_vec()
}

/// The region a host is of: `sqs.eu-west-1.amazonaws.com`.
fn region(host: &str) -> Option<&str> {
    host.split(['.', ':']).find(|l| {
        let mut w = l.split('-');
        let first = w.next().unwrap_or("");
        let last = l.rsplit('-').next().unwrap_or("");
        l.split('-').count() >= 3
            && first.len() == 2
            && first.chars().all(|c| c.is_ascii_lowercase())
            && last.len() == 1
            && last.chars().all(|c| c.is_ascii_digit())
    })
}

/// The headers that sign a request: a post to `/`, at this moment.
fn signed(
    who: (&str, &str, Option<&str>),
    (service, region, host): (&str, &str, &str),
    headers: &[(String, String)],
    body: &[u8],
    at: chrono::DateTime<chrono::Utc>,
) -> Vec<(String, String)> {
    let (id, secret, session) = who;
    let (stamp, day) = (
        at.format("%Y%m%dT%H%M%SZ").to_string(),
        at.format("%Y%m%d").to_string(),
    );
    let mut all: Vec<(String, String)> = headers.to_vec();
    all.push(("x-amz-date".into(), stamp.clone()));
    if let Some(t) = session {
        all.push(("x-amz-security-token".into(), t.into()));
    }
    let mut over = all.clone();
    over.push(("host".into(), host.into()));
    over.sort();
    let names: Vec<&str> = over.iter().map(|(k, _)| k.as_str()).collect();
    let names = names.join(";");
    let lines: String = over.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let what = format!(
        "POST\n/\n\n{lines}\n{names}\n{}",
        hex(&Sha256::digest(body))
    );
    let scope = format!("{day}/{region}/{service}/aws4_request");
    let text = format!(
        "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
        hex(&Sha256::digest(what))
    );
    let mut key = format!("AWS4{secret}").into_bytes();
    for part in [day.as_str(), region, service, "aws4_request"] {
        key = mac(&key, part);
    }
    let sig = hex(&mac(&key, &text));
    all.push((
        "authorization".into(),
        format!("AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={names}, Signature={sig}"),
    ));
    all
}

impl Aws {
    fn new(a: &Address) -> Result<Aws, String> {
        let held = a.key.as_deref().map(str::to_string).or_else(|| {
            let (u, p) = (a.user.as_ref()?, a.password.as_ref()?);
            Some(format!("{u}:{p}"))
        });
        let held = held.ok_or_else(|| lacks_key().to_string())?;
        let mut parts = held.splitn(3, ':').map(str::trim);
        let (Some(id), Some(secret), session) = (parts.next(), parts.next(), parts.next()) else {
            return Err(lacks_key().into());
        };
        let web = Web::new(a);
        let of = |k: &str| {
            let mut all = a.query.split('&').filter_map(|p| p.split_once('='));
            all.find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        let region = of("region")
            .or_else(|| region(web.host()).map(String::from))
            .unwrap_or_else(|| "us-east-1".into());
        Ok(Aws {
            service: if a.kind == Kind::Sns { "sns" } else { "sqs" },
            region,
            account: a.path.trim_matches('/').to_string(),
            id: id.into(),
            secret: secret.into(),
            session: session.map(String::from),
            web,
        })
    }

    fn post(
        &self,
        headers: Vec<(String, String)>,
        body: &[u8],
        wait: Duration,
    ) -> Result<Option<(u16, String)>, String> {
        let all = signed(
            (&self.id, &self.secret, self.session.as_deref()),
            (self.service, &self.region, self.web.host()),
            &headers,
            body,
            chrono::Utc::now(),
        );
        self.web.ask("POST", "/", &all, body, wait)
    }

    /// One thing asked of SQS. What it does not grant is its short name and
    /// what it says of it.
    fn sqs(&self, action: &str, body: &Value, wait: Duration) -> Result<Value, (String, String)> {
        let headers = vec![
            ("content-type".into(), "application/x-amz-json-1.0".into()),
            ("x-amz-target".into(), format!("AmazonSQS.{action}")),
        ];
        let web = |m: String| (String::new(), m);
        let said = self
            .post(headers, body.to_string().as_bytes(), wait)
            .map_err(web)?;
        let Some((code, text)) = said else {
            return Err(web(format!("{} does not answer", self.web.host())));
        };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if code == 200 {
            return Ok(v);
        }
        let name = v["__type"].as_str().unwrap_or("");
        let name = name.rsplit('#').next().unwrap_or("").to_string();
        let why = (v["message"].as_str().or(v["Message"].as_str())).unwrap_or("");
        let why = match (name.as_str(), why) {
            ("", "") => format!("{} answered {code}", self.web.host()),
            (n, "") => format!("{n} ({code})"),
            ("", w) => format!("{w} ({code})"),
            (n, w) => format!("{n}: {w}"),
        };
        Err((name, why))
    }

    /// The address a queue is known by.
    fn queue(&self, name: &str) -> Result<String, String> {
        if !self.account.is_empty() {
            return Ok(format!("{}/{}/{name}", self.web.base, self.account));
        }
        let got = self
            .sqs("GetQueueUrl", &json!({"QueueName": name}), ANSWER)
            .map_err(|(_, m)| format!("\"{name}\": {m}"))?;
        (got["QueueUrl"].as_str().map(String::from))
            .ok_or_else(|| format!("\"{name}\": it does not say where the queue is"))
    }

    fn arn(&self, topic: &str) -> String {
        let of = match self.region.split('-').next() {
            Some("cn") => "aws-cn",
            _ if self.region.starts_with("us-gov-") => "aws-us-gov",
            _ => "aws",
        };
        format!("arn:{of}:sns:{}:{}:{topic}", self.region, self.account)
    }
}

pub(super) fn lacks_key() -> &'static str {
    "a request to Amazon is signed: `key:` names the variable that holds `ACCESS_KEY_ID:SECRET`, or `ACCESS_KEY_ID:SECRET:SESSION_TOKEN`"
}

/// An id as SQS and SNS take one: they know it again for five minutes.
fn known(id: &str) -> String {
    hex(&Sha256::digest(id))
}

pub struct Sending {
    aws: Aws,
    queues: HashMap<String, String>,
}

/// The attributes of a message: its headers. One with no value has no place
/// there.
fn attributes(m: &Out) -> Result<Vec<(String, String)>, Not> {
    let mut all: Vec<(String, String)> = m.headers.to_vec();
    if let Some(k) = m.key {
        all.push(("partitionkey".into(), k.into()));
    }
    all.retain(|(_, v)| !v.is_empty());
    let ok = |n: &str| {
        n.len() <= 256
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    match all.iter().find(|(n, _)| !ok(n)) {
        Some((n, _)) => Err(Not::Refused(format!(
            "its header `{n}`: an attribute's name is letters, digits, `-`, `_` and `.`"
        ))),
        None if all.len() > MOST => Err(Not::Refused(format!(
            "it has {} headers, and a message there has at most {MOST}: leave `form` out, and the event is whole in the message",
            all.len()
        ))),
        None => Ok(all),
    }
}

impl Sending {
    pub fn open(a: &Address) -> Result<Sending, String> {
        Ok(Sending {
            aws: Aws::new(a)?,
            queues: HashMap::new(),
        })
    }

    fn queue(&mut self, m: &Out, body: &str) -> Result<(), Not> {
        let at = match self.queues.get(m.to) {
            Some(at) => at.clone(),
            None => self.aws.queue(m.to).map_err(Not::Yet)?,
        };
        let heads = attributes(m)?.into_iter().map(|(k, v)| {
            let v = json!({"DataType": "String", "StringValue": v});
            (k, v)
        });
        let mut want = json!({
            "QueueUrl": at,
            "MessageBody": body,
            "MessageAttributes": heads.collect::<serde_json::Map<_, _>>(),
        });
        if m.to.ends_with(".fifo") {
            want["MessageGroupId"] = json!(known(m.key.unwrap_or("")));
            want["MessageDeduplicationId"] = json!(known(m.id));
        }
        match self.aws.sqs("SendMessage", &want, ANSWER) {
            Ok(_) => {
                self.queues.insert(m.to.to_string(), at);
                Ok(())
            }
            Err((name, why)) => Err(match name.as_str() {
                "InvalidMessageContents" | "InvalidParameterValue" | "InvalidAttributeValue" => {
                    Not::Refused(why)
                }
                _ => Not::Yet(format!("\"{}\": {why}", m.to)),
            }),
        }
    }

    fn topic(&self, m: &Out, body: &str) -> Result<(), Not> {
        let mut form = vec![
            ("Action".to_string(), "Publish".to_string()),
            ("Version".into(), "2010-03-31".into()),
            ("TopicArn".into(), self.aws.arn(m.to)),
            ("Message".into(), body.into()),
        ];
        for (i, (k, v)) in attributes(m)?.into_iter().enumerate() {
            let at = format!("MessageAttributes.entry.{}", i + 1);
            form.push((format!("{at}.Name"), k));
            form.push((format!("{at}.Value.DataType"), "String".into()));
            form.push((format!("{at}.Value.StringValue"), v));
        }
        if m.to.ends_with(".fifo") {
            form.push(("MessageGroupId".into(), known(m.key.unwrap_or(""))));
            form.push(("MessageDeduplicationId".into(), known(m.id)));
        }
        let form: Vec<String> = (form.iter())
            .map(|(k, v)| format!("{}={}", crate::live::encoded(k), crate::live::encoded(v)))
            .collect();
        let kind = "application/x-www-form-urlencoded; charset=utf-8".to_string();
        let said = self
            .aws
            .post(
                vec![("content-type".into(), kind)],
                form.join("&").as_bytes(),
                ANSWER,
            )
            .map_err(Not::Yet)?;
        let Some((code, text)) = said else {
            let m = format!("{} does not answer", self.aws.web.host());
            return Err(Not::Yet(m));
        };
        if code == 200 {
            return Ok(());
        }
        let of = |tag: &str| {
            let (_, rest) = text.split_once(&format!("<{tag}>"))?;
            Some(rest.split_once('<')?.0.to_string())
        };
        let name = of("Code").unwrap_or_default();
        let why = match of("Message") {
            Some(w) => format!("{name}: {w}"),
            None => format!("{} answered {code}", self.aws.web.host()),
        };
        Err(match name.as_str() {
            "InvalidParameterValue" | "ParameterValueInvalid" => Not::Refused(why),
            _ => Not::Yet(format!("\"{}\": {why}", m.to)),
        })
    }
}

impl Sender for Sending {
    fn send(&mut self, m: &Out) -> Result<(), Not> {
        let body = match std::str::from_utf8(m.body) {
            Ok("") => return Err(Not::Refused("a message there has something in it".into())),
            Ok(s) => s,
            Err(_) => return Err(Not::Refused("a message there is a text".into())),
        };
        match self.aws.service {
            "sns" => self.topic(m, body),
            _ => self.queue(m, body),
        }
    }
}

/// A message as SQS gives it.
fn came(m: &Value, queue: &str, i: usize) -> Option<Came> {
    let text = |v: &Value| v.as_str().map(String::from);
    let mut headers: HashMap<String, String> = HashMap::new();
    for (k, v) in m["MessageAttributes"].as_object().into_iter().flatten() {
        if let Some(v) = text(&v["StringValue"]) {
            headers.insert(header_name(k), v);
        }
    }
    let mut body = text(&m["Body"])?;
    // What a topic of SNS gave the queue is in a letter of its own, unless
    // the queue asked for it as it was sent.
    let letter: Option<Value> = (body.starts_with('{') && body.contains("\"TopicArn\""))
        .then(|| serde_json::from_str(&body).ok())
        .flatten();
    if let Some(l) = letter.filter(|l| l["Type"] == "Notification" && l["Message"].is_string()) {
        for (k, v) in l["MessageAttributes"].as_object().into_iter().flatten() {
            if let Some(v) = text(&v["Value"]) {
                headers.insert(header_name(k), v);
            }
        }
        if let Some(s) = text(&l["Subject"]) {
            headers.entry("subject".into()).or_insert(s);
        }
        let from = text(&l["TopicArn"]).unwrap_or_default();
        headers.insert(
            "snstopic".into(),
            from.rsplit(':').next().unwrap_or("").to_string(),
        );
        body = text(&l["Message"])?;
    }
    Some(Came {
        topic: queue.to_string(),
        key: headers.remove("partitionkey"),
        by: Some(i),
        id: text(&m["MessageId"]),
        headers,
        body: body.into_bytes(),
        mark: Mark::Text(format!("{i} {}", m["ReceiptHandle"].as_str()?)),
    })
}

pub struct Hearing {
    aws: Aws,
    queues: Vec<String>,
    brought: Brought,
    given: Option<String>,
}

/// Lets others have at once what was given and nobody dealt with.
fn let_go(aws: &Aws, queue: &str, handle: &str) {
    let want = json!({"QueueUrl": queue, "ReceiptHandle": handle, "VisibilityTimeout": 0});
    let _ = aws.sqs("ChangeMessageVisibility", &want, Duration::from_secs(3));
}

impl Hearing {
    pub fn open(a: &Address, topics: &[String], _: &Who) -> Result<Hearing, String> {
        let aws = Aws::new(a)?;
        let mut queues = vec![];
        for t in topics {
            let at = aws.queue(t)?;
            // Whether it is there, and may be read: said before anything
            // waits for it.
            let want = json!({"QueueUrl": at, "MaxNumberOfMessages": 1, "WaitTimeSeconds": 0,
                              "VisibilityTimeout": 0});
            (aws.sqs("ReceiveMessage", &want, ANSWER)).map_err(|(_, m)| format!("\"{t}\": {m}"))?;
            queues.push(at);
        }
        let (by, at, names) = (aws.clone(), queues.clone(), topics.to_vec());
        let get = move |i: usize| {
            let want = json!({
                "QueueUrl": at[i],
                "MaxNumberOfMessages": 10,
                "WaitTimeSeconds": ASKED,
                "VisibilityTimeout": HELD,
                "MessageAttributeNames": ["All"],
            });
            let wait = Duration::from_secs(ASKED) + ANSWER;
            let got = (by.sqs("ReceiveMessage", &want, wait))
                .map_err(|(_, m)| format!("\"{}\": {m}", names[i]))?;
            let all = got["Messages"].as_array().into_iter().flatten();
            Ok(all.filter_map(|m| came(m, &names[i], i)).collect())
        };
        let (by, at) = (aws.clone(), queues.clone());
        let back = move |_, all: Vec<Came>| {
            for m in all {
                if let Mark::Text(mark) = &m.mark {
                    if let Some((i, handle)) = mark.split_once(' ') {
                        let_go(&by, &at[i.parse::<usize>().unwrap_or(0)], handle);
                    }
                }
            }
        };
        Ok(Hearing {
            brought: cloud::each(topics.len(), get, back),
            aws,
            queues,
            given: None,
        })
    }

    fn of<'m>(&self, mark: &'m str) -> Option<(&String, &'m str)> {
        let (i, handle) = mark.split_once(' ')?;
        Some((self.queues.get(i.parse::<usize>().ok()?)?, handle))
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
            if let Some((queue, handle)) = self.of(&m) {
                let_go(&self.aws, queue, handle);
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
        let Some((queue, handle)) = self.of(mark) else {
            return Ok(());
        };
        let want = json!({"QueueUrl": queue, "ReceiptHandle": handle});
        (self.aws.sqs("DeleteMessage", &want, ANSWER))
            .map(|_| ())
            .map_err(|(_, m)| m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Amazon's own library (botocore) writes for the same request.
    #[test]
    fn a_request_is_signed_as_amazon_does() {
        use chrono::TimeZone as _;
        let at = chrono::Utc.with_ymd_and_hms(2026, 12, 26, 7, 8, 9).unwrap();
        let headers = [
            (
                "content-type".to_string(),
                "application/x-amz-json-1.0".to_string(),
            ),
            ("x-amz-target".into(), "AmazonSQS.GetQueueUrl".into()),
        ];
        for (session, names, sig) in [
            (
                None,
                "content-type;host;x-amz-date;x-amz-target",
                "65d15088f31bb87c1d3303261b5717db27ff3ff54f8aad2cc4ccb55deff0cfa8",
            ),
            (
                Some("TOKEN/1+2="),
                "content-type;host;x-amz-date;x-amz-security-token;x-amz-target",
                "2b1fb1e9a0e0bba8c08b897a95a83640e29d290ec2a125d2e653e95ae631bc0b",
            ),
        ] {
            let all = signed(
                (
                    "AKIDEXAMPLE",
                    "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
                    session,
                ),
                ("sqs", "eu-west-1", "sqs.eu-west-1.amazonaws.com"),
                &headers,
                br#"{"QueueName":"orders"}"#,
                at,
            );
            let last = all.last().unwrap();
            let of = "AKIDEXAMPLE/20261226/eu-west-1/sqs/aws4_request";
            let want =
                format!("AWS4-HMAC-SHA256 Credential={of}, SignedHeaders={names}, Signature={sig}");
            assert_eq!((last.0.as_str(), &last.1), ("authorization", &want));
        }
    }

    #[test]
    fn a_host_names_its_region() {
        for (host, is) in [
            ("sqs.eu-west-1.amazonaws.com", Some("eu-west-1")),
            ("sns.us-gov-west-1.amazonaws.com", Some("us-gov-west-1")),
            ("sqs.cn-north-1.amazonaws.com.cn", Some("cn-north-1")),
            (
                "vpce-0a1-b2.sqs.ap-southeast-2.vpce.amazonaws.com",
                Some("ap-southeast-2"),
            ),
            ("127.0.0.1:4566", None),
            ("queue.shop.example", None),
        ] {
            assert_eq!(region(host), is, "{host}");
        }
    }

    #[test]
    fn what_a_topic_gave_a_queue_is_read_as_it_was_sent() {
        let letter = json!({
            "Type": "Notification", "MessageId": "m-2", "Subject": "moved",
            "TopicArn": "arn:aws:sns:eu-west-1:123456789012:parcels",
            "Message": "{\"number\":\"P1\"}",
            "MessageAttributes": {"ce-type": {"Type": "String", "Value": "x.y"}},
        });
        let m = json!({"MessageId": "m-1", "ReceiptHandle": "h", "Body": letter.to_string()});
        let c = came(&m, "desk", 0).unwrap();
        assert_eq!(c.body, br#"{"number":"P1"}"#);
        assert_eq!(c.headers["ce-type"], "x.y");
        assert_eq!(c.headers["snstopic"], "parcels");
        assert_eq!((c.topic.as_str(), c.id.as_deref()), ("desk", Some("m-1")));
        // A message that only looks like one.
        let m = json!({"MessageId": "m-1", "ReceiptHandle": "h", "Body": "{\"TopicArn\": 1}"});
        assert_eq!(came(&m, "desk", 0).unwrap().body, b"{\"TopicArn\": 1}");
    }
}
