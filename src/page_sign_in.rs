//! Signing in on a page that the engine draws: `page: yes` beside
//! `signed_in` in an `expose` (SPEC §12, *Pages people sign in to*).
//!
//! OpenID Connect, by a code: the browser is sent to where people sign in,
//! and comes back with a code, which the server exchanges for who they are
//! (with PKCE, a `state` that only the browser it was given to brings back,
//! and a `nonce` inside what is signed). What the browser keeps is the name
//! of a session, in a cookie that no script reads; what the session holds is
//! kept beside the runs, so that every server that shares the folder knows
//! it, and signing out ends it.

use crate::ast::SignedIn;
use crate::signed::{claim, Answer, Person};
use base64::Engine as _;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// The sessions, in the folder of the runs. To end them all, delete it.
pub const FOLDER: &str = ".signed-in";
/// What a session's name begins with: no token of a sign-in does.
const BEGINS: &str = "leash-session.";
/// How long a person has to sign in once they were sent there.
const MEANWHILE: u64 = 600;
/// How long they stay signed in, if the program does not say (`lasts`).
pub const LASTS_MS: u64 = 8 * 3_600_000;
/// The header the page sends with every call. Another site's page cannot,
/// unless it is let in by name: a cookie alone opens nothing.
pub const FROM_PAGE: &str = "x-leash-page";

/// Asks an address: with an `Authorization` header, sending a form
/// (`signed::request`).
pub type Asks<'a> = dyn Fn(&str, Option<&str>, Option<&str>) -> Answer + 'a;

// ---- where people sign in ----------------------------------------------------

/// What a place says of how one signs in there.
#[derive(Clone)]
struct Place {
    authorize: String,
    token: String,
    userinfo: Option<String>,
    /// The client's secret goes in the header, as every place must take it
    /// unless it says that it does not.
    basic: bool,
    /// How it can be told to ask who somebody is though it knows.
    anew: Option<&'static str>,
}

/// `login` is every place's to know (OpenID Connect, 3.1.2.1). The one that
/// is known not to has a word of its own.
fn anew(issuer: &str, listed: Option<Vec<String>>) -> Option<&'static str> {
    let ways = ["login", "select_account"];
    match listed {
        Some(all) => ways.into_iter().find(|w| all.iter().any(|p| p == w)),
        None if issuer.trim_end_matches('/') == "https://accounts.google.com" => Some(ways[1]),
        None => Some(ways[0]),
    }
}

fn place(issuer: &str, get: &dyn Fn(&str) -> Answer) -> Result<Place, String> {
    static ALL: OnceLock<Mutex<HashMap<String, (Place, Instant)>>> = OnceLock::new();
    let all = ALL.get_or_init(Default::default);
    let held = |old: Duration| {
        let all = all.lock().unwrap_or_else(|e| e.into_inner());
        let (p, read) = all.get(issuer)?;
        (read.elapsed() < old).then(|| p.clone())
    };
    if let Some(p) = held(Duration::from_secs(600)) {
        return Ok(p);
    }
    let said = match crate::signed::describes(issuer, get) {
        Ok(v) => v,
        // It was there a moment ago.
        Err(why) => return held(Duration::from_secs(3600)).ok_or(why),
    };
    crate::accounts::proves(issuer, &said, false)?;
    let hide = crate::net::hide;
    let at = |name: &str| -> Result<String, String> {
        let at = said[name]
            .as_str()
            .ok_or_else(|| format!("{} does not say its `{name}`", hide(issuer)))?;
        let safe =
            at.starts_with("https://") || at.starts_with("http://") && crate::net::is_local(at);
        match safe {
            true => Ok(at.to_string()),
            false => Err(format!(
                "the `{name}` of {} is not on https://",
                hide(issuer)
            )),
        }
    };
    let texts = |name: &str| -> Option<Vec<String>> {
        let all = said[name].as_array()?.iter();
        Some(all.filter_map(|v| v.as_str().map(String::from)).collect())
    };
    let p = Place {
        authorize: at("authorization_endpoint")?,
        token: at("token_endpoint")?,
        userinfo: at("userinfo_endpoint").ok(),
        basic: texts("token_endpoint_auth_methods_supported")
            .is_none_or(|all| all.iter().any(|m| m == "client_secret_basic")),
        anew: anew(issuer, texts("prompt_values_supported")),
    };
    let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
    all.insert(issuer.to_string(), (p.clone(), Instant::now()));
    Ok(p)
}

