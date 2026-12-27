//! Requests that a cloud wants signed: `aws { id: AWS_ACCESS_KEY_ID  secret:
//! AWS_SECRET_ACCESS_KEY }` (Amazon's Signature Version 4) and `oci { tenancy:
//! ...  user: ...  fingerprint: ...  key: OCI_KEY }` (Oracle's HTTP
//! signatures). No request holds the secret: it holds a signature of this very
//! request, good for some minutes, worked out as it leaves. With `identity:
//! machine` or `profile: "work"` the keys are those that the cloud gives the
//! machine, or that its own tools have been told (`src/identity.rs`).

use sha2::{Digest, Sha256};
use url::Url;

/// A setting of `aws { ... }` or of `oci { ... }`.
pub struct Setting {
    pub name: &'static str,
    /// Whether it may be written in the program, and not only be a variable.
    pub written: bool,
    pub must: bool,
    pub like: &'static str,
}

const fn setting(name: &'static str, written: bool, must: bool, like: &'static str) -> Setting {
    Setting {
        name,
        written,
        must,
        like,
    }
}

/// The words of requests that are signed.
pub const WORDS: [&str; 2] = ["aws", "oci"];

const AWS: [Setting; 7] = [
    setting("id", false, true, "AWS_ACCESS_KEY_ID"),
    setting("secret", false, true, "AWS_SECRET_ACCESS_KEY"),
    setting("session", false, false, "AWS_SESSION_TOKEN"),
    setting("region", true, false, "\"eu-west-1\""),
    setting("service", true, false, "\"execute-api\""),
    setting("identity", true, false, "machine"),
    setting("profile", true, false, "\"work\""),
];

const OCI: [Setting; 7] = [
    setting("tenancy", true, true, "OCI_TENANCY"),
    setting("user", true, true, "OCI_USER"),
    setting("fingerprint", true, true, "OCI_FINGERPRINT"),
    setting("key", false, true, "OCI_KEY"),
    setting("token", false, true, "OCI_TOKEN"),
    setting("identity", true, false, "machine"),
    setting("profile", true, false, "\"DEFAULT\""),
];

/// The words that a block of this name may hold.
pub fn words(word: &str) -> Vec<&'static str> {
    holds(word).iter().map(|s| s.name).collect()
}

/// The ways to say who asks, each by all that it takes.
fn ways(word: &str) -> &'static [&'static [&'static str]] {
    match word {
        "aws" => &[&["id", "secret"], &["identity"], &["profile"]],
        _ => &[
            &["tenancy", "user", "fingerprint", "key"],
            &["token", "key"],
            &["identity"],
            &["profile"],
        ],
    }
}

/// What is wrong with who a block says is asking: `there` tells what it has.
pub fn who(word: &str, there: &dyn Fn(&str) -> bool) -> Option<String> {
    let all = ways(word);
    // The way it began to say, by the first word that is of no other.
    let of = |s: &str| all.iter().filter(|w| w.contains(&s)).count();
    let said = |w: &&&[&str]| w.iter().any(|s| of(s) == 1 && there(s));
    let begun: Vec<_> = all.iter().filter(said).collect();
    let name = |w: &[&str]| {
        let one = w.iter().find(|s| of(s) == 1 && there(s)).unwrap_or(&w[0]);
        format!("`{one}`")
    };
    match begun.as_slice() {
        [a, b, ..] => Some(format!(
            "says who asks in two ways, with {} and with {}",
            name(a),
            name(b)
        )),
        [one] => {
            let lacks = one.iter().find(|s| !there(s));
            let beside = |s: &&&str| there(s) && !one.contains(s);
            let told = |s: &&&str| one.len() == 1 && beside(s);
            let odd = ["session", "key"].iter().find(told);
            match (lacks, odd) {
                (Some(x), _) => Some(format!("does not say its `{x}`")),
                (_, Some(x)) => Some(format!(
                    "has a `{x}`, which goes with a key that is told, and {} says where the key is",
                    name(one)
                )),
                _ => None,
            }
        }
        [] => {
            let first = all[0].iter().find(|s| !there(s)).unwrap_or(&all[0][0]);
            Some(format!("does not say its `{first}`"))
        }
    }
}

/// Whether it goes by who this machine is, and not by what the program names.
pub fn of_machine(s: &crate::ast::Signed) -> bool {
    (s.says.iter()).any(|(k, _)| ["identity", "profile"].contains(k))
}

