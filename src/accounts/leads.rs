//! Where a server leads people to sign in (`issuer: discover`), one of MCP or
//! any other that has the document of RFC 9728. It says
//! so itself: a request without a token is refused with the address of a
//! document that names who signs people in to it (RFC 9728), and the document
//! is at a known address of the server where the refusal does not say so.
//!
//! What a server says is taken for what it is, the word of whoever runs it:
//! the document must be about that very server, its addresses must be on
//! `https`, and no secret of the program goes there (`check` sees to it).

use super::{Get, Instant, Mutex, OnceLock};
use crate::ast::{Endpoint, OAuth, Told};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// What a server that was asked without a token answered: the status, and
/// its `WWW-Authenticate`.
pub type Refused = Result<(u16, Vec<String>), String>;

/// Who signs people in to a server, by its own word.
#[derive(Clone, Debug, PartialEq)]
pub struct Led {
    pub issuer: String,
    /// The name the server has there: what its tokens are good for.
    pub resource: String,
    /// What it asks to be allowed, where the program does not say.
    pub scopes: Vec<String>,
}

/// The address of a set's server, written or in a variable.
pub fn server(ep: &Endpoint) -> Option<String> {
    let held = || {
        let v = std::env::var(ep.url_var.as_ref()?).ok()?;
        Some(v.trim().to_string()).filter(|v| !v.is_empty())
    };
    ep.url.clone().or_else(held)
}

impl Led {
    /// The sign-in as if the program had written it.
    pub fn put(self, o: &OAuth) -> OAuth {
        let mut o = o.clone();
        o.issuer = Some(Told::Text(self.issuer));
        o.resource = Some(self.resource);
        if o.scopes.is_empty() {
            o.scopes = self.scopes;
        }
        o
    }
}

/// The challenge of a server that takes a token: where it describes itself,
/// and the scopes that it wants.
#[derive(Default, Debug, PartialEq)]
pub struct Challenge {
    pub document: Option<String>,
    pub scopes: Vec<String>,
    /// The token was good, and allows too little.
    pub too_little: bool,
}

pub fn challenge(lines: &[String]) -> Challenge {
    let bearer = lines.iter().filter_map(|l| {
        let (scheme, rest) = l.trim().split_once(' ')?;
        scheme.eq_ignore_ascii_case("bearer").then_some(rest)
    });
    let mut out = Challenge::default();
    for (name, value) in bearer.flat_map(crate::login::parts) {
        match name.as_str() {
            "resource_metadata" => out.document = Some(value),
            "scope" => out.scopes = words(&value),
            "error" => out.too_little = value == "insufficient_scope",
            _ => {}
        }
    }
    out
}

/// The names of scopes in a text, as many as anybody reads through.
fn words(s: &str) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for w in s.split_whitespace().filter(|w| w.len() < 200).take(60) {
        if !w.contains(char::is_control) && !all.iter().any(|a| a == w) {
            all.push(w.to_string());
        }
    }
    all
}

/// Two lists of scopes as one.
pub fn both(a: &[String], b: &[String]) -> Vec<String> {
    words(&[a, b].concat().join(" "))
}

/// Where the document is if the refusal does not say it: under the path of
/// the server, then at its root.
fn known_places(server: &str) -> Vec<String> {
    let Ok(u) = url::Url::parse(server) else {
        return vec![];
    };
    let root = u.origin().ascii_serialization();
    let path = u.path().trim_end_matches('/');
    let at = |p: &str| format!("{root}/.well-known/oauth-protected-resource{p}");
    match path {
        "" => vec![at("")],
        p => vec![at(p), at("")],
    }
}

/// Whether a document that calls itself `resource` is about this server: the
/// same place, and the same path or one above it.
fn is_about(resource: &str, server: &str) -> bool {
    let (Ok(r), Ok(s)) = (url::Url::parse(resource), url::Url::parse(server)) else {
        return false;
    };
    let path = r.path().trim_end_matches('/');
    let below = s.path().strip_prefix(path);
    r.origin() == s.origin()
        && r.query().is_none_or(|q| s.query() == Some(q))
        && below.is_some_and(|b| b.is_empty() || b.starts_with('/'))
}

/// Asks a server who signs people in to it. Remembered for ten minutes, as
/// what a sign-in says of itself is.
pub fn of(server: &str, asks: &dyn Fn() -> Refused, get: &Get) -> Result<Led, String> {
    static ALL: OnceLock<Mutex<HashMap<String, (Led, Instant)>>> = OnceLock::new();
    let all = || {
        let all = ALL.get_or_init(Default::default).lock();
        all.unwrap_or_else(|e| e.into_inner())
    };
    let had = all().get(server).cloned();
    if let Some((led, _)) = had.filter(|(_, at)| at.elapsed() < Duration::from_secs(600)) {
        return Ok(led);
    }
    let led = found(server, asks()?, get)?;
    all().insert(server.to_string(), (led.clone(), Instant::now()));
    Ok(led)
}