/// This page, as the place where people sign in knows it, with the values in
/// hand.
pub struct Client {
    pub issuer: String,
    pub client: String,
    pub secret: Option<String>,
    pub scopes: Vec<String>,
    /// Where they come back to: told to the place beforehand.
    pub back: String,
}

/// What this server makes of a secret of its own, for one thing at a time.
fn made(secret: &[u8], of: &[&str]) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    let over = json!(["leash page sign-in", of]).to_string();
    B64.encode(ring::hmac::sign(&key, over.as_bytes()))
}

fn random() -> Result<String, String> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "this machine gives no random numbers".to_string())?;
    Ok(B64.encode(bytes))
}

/// Where on the page they were, `?depth=2#r-1`: kept while they sign in, and
/// nothing that leads off the page.
fn place_on_page(to: &str) -> String {
    let fits = to.len() <= 1500
        && (to.is_empty() || to.starts_with(['?', '#']))
        && to
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%#".contains(&b));
    if fits {
        to.to_string()
    } else {
        String::new()
    }
}

/// Where on the page somebody was, of what their browser kept (`begin`).
pub fn was_at(kept: Option<&str>) -> String {
    let to = kept.and_then(|k| k.split('.').nth(2));
    let to = to.and_then(|t| String::from_utf8(B64.decode(t).ok()?).ok());
    place_on_page(&to.unwrap_or_default())
}

/// Sends a person to sign in: the address, and what their browser keeps
/// meanwhile. `anew` asks them who they are though they are signed in there.
pub fn begin(
    c: &Client,
    secret: &[u8],
    at: &str,
    to: &str,
    anew: bool,
    now: u64,
    get: &dyn Fn(&str) -> Answer,
) -> Result<(String, String), String> {
    let place = place(&c.issuer, get)?;
    let state = random()?;
    let mut url = url::Url::parse(&place.authorize)
        .map_err(|_| "the place where people sign in gave no address".to_string())?;
    let mut scopes = vec!["openid"];
    let more = c.scopes.iter().map(String::as_str);
    let usual = ["profile", "email"];
    for s in usual.into_iter().chain(more) {
        if !scopes.contains(&s) {
            scopes.push(s);
        }
    }
    let proof = B64.encode(Sha256::digest(
        made(secret, &["proof", &state, at]).as_bytes(),
    ));
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &c.client)
            .append_pair("redirect_uri", &c.back)
            .append_pair("scope", &scopes.join(" "))
            .append_pair("state", &state)
            .append_pair("nonce", &made(secret, &["nonce", &state, at]))
            .append_pair("code_challenge", &proof)
            .append_pair("code_challenge_method", "S256");
        if let Some(way) = place.anew.filter(|_| anew) {
            q.append_pair("prompt", way);
        }
    }
    let to = B64.encode(place_on_page(to));
    let until = (now / 1000 + MEANWHILE).to_string();
    let seal = made(secret, &["begun", &state, at, &until, &to]);
    Ok((url.to_string(), format!("{state}.{until}.{to}.{seal}")))
}

/// Why somebody who came back is not signed in: what they are told, and what
/// whoever runs the server finds in its log.
#[derive(Debug)]
pub struct Not {
    pub status: u16,
    pub told: String,
    pub logged: Option<String>,
}

fn not(status: u16, told: &str) -> Not {
    Not {
        status,
        told: told.to_string(),
        logged: None,
    }
}

/// It did not finish, and the person can do nothing about it.
fn broken(status: u16, why: String) -> Not {
    Not {
        status,
        told: "The sign-in did not finish. Whoever runs this page finds the reason in the log of its server.".into(),
        logged: Some(why),
    }
}