/// What the block of this word holds.
pub fn holds(word: &str) -> &'static [Setting] {
    match word {
        "aws" => &AWS,
        _ => &OCI,
    }
}

/// The least that is written of one: `aws { id: AWS_ACCESS_KEY_ID ... }`.
pub fn form(word: &str) -> String {
    let its = |n: &&str| holds(word).iter().find(|s| s.name == *n);
    let all = ways(word)[0].iter().filter_map(its);
    let all: Vec<String> = all.map(|s| format!("{}: {}", s.name, s.like)).collect();
    all.join("  ")
}

/// What the block of this word holds, in words.
pub fn named(word: &str) -> String {
    let all: Vec<String> = holds(word)
        .iter()
        .map(|s| format!("`{}`", s.name))
        .collect();
    let (last, all) = all.split_last().expect("each holds something");
    format!("{} and {last}", all.join(", "))
}

/// What a signature of Amazon's needs to know and neither the program nor the
/// host of this address says.
pub fn unsaid(s: &crate::ast::Signed, url: Option<&str>) -> Option<String> {
    let url = url.filter(|_| s.word == "aws")?;
    if of_host(&crate::net::host_of(url)).is_some() || crate::hosts::whole(url).is_some() {
        return None;
    }
    let lacks = |x: &&str| !s.says.iter().any(|(k, _)| k == x);
    let gone: Vec<&str> = ["region", "service"]
        .into_iter()
        .filter(|x| lacks(x))
        .collect();
    (!gone.is_empty()).then(|| {
        format!(
            "its host is none of Amazon's own, which say the service and the region that a request is signed for: say {} (`aws {{ ...  region: \"eu-west-1\"  service: \"execute-api\" }}`)",
            gone.iter().map(|g| format!("`{g}`")).collect::<Vec<_>>().join(" and ")
        )
    })
}

/// Whether nothing is signed without it, where it is named.
pub fn must(setting: &str) -> bool {
    AWS.iter().chain(&OCI).all(|s| s.name != setting || s.must)
}