fn found(server: &str, (status, lines): (u16, Vec<String>), get: &Get) -> Result<Led, String> {
    let shown = crate::net::hide(server);
    let told = match status {
        401 | 403 => challenge(&lines),
        _ => Challenge::default(),
    };
    let places = match &told.document {
        Some(at) => vec![at.clone()],
        None => known_places(server),
    };
    let mut first = None;
    let mut document = None;
    for at in &places {
        match crate::signed::read(at, get) {
            Ok(v) => {
                document = Some(v);
                break;
            }
            Err(why) => first = first.or(Some(why)),
        }
    }
    let v = document.ok_or_else(|| {
        let why = first.unwrap_or_else(|| "it has no address to ask at".into());
        let asks = match status {
            200..=299 => " (it lets whoever asks in without a token)",
            _ => "",
        };
        format!("{shown} does not say who signs people in to it{asks}: {why}. Say it in the program: `issuer: \"https://...\"`")
    })?;
    let resource = v["resource"].as_str().unwrap_or("");
    if !is_about(resource, server) {
        return Err(format!(
            "what {shown} says of who signs people in to it is about another server, \"{}\"",
            crate::net::hide(resource)
        ));
    }
    let issuers = v["authorization_servers"].as_array();
    let issuer = issuers.and_then(|all| all.iter().find_map(Value::as_str));
    let issuer = issuer.ok_or_else(|| {
        format!("{shown} names nobody who signs people in to it (`authorization_servers`)")
    })?;
    let listed = v["scopes_supported"].as_array().map(|all| {
        let all: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
        words(&all.join(" "))
    });
    let scopes = match told.scopes.is_empty() {
        true => listed.unwrap_or_default(),
        false => told.scopes,
    };
    Ok(Led {
        issuer: issuer.to_string(),
        resource: resource.to_string(),
        scopes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(all: &[&str]) -> Vec<String> {
        all.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_challenge_is_read_whoever_wrote_it() {
        let c = challenge(&lines(&[
            "Basic realm=\"x\"",
            "bearer realm=\"mcp\", resource_metadata=\"https://m.example/.well-known/oauth-protected-resource\", scope=\"a  b a\"",
        ]));
        let at = "https://m.example/.well-known/oauth-protected-resource";
        assert_eq!(c.document.as_deref(), Some(at));
        assert_eq!(c.scopes, ["a", "b"]);
        assert!(!c.too_little);
        let c = challenge(&lines(&[
            "Bearer error=\"insufficient_scope\", scope=files:write",
        ]));
        assert!(c.too_little && c.scopes == ["files:write"]);
        assert_eq!(challenge(&lines(&["Bearer", ""])), Challenge::default());
    }

    #[test]
    fn a_document_is_about_the_server_or_what_it_is_part_of() {
        let s = "https://m.example/team/mcp";
        for r in [
            s,
            "https://m.example",
            "https://m.example/",
            "https://m.example/team",
            "https://m.example/team/mcp/",
            "https://m.example:443/team/mcp",
        ] {
            assert!(is_about(r, s), "{r}");
        }
        for r in [
            "https://m.example/tea",
            "https://m.example/other",
            "https://m.example/team/mcp/more",
            "https://m.example:444/team/mcp",
            "http://m.example/team/mcp",
            "https://m.example.evil.example/team/mcp",
            "https://honest.example/team/mcp",
            "",
            "m.example",
        ] {
            assert!(!is_about(r, s), "{r}");
        }
    }

    #[test]
    fn the_document_is_looked_for_where_the_server_says_or_at_the_known_places() {
        let doc = |r: &str| {
            json!({"resource": r, "authorization_servers": ["https://in.example"], "scopes_supported": ["read", "write"]})
                .to_string()
        };
        let s = "https://m.example/mcp";
        let asked = std::cell::RefCell::new(vec![]);
        let root = |u: &str| {
            asked.borrow_mut().push(u.to_string());
            match u {
                "https://m.example/.well-known/oauth-protected-resource" => {
                    Ok((200, doc("https://m.example")))
                }
                _ => Ok((404, String::new())),
            }
        };
        let led = found(s, (401, lines(&["Bearer"])), &root).unwrap();
        assert_eq!(led.issuer, "https://in.example");
        assert_eq!(led.resource, "https://m.example");
        assert_eq!(led.scopes, ["read", "write"]);
        assert_eq!(
            asked.take(),
            [
                "https://m.example/.well-known/oauth-protected-resource/mcp",
                "https://m.example/.well-known/oauth-protected-resource"
            ]
        );
        let own = "Bearer resource_metadata=\"https://m.example/about\", scope=\"read\"";
        let about = |u: &str| match u {
            "https://m.example/about" => Ok((200, doc(s))),
            u => panic!("{u}"),
        };
        let led = found(s, (401, lines(&[own])), &about).unwrap();
        assert_eq!((led.scopes, led.resource), (vec!["read".into()], s.into()));

        let other = |_: &str| Ok((200, doc("https://honest.example/mcp")));
        let why = found(s, (401, vec![]), &other).unwrap_err();
        assert!(why.contains("about another server"), "{why}");
        let none = |_: &str| Ok((404, String::new()));
        let why = found(s, (200, vec![]), &none).unwrap_err();
        assert!(why.contains("lets whoever asks in"), "{why}");
        assert!(why.contains("issuer: \"https://...\""), "{why}");
    }
}