/// They came back: who they are, and where on the page they were. `kept` is
/// what their browser was given by `begin`.
#[allow(clippy::too_many_arguments)]
pub fn finish(
    c: &Client,
    s: &SignedIn,
    secret: &[u8],
    at: &str,
    kept: Option<&str>,
    query: &dyn Fn(&str) -> Option<String>,
    now: u64,
    get: &dyn Fn(&str) -> Answer,
    ask: &Asks,
) -> Result<(Person, String), Not> {
    let again = || {
        not(
            400,
            "This sign-in took too long, or was begun in another window. Try again.",
        )
    };
    let parts: Vec<&str> = kept.unwrap_or("").split('.').collect();
    let [state, until, to, seal] = parts[..] else {
        return Err(again());
    };
    let same = crate::endpoint::same_token;
    let good = same(seal, &made(secret, &["begun", state, at, until, to]))
        && until.parse::<u64>().is_ok_and(|t| now / 1000 < t)
        && query("state").is_some_and(|said| same(&said, state));
    if !good {
        return Err(again());
    }
    if query("iss").is_some_and(|i| i.trim_end_matches('/') != c.issuer.trim_end_matches('/')) {
        return Err(again());
    }
    if let Some(why) = query("error") {
        let more = query("error_description").unwrap_or_default();
        let why = if more.trim().is_empty() { why } else { more };
        let why: String = why.chars().filter(|c| !c.is_control()).take(300).collect();
        return Err(not(403, &format!("The sign-in says: {why}")));
    }
    let Some(code) = query("code") else {
        return Err(again());
    };
    let place = place(&c.issuer, get).map_err(|why| broken(503, why))?;
    let hide = crate::net::hide;
    let proof = made(secret, &["proof", state, at]);
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", c.back.as_str()),
        ("code_verifier", proof.as_str()),
    ];
    let mut header = None;
    match &c.secret {
        Some(secret) if place.basic => {
            let both = format!("{}:{}", encoded(&c.client), encoded(secret));
            let both = base64::engine::general_purpose::STANDARD.encode(both);
            header = Some(format!("Basic {both}"));
        }
        Some(secret) => form.extend([("client_id", c.client.as_str()), ("client_secret", secret)]),
        None => form.push(("client_id", c.client.as_str())),
    }
    let written = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(&form)
        .finish();
    let (status, body) =
        ask(&place.token, header.as_deref(), Some(&written)).map_err(|why| broken(502, why))?;
    let said: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if status != 200 {
        let word = |k: &str| said[k].as_str().unwrap_or("").to_string();
        let why = format!("{} {}", word("error"), word("error_description"));
        return Err(broken(
            502,
            format!(
                "HTTP {status} from {} for the code it gave: {}",
                hide(&place.token),
                crate::redact::text(why.trim())
            ),
        ));
    }
    let Some(token) = said["id_token"].as_str() else {
        let why = format!("{} answered without an `id_token`", hide(&place.token));
        return Err(broken(502, why));
    };
    crate::signed::answers(&c.issuer);
    let mut who = crate::signed::person(&c.issuer, &c.client, token, get).map_err(|why| {
        let (crate::signed::No::Token(why) | crate::signed::No::Away(why)) = why;
        broken(
            502,
            format!("the token of who signed in does not do: {why}"),
        )
    })?;
    if who.claims["nonce"].as_str() != Some(&made(secret, &["nonce", state, at])) {
        return Err(broken(
            502,
            "the token is not the answer to this sign-in (`nonce`)".into(),
        ));
    }
    if who.claims["azp"].as_str().is_some_and(|a| a != c.client) {
        return Err(broken(
            502,
            "the token was made for another program (`azp`)".into(),
        ));
    }
    // Some places say little in the token, and the rest where they are asked
    // with the other one.
    let wanted: Vec<&str> = (s.claims.iter().map(|(_, c)| c.as_str()))
        .filter(|c| *c != crate::ast::SignedIn::BEARER)
        .chain(s.tenant.as_deref())
        .collect();
    let lacks = |claims: &Value| wanted.iter().any(|c| claim(claims, c).is_null());
    let access = said["access_token"].as_str().filter(|t| !t.is_empty());
    if let (true, Some(url), Some(access)) = (lacks(&who.claims), &place.userinfo, access) {
        let bearer = format!("Bearer {access}");
        let more = ask(url, Some(&bearer), None).ok().filter(|a| a.0 == 200);
        let more: Value = more
            .and_then(|(_, body)| serde_json::from_str(&body).ok())
            .unwrap_or(Value::Null);
        // Of the same person, or of nobody (OpenID Connect, 5.3.4).
        let theirs = more["sub"].as_str() == Some(&who.subject);
        if let (true, Value::Object(more), Value::Object(all)) = (theirs, more, &mut who.claims) {
            for (k, v) in more {
                all.entry(k).or_insert(v);
            }
        }
    }
    who.claims = kept_of(&who.claims, &wanted);
    Ok((who, was_at(kept)))
}