/// What a setting that is no secret says here: as it is written, or what its
/// variable holds.
pub fn said(s: &crate::ast::Signed, setting: &str) -> Option<String> {
    use crate::ast::Written;
    let (_, say) = s.says.iter().find(|(k, _)| *k == setting)?;
    let text = match say {
        Written::Text(t) => Some(t.clone()),
        Written::Var(k) => std::env::var(&k.var).ok(),
    };
    text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// Whether what it holds opens something.
pub fn hides(setting: &str) -> bool {
    ["secret", "session", "key", "token"].contains(&setting)
}

/// What one signs with, its variables read.
pub enum Held {
    Aws {
        id: String,
        secret: String,
        /// Of keys that are good for an hour or so.
        session: Option<String>,
        /// Read off the host where the program does not say it.
        region: Option<String>,
        service: Option<String>,
    },
    Oci {
        /// `tenancy/user/fingerprint`, or `ST$` and a token.
        id: String,
        key: crate::login::Key,
    },
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn mac(key: &[u8], over: &str) -> Vec<u8> {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    ring::hmac::sign(&k, over.as_bytes()).as_ref().to_vec()
}

/// Whether a label of a host names a region: `eu-west-1`, `us-gov-east-1`.
fn is_region(l: &str) -> bool {
    let words: Vec<&str> = l.split('-').collect();
    let (first, last) = (words[0], words[words.len() - 1]);
    words.len() >= 3
        && first.len() == 2
        && first.chars().all(|c| c.is_ascii_lowercase())
        && !last.is_empty()
        && last.chars().all(|c| c.is_ascii_digit())
}

/// The region a host is of.
pub fn region(host: &str) -> Option<&str> {
    host.split(['.', ':']).find(|l| is_region(l))
}

/// The service and the region a host of Amazon's is of:
/// `sqs.eu-west-1.amazonaws.com`, `a1b2.execute-api.us-east-1.amazonaws.com`.
/// None of a host that is not Amazon's.
pub fn of_host(host: &str) -> Option<(String, String)> {
    const ENDS: [&str; 5] = [
        ".amazonaws.com",
        ".amazonaws.com.cn",
        ".api.aws",
        ".on.aws",
        ".amazonaws.eu",
    ];
    let host = host.to_ascii_lowercase();
    let own = ENDS.iter().find_map(|e| host.strip_suffix(e))?;
    let labels: Vec<&str> = own.split('.').collect();
    let at = labels.iter().position(|l| is_region(l));
    // `dynamodb.eu-west-1`, `s3.dualstack.eu-west-1`; `iam` alone.
    let before = &labels[..at.unwrap_or(labels.len())];
    let one = before.iter().rev().find(|l| **l != "dualstack")?;
    // The name a signature has for it, where the host has another.
    let service = match *one {
        "bedrock-runtime" | "bedrock-agent" | "bedrock-agent-runtime" => "bedrock",
        "lambda-url" => "lambda",
        "email" => "ses",
        "iot" if before.first().is_some_and(|l| l.starts_with("data")) => "iotdata",
        s if s == "s3" || s.starts_with("s3-") => "s3",
        s => s,
    };
    let region = at.map_or("us-east-1", |i| labels[i]);
    Some((service.to_string(), region.to_string()))
}

/// As a signature writes it: letters, digits, `-`, `.`, `_` and `~` stand.
fn strict(text: &[u8], out: &mut String) {
    for b in text {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

/// What an address holds, its `%20` read.
fn read(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let two = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match two.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) if b[i] == b'%' => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    out
}

/// The path as it is signed. What S3 holds has any name, and its path is
/// taken as it stands; any other service signs over what is sent.
fn path(of: &str, service: &str) -> String {
    let mut out = String::new();
    if service == "s3" {
        for (i, one) in of.split('/').enumerate() {
            if i > 0 {
                out.push('/');
            }
            strict(&read(one), &mut out);
        }
    } else {
        for one in of.split('/').filter(|s| !s.is_empty()) {
            out.push('/');
            strict(one.as_bytes(), &mut out);
        }
        if of.ends_with('/') {
            out.push('/');
        }
    }
    match out.is_empty() {
        true => "/".into(),
        false => out,
    }
}

fn query(of: &str) -> String {
    let mut all: Vec<(String, String)> = (of.split('&').filter(|p| !p.is_empty()))
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let (mut name, mut value) = (String::new(), String::new());
            strict(&read(k), &mut name);
            strict(&read(v), &mut value);
            (name, value)
        })
        .collect();
    all.sort();
    let all: Vec<String> = all.iter().map(|(k, v)| format!("{k}={v}")).collect();
    all.join("&")
}

/// The host as the request says it.
fn host(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    match url.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    }
}

fn header<'h>(headers: &'h [(String, String)], name: &str) -> Option<&'h str> {
    let one = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name));
    one.map(|(_, v)| v.as_str())
}

/// The headers that sign a request. `headers`: those it has already. `at`:
/// now.
pub fn signed(
    by: &Held,
    (method, url): (&str, &str),
    headers: &[(String, String)],
    body: &[u8],
    at: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<(String, String)>, String> {
    let shown = crate::net::hide(url);
    let url = Url::parse(url).map_err(|e| format!("{shown}: {e}"))?;
    match by {
        Held::Aws {
            id,
            secret,
            session,
            region,
            service,
        } => {
            let of = of_host(url.host_str().unwrap_or(""));
            let its = |said: &Option<String>, i: usize, what: &str| {
                let own = of.as_ref().map(|(s, r)| if i == 0 { s } else { r });
                said.as_ref().or(own).cloned().ok_or_else(|| {
                    format!("{shown}: its host does not say of which {what} it is, and a signature does: say `{what}: \"...\"` in `aws {{ ... }}`")
                })
            };
            let (service, region) = (its(service, 0, "service")?, its(region, 1, "region")?);
            let who = (id.as_str(), secret.as_str(), session.as_deref());
            Ok(aws(
                who,
                (&service, &region),
                (method, &url),
                headers,
                body,
                at,
            ))
        }
        Held::Oci { id, key } => oci((id, key), (method, &url), headers, body, at),
    }
}

/// Amazon's: who asks, for which service and region, when.
pub fn aws(
    (id, secret, session): (&str, &str, Option<&str>),
    (service, region): (&str, &str),
    (method, url): (&str, &Url),
    headers: &[(String, String)],
    body: &[u8],
    at: chrono::DateTime<chrono::Utc>,
) -> Vec<(String, String)> {
    let (stamp, day) = (
        at.format("%Y%m%dT%H%M%SZ").to_string(),
        at.format("%Y%m%d").to_string(),
    );
    let sum = hex(&Sha256::digest(body));
    let mut own: Vec<(String, String)> = vec![("x-amz-date".into(), stamp.clone())];
    if let Some(t) = session {
        own.push(("x-amz-security-token".into(), t.into()));
    }
    if service == "s3" {
        own.push(("x-amz-content-sha256".into(), sum.clone()));
    }
    let is_ours = |k: &str| own.iter().any(|(o, _)| o == k);
    let signs = |k: &str| k == "content-type" || k.starts_with("x-amz-");
    let mut over: Vec<(String, String)> = (headers.iter())
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .filter(|(k, _)| signs(k) && !is_ours(k))
        // One blank for several.
        .map(|(k, v)| (k, v.split_whitespace().collect::<Vec<_>>().join(" ")))
        .chain(own.iter().cloned())
        .chain([("host".to_string(), host(url))])
        .collect();
    over.sort();
    let names: Vec<&str> = over.iter().map(|(k, _)| k.as_str()).collect();
    let names = names.join(";");
    let lines: String = over.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let what = format!(
        "{}\n{}\n{}\n{lines}\n{names}\n{sum}",
        method.to_ascii_uppercase(),
        path(url.path(), service),
        query(url.query().unwrap_or("")),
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
    own.push((
        "authorization".into(),
        format!("AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={names}, Signature={sig}"),
    ));
    own
}

/// What goes with a machine's own question to Oracle, for a token: signed as
/// any request is, but for its host.
pub fn asks_oracle(
    by: (&str, &crate::login::Key),
    url: &str,
    kind: &(String, String),
    body: &[u8],
) -> Result<Vec<(String, String)>, String> {
    let url = Url::parse(url).map_err(|e| format!("{}: {e}", crate::net::hide(url)))?;
    let (kind, now) = (std::slice::from_ref(kind), chrono::Utc::now());
    oci_of(by, ("POST", &url), kind, body, now, false)
}

fn oci(
    by: (&str, &crate::login::Key),
    to: (&str, &Url),
    headers: &[(String, String)],
    body: &[u8],
    at: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<(String, String)>, String> {
    oci_of(by, to, headers, body, at, true)
}

/// Oracle's: over the line of the request, the host and the hour, and, of one
/// that brings something, over what it brings.
fn oci_of(
    (id, key): (&str, &crate::login::Key),
    (method, url): (&str, &Url),
    headers: &[(String, String)],
    body: &[u8],
    at: chrono::DateTime<chrono::Utc>,
    with_host: bool,
) -> Result<Vec<(String, String)>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let method = method.to_ascii_lowercase();
    let target = match url.query() {
        Some(q) => format!("{method} {}?{q}", url.path()),
        None => format!("{method} {}", url.path()),
    };
    let date = at.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
    let mut over = vec![("date", date.clone()), ("(request-target)", target)];
    if with_host {
        over.push(("host", host(url)));
    }
    let mut own = vec![("date".to_string(), date)];
    if matches!(method.as_str(), "post" | "put" | "patch") {
        let sum = STANDARD.encode(Sha256::digest(body));
        let said = header(headers, "content-type");
        let kind = said.unwrap_or("application/json");
        over.push(("content-length", body.len().to_string()));
        over.push(("content-type", kind.to_string()));
        over.push(("x-content-sha256", sum.clone()));
        // What is signed is sent, of an empty body too.
        own.push(("content-length".into(), body.len().to_string()));
        if said.is_none() {
            own.push(("content-type".into(), kind.to_string()));
        }
        own.push(("x-content-sha256".into(), sum));
    }
    let names: Vec<&str> = over.iter().map(|(k, _)| *k).collect();
    let lines: Vec<String> = over.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    let sig = STANDARD.encode(key.over(lines.join("\n").as_bytes())?);
    own.push((
        "authorization".into(),
        format!(
            "Signature version=\"1\",keyId=\"{id}\",algorithm=\"rsa-sha256\",headers=\"{}\",signature=\"{sig}\"",
            names.join(" ")
        ),
    ));
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_of_amazons_says_what_it_is_of() {
        for (host, service, region) in [
            ("sqs.eu-west-1.amazonaws.com", "sqs", "eu-west-1"),
            (
                "bedrock-runtime.us-east-1.amazonaws.com",
                "bedrock",
                "us-east-1",
            ),
            (
                "a1b2.execute-api.ap-south-2.amazonaws.com",
                "execute-api",
                "ap-south-2",
            ),
            (
                "photos.s3.dualstack.us-gov-west-1.amazonaws.com",
                "s3",
                "us-gov-west-1",
            ),
            ("photos.s3.amazonaws.com", "s3", "us-east-1"),
            ("iam.amazonaws.com", "iam", "us-east-1"),
            (
                "runtime.sagemaker.eu-central-1.amazonaws.com",
                "sagemaker",
                "eu-central-1",
            ),
            ("xyz.lambda-url.eu-west-3.on.aws", "lambda", "eu-west-3"),
            (
                "dynamodb.cn-north-1.amazonaws.com.cn",
                "dynamodb",
                "cn-north-1",
            ),
        ] {
            let got = of_host(host);
            assert_eq!(got, Some((service.into(), region.into())), "{host}");
        }
        assert_eq!(of_host("api.example.com"), None);
        assert_eq!(of_host("amazonaws.com.evil.example"), None);
    }

    /// The first example that Amazon documents, and what it says comes out.
    #[test]
    fn a_request_is_signed_as_amazon_documents_it() {
        let at = chrono::DateTime::parse_from_rfc3339("2015-08-30T12:36:00Z").unwrap();
        let url = Url::parse("https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08");
        let kind = "application/x-www-form-urlencoded; charset=utf-8";
        let got = aws(
            (
                "AKIDEXAMPLE",
                "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
                None,
            ),
            ("iam", "us-east-1"),
            ("GET", &url.unwrap()),
            &[("Content-Type".into(), kind.into())],
            b"",
            at.into(),
        );
        assert_eq!(got[1].1, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/iam/aws4_request, SignedHeaders=content-type;host;x-amz-date, Signature=5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7");
    }

    /// Signs what a file says, one request a line, and writes down what came
    /// out: `LEASH_SIGN=cases.jsonl LEASH_SIGNED=out.jsonl`. Held against the
    /// clouds' own libraries by hand.
    #[test]
    #[ignore = "wants the requests to sign (LEASH_SIGN)"]
    fn signs_what_a_file_says() {
        let from = std::fs::read_to_string(std::env::var("LEASH_SIGN").unwrap()).unwrap();
        let mut out = String::new();
        for line in from.lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let t = |k: &str| v[k].as_str().map(String::from);
            let by = match t("cloud").as_deref() {
                Some("aws") => Held::Aws {
                    id: t("id").unwrap(),
                    secret: t("secret").unwrap(),
                    session: t("session"),
                    region: t("region"),
                    service: t("service"),
                },
                _ => Held::Oci {
                    id: t("id").unwrap(),
                    key: crate::login::Key::read(&t("key").unwrap(), "KEY").unwrap(),
                },
            };
            let headers: Vec<(String, String)> = (v["headers"].as_object().unwrap().iter())
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                .collect();
            let at = chrono::DateTime::parse_from_rfc3339(&t("at").unwrap()).unwrap();
            let (method, url, body) = (t("method").unwrap(), t("url").unwrap(), t("body"));
            let body = body.unwrap_or_default();
            let got = signed(&by, (&method, &url), &headers, body.as_bytes(), at.into()).unwrap();
            let got: serde_json::Map<String, serde_json::Value> =
                got.into_iter().map(|(k, v)| (k, v.into())).collect();
            out.push_str(&format!("{}\n", serde_json::Value::Object(got)));
        }
        std::fs::write(std::env::var("LEASH_SIGNED").unwrap(), out).unwrap();
    }

    #[test]
    fn a_path_and_a_query_are_signed_as_they_are_read_there() {
        assert_eq!(path("/a%20b/c", "s3"), "/a%20b/c");
        assert_eq!(path("/a%20b//c:d", "s3"), "/a%20b//c%3Ad");
        assert_eq!(path("/a%20b//c/", "execute-api"), "/a%2520b/c/");
        assert_eq!(path("/", "sqs"), "/");
        assert_eq!(query("b=2&a=x%20y&a=&c"), "a=&a=x%20y&b=2&c=");
    }
}