fn encoded(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// What is kept of what a sign-in says of someone: what the program reads,
/// and how they are called.
fn kept_of(claims: &Value, wanted: &[&str]) -> Value {
    let mut out = Map::new();
    let whole = wanted.iter().map(|w| match claims.get(*w) {
        Some(_) => *w,
        None => w.split('.').next().unwrap_or(w),
    });
    for k in whole.chain(["name", "preferred_username", "email"]) {
        if let Some(v) = claims.get(k) {
            out.insert(k.to_string(), v.clone());
        }
    }
    Value::Object(out)
}

/// How the page calls who is signed in.
pub fn called(who: &Person) -> String {
    ["name", "preferred_username", "email"]
        .iter()
        .find_map(|k| who.claims[*k].as_str().filter(|t| !t.trim().is_empty()))
        .unwrap_or(&who.subject)
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect()
}

// ---- the session ---------------------------------------------------------------

/// The cookie of a page: its own among those of the same host. On https it is
/// one that nothing but this very host can have set.
pub fn cookie(under: &str, path: &str, https: bool) -> String {
    let h = Sha256::digest(format!("{under} {path}").as_bytes());
    let h: String = h.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("{}leash-{h}", if https { "__Host-" } else { "" })
}

/// The value of a cookie among those a browser sent.
pub fn sent<'h>(header: Option<&'h String>, name: &str) -> Option<&'h str> {
    header?
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

/// `Set-Cookie`: for `secs` more, or gone (0). `goes_along` is for the one
/// that has to come with a person sent here by another site.
pub fn set(name: &str, value: &str, secs: u64, goes_along: bool) -> String {
    let site = if goes_along { "Lax" } else { "Strict" };
    let secure = if name.starts_with("__Host-") {
        "; Secure"
    } else {
        ""
    };
    format!("{name}={value}; Path=/; Max-Age={secs}; HttpOnly; SameSite={site}{secure}")
}

/// Whether a token is the name of a session, good or not.
pub fn is(token: &str) -> bool {
    token.starts_with(BEGINS)
}

/// Where a session is kept: under a name that opens nothing.
fn file(runs: &Path, session: &str) -> Option<PathBuf> {
    let (until, _) = session.strip_prefix(BEGINS)?.split_once('.')?;
    let until: u64 = until.parse().ok()?;
    let h = Sha256::digest(session.as_bytes());
    let h: String = h.iter().map(|b| format!("{b:02x}")).collect();
    Some(runs.join(FOLDER).join(format!("{until}-{h}.json")))
}

/// Begins a session of `who` at the door `at`, for `lasts` milliseconds: its
/// name, for the browser alone.
pub fn open(runs: &Path, at: &str, who: &Person, lasts: u64, now: u64) -> Result<String, String> {
    let until = (now + lasts) / 1000;
    let session = format!("{BEGINS}{until}.{}", random()?);
    let folder = runs.join(FOLDER);
    let said = |e: std::io::Error| format!("{}: {e}", folder.display());
    crate::private::create_dir_all(&folder).map_err(said)?;
    // Those that are over leave as others begin.
    for old in std::fs::read_dir(&folder).map_err(said)?.flatten() {
        let name = old.file_name();
        let until = name
            .to_str()
            .and_then(|n| n.split_once('-')?.0.parse().ok());
        if until.is_some_and(|t: u64| t <= now / 1000) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let held =
        json!({"at": at, "issuer": who.issuer, "subject": who.subject, "claims": who.claims});
    let path = file(runs, &session).ok_or("no session")?;
    use std::io::Write as _;
    let mut f = crate::private::create_new(path).map_err(said)?;
    f.write_all(held.to_string().as_bytes()).map_err(said)?;
    Ok(session)
}

/// Who a session is of, at the door `at`, while it lasts.
pub fn person(runs: &Path, session: &str, at: &str, issuer: &str, now: u64) -> Option<Person> {
    let path = file(runs, session)?;
    let until = path
        .file_name()?
        .to_str()?
        .split_once('-')?
        .0
        .parse::<u64>()
        .ok()?;
    if until <= now / 1000 {
        return None;
    }
    let held: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let from = held["issuer"].as_str()?;
    // The program may have been given another place since.
    let same = held["at"] == at && from.trim_end_matches('/') == issuer.trim_end_matches('/');
    same.then(|| Person {
        issuer: from.to_string(),
        subject: held["subject"].as_str().unwrap_or("").to_string(),
        claims: held["claims"].clone(),
        bearer: None,
    })
    .filter(|p| !p.subject.is_empty())
}

/// Signs out.
pub fn close(runs: &Path, session: &str) {
    if let Some(path) = file(runs, session) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_of_one_door_and_for_a_time() {
        let runs = std::env::temp_dir().join(format!("leash-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&runs);
        let who = |s: &str| Person {
            issuer: "https://a.example/".into(),
            subject: s.into(),
            claims: json!({"name": s}),
            bearer: None,
        };
        let now = 1_700_000_000_000;
        let min = 60_000;
        let ana = open(&runs, "default /desk", &who("ana"), 10 * min, now).unwrap();
        let of = |s: &str, at: &str, issuer: &str, t: u64| {
            person(&runs, s, at, issuer, t).map(|p| p.subject)
        };
        let a = "https://a.example";
        assert!(is(&ana));
        assert_eq!(of(&ana, "default /desk", a, now).as_deref(), Some("ana"));
        assert_eq!(of(&ana, "default /other", a, now), None);
        assert_eq!(of(&ana, "acme /desk", a, now), None);
        assert_eq!(of(&ana, "default /desk", "https://b.example", now), None);
        assert_eq!(of(&ana, "default /desk", a, now + 10 * min), None);
        // Its time is part of its name: with another it is another's.
        let until = (now + 10 * min) / 1000;
        let longer = ana.replace(&until.to_string(), &(until + 9999).to_string());
        assert_eq!(of(&longer, "default /desk", a, now), None);
        for odd in [
            "",
            "leash-session.",
            "leash-session.9.x",
            "leash-session.../../x.y",
        ] {
            assert_eq!(of(odd, "default /desk", a, now), None, "{odd}");
        }
        // One that is over leaves as another begins, and no other does.
        let ben = open(&runs, "default /desk", &who("ben"), 60 * min, now + 5 * min).unwrap();
        let count = || std::fs::read_dir(runs.join(FOLDER)).unwrap().count();
        assert_eq!(count(), 2);
        let _ = open(&runs, "default /desk", &who("cy"), min, now + 11 * min).unwrap();
        assert_eq!(count(), 2);
        assert_eq!(
            of(&ben, "default /desk", a, now + 11 * min).as_deref(),
            Some("ben")
        );
        close(&runs, &ben);
        assert_eq!(of(&ben, "default /desk", a, now + 11 * min), None);
        let _ = std::fs::remove_dir_all(&runs);
    }

    #[test]
    fn a_place_is_asked_who_they_are_in_its_own_word() {
        let all = |l: &[&str]| Some(l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(anew("https://a.example", None), Some("login"));
        assert_eq!(
            anew("https://accounts.google.com", None),
            Some("select_account")
        );
        let some = all(&["none", "select_account"]);
        assert_eq!(anew("https://a.example", some), Some("select_account"));
        assert_eq!(anew("https://a.example", all(&["none"])), None);
    }

    #[test]
    fn a_page_reads_its_own_cookie() {
        let mine = cookie("", "/desk", true);
        assert!(mine.starts_with("__Host-leash-"));
        assert_ne!(mine, cookie("/tenants/acme", "/desk", true));
        let sent_all = format!("a=1; {mine}=x.y; {mine}-in=z");
        assert_eq!(sent(Some(&sent_all), &mine), Some("x.y"));
        assert_eq!(sent(Some(&sent_all), &format!("{mine}-in")), Some("z"));
        assert_eq!(sent(None, &mine), None);
        assert!(!set("leash-1", "v", 5, false).contains("Secure"));
        assert!(set(&mine, "v", 5, false).ends_with("SameSite=Strict; Secure"));
    }
}
