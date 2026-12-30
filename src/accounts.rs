//! Accounts of people at services: `oauth { …  account: per person }` in a
//! `tools` or an `api` block, and the step `connect calendar for user` (SPEC
//! §3, *On a person's own account*).
//!
//! A person signs in once, at the service, on its own page; what comes back
//! is kept here for the calls that act for them, and renewed as it runs out.
//! Each connection is a file of its own under `accounts/`, beside the runs of
//! the tenant it belongs to, for this user alone, and sealed where
//! `LEASH_ACCOUNTS_KEY` holds a key. No journal, message or model sees a token.
//!
//! The way there and back is OAuth's code flow (RFC 6749) with PKCE
//! (RFC 7636): a `state` that only the browser it was given to brings back,
//! and one address to come back to, `/connected` unless the program says
//! another.

use crate::ast::{Endpoint, File, OAuth, Told};
use crate::oauth::{Answer, Asks, Behalf, Given};
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub mod leads;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Where they are, beside the runs.
pub const FOLDER: &str = "accounts";
/// The variable that holds the key they are sealed with.
pub const KEY: &str = "LEASH_ACCOUNTS_KEY";
/// Where a person comes back to, at the address of the server.
pub const BACK: &str = "/connected";
/// Where the server says who this program is, for a sign-in that reads it
/// there (a client id metadata document).
pub const WHO: &str = "/connect/client.json";
/// What the server answers at itself in a program where people sign in: to
/// them, and to the operator.
const OWN: [&str; 3] = ["accounts", "connect", "connected"];

/// Whether a door of the program may be at this path.
pub fn path_ok(f: &File, path: &str) -> Result<(), String> {
    let first = path.split('/').nth(1).unwrap_or("");
    // One part of a route may be anything: `/oauth/{id}`.
    let at = |back: &str| {
        let same = |(a, b): (&str, &str)| a == b || a.starts_with('{');
        let (a, b) = (path.split('/'), back.split('/'));
        a.clone().count() == b.clone().count() && a.zip(b).all(same)
    };
    if let Some((e, _)) = sets(f).find(|(_, o)| o.redirect.as_deref().is_some_and(at)) {
        return Err(format!(
            "people come back there from signing in to `{}` (its `redirect`): give one of the two another path",
            e.name
        ));
    }
    match OWN.contains(&first).then(|| sets(f).next()).flatten() {
        None => Ok(()),
        Some((e, _)) => Err(format!(
            "`/{first}` is the server's own in a program where people sign in to services themselves (`{}`: `account: per person`), as are {}: give it another path",
            e.name,
            OWN.map(|o| format!("`/{o}`")).join(", ")
        )),
    }
}

/// How long a person has to sign in once they were sent there, in seconds.
pub const MEANWHILE: u64 = 900;

/// The name under which a run holds whose account it acts on: no program can
/// write one with a blank in it.
pub fn key(set: &str) -> String {
    format!("account {set}")
}

/// The set, or the sign-in, that such a name is of.
pub fn set_of_key(name: &str) -> Option<&str> {
    name.strip_prefix("account ")
}

/// Whether it is such a name: no block hands it on to what comes after.
pub fn is_key(name: &str) -> bool {
    name.starts_with("account ")
}

/// The sets of a program whose calls act on somebody's own account.
pub fn sets(file: &File) -> impl Iterator<Item = (&Endpoint, &OAuth)> {
    let each = |e: &&Endpoint| e.oauth.as_ref().is_some_and(|o| o.each);
    let all = file.tools.iter().filter(each);
    all.filter_map(|e| Some((e, e.oauth.as_ref()?)))
}

/// The set whose accounts have this name (`Endpoint::account`), or that has
/// it itself: `connect calendar for ...`, and `connect google for ...` where
/// several sign in with `oauth: google`.
pub fn set<'f>(file: &'f File, name: &str) -> Option<(&'f Endpoint, &'f OAuth)> {
    let of = |(e, _): &(&Endpoint, &OAuth)| e.account() == name;
    let own = |(e, _): &(&Endpoint, &OAuth)| e.name == name;
    sets(file).find(of).or_else(|| sets(file).find(own))
}

/// The name of what `set` acts with, if it is not the program's: the
/// accounts of people, or a secret that the run is given (`key: per run`).
pub fn of<'f>(file: &'f File, set_: &str) -> Option<&'f str> {
    let own = set(file, set_).map(|(e, _)| e);
    let own = own.or_else(|| crate::secrets::set(file, set_));
    own.map(Endpoint::account)
}

/// Whether what a set is asked with is somebody's own: it is known once a
/// run says whose.
pub fn is_own(e: &Endpoint) -> bool {
    e.per_run() || e.oauth.as_ref().is_some_and(|o| o.each)
}

/// Where people come back to, each place once, with the names of the accounts
/// that they come back from.
pub fn backs(file: &File) -> Vec<(&str, Vec<&str>)> {
    let mut all: Vec<(&str, Vec<&str>)> = vec![];
    for (e, o) in sets(file) {
        let name = e.account();
        match all.iter_mut().find(|(at, _)| *at == o.back()) {
            Some((_, of)) if of.contains(&name) => {}
            Some((_, of)) => of.push(name),
            None => all.push((o.back(), vec![name])),
        }
    }
    all
}

/// Each name of accounts once.
pub fn names(file: &File) -> Vec<&str> {
    let mut all: Vec<&str> = vec![];
    for (e, _) in sets(file) {
        if !all.contains(&e.account()) {
            all.push(e.account());
        }
    }
    all
}

// ---- what is kept ---------------------------------------------------------------

fn hashed(s: &str) -> String {
    let h = Sha256::digest(s.as_bytes());
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn file(runs: &Path, set: &str, whose: &str) -> PathBuf {
    let own = format!("{}.json", hashed(whose));
    runs.join(FOLDER).join(set).join(own)
}

/// What a person's sign-in gave.
#[derive(Clone, Default)]
struct Held {
    token: Option<String>,
    /// Until when it is good, in milliseconds. None: until it is refused.
    until: Option<u64>,
    refresh: Option<String>,
    /// The name this program was given there, where it asked for one
    /// (`client: register`), and its secret if it has any.
    client: Option<(String, Option<String>)>,
}

impl Held {
    fn written(&self) -> Value {
        let mut v = json!({"token": self.token, "until": self.until, "refresh": self.refresh});
        if let Some((id, secret)) = &self.client {
            v["client"] = json!({"id": id, "secret": secret});
        }
        v
    }
    fn read(v: &Value) -> Held {
        let text = |v: &Value| v.as_str().map(str::to_string);
        Held {
            token: text(&v["token"]),
            until: v["until"].as_u64(),
            refresh: text(&v["refresh"]),
            client: text(&v["client"]["id"]).map(|id| (id, text(&v["client"]["secret"]))),
        }
    }
}

/// The key of this machine, if it was given one.
pub(crate) fn sealed_with() -> Option<crate::seals::Held> {
    let text = std::env::var(KEY).ok().filter(|v| !v.trim().is_empty())?;
    Some(crate::seals::Held {
        var: KEY.into(),
        text,
    })
}

/// Whether what people sign in to can be kept here: said before anybody is
/// sent away to sign in, and when a server begins.
pub fn can_keep() -> Result<(), String> {
    sealed_with().map_or(Ok(()), |k| crate::seals::is_key(&k))
}

/// What is known of a connection without opening it: `{for, since, scopes,
/// by}`, and `gone`, why it is good for nothing any more.
pub fn read(runs: &Path, set: &str, whose: &str) -> Option<Value> {
    let text = std::fs::read_to_string(file(runs, set, whose)).ok()?;
    let mut v: Value = serde_json::from_str(&text).ok()?;
    let own = v.as_object_mut()?;
    own.remove("held");
    own.remove("sealed");
    // A name that another has the hash of is nobody's.
    (v["for"] == whose).then_some(v)
}

/// Whether what is known of a connection is one that the program can go on
/// with: to the sign-in it names today, for all that it asks for today.
pub fn good(ep: &Endpoint, o: &OAuth, v: &Value) -> bool {
    let has = |s: &str| {
        let all = v["scopes"].as_array();
        all.is_some_and(|all| all.iter().any(|h| h == s))
    };
    let there = match o.discovers {
        // Whoever its server says that is.
        true => leads::server(ep).is_some_and(|s| v["of"] == s),
        false => v["by"] == o.place(),
    };
    let mut wants = v["wants"].as_array().into_iter().flatten();
    v["gone"].is_null()
        && there
        && o.scopes.iter().all(|s| has(s))
        && wants.all(|s| s.as_str().is_some_and(has))
}

/// The scopes that a list holds.
pub(crate) fn listed(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.filter_map(|s| s.as_str().map(String::from)).collect()
}

fn held(runs: &Path, set: &str, whose: &str) -> Result<Option<(Value, Held)>, String> {
    let path = file(runs, set, whose);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let v: Value =
        serde_json::from_str(&text).map_err(|_| format!("{}: it is broken", path.display()))?;
    let said = match v["sealed"].as_str() {
        None => v["held"].clone(),
        Some(sealed) => {
            let key = sealed_with().ok_or_else(|| {
                format!("the accounts of people are sealed, and {KEY} is not set")
            })?;
            let open = crate::seals::unseal(sealed, &[key])?;
            let open = open.ok_or_else(|| {
                format!("the accounts of people are sealed with another key than {KEY} holds")
            })?;
            serde_json::from_str(&open).unwrap_or(Value::Null)
        }
    };
    let its = Held::read(&said);
    Ok(Some((v, its)))
}

/// Written whole and moved into place, so that who reads never finds half.
fn keep(runs: &Path, set: &str, whose: &str, about: &Value, held: &Held) -> Result<(), String> {
    let path = file(runs, set, whose);
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    let folder = path.parent().expect("made above");
    crate::private::create_dir_all(folder).map_err(said)?;
    let mut v = json!({"for": whose, "since": about["since"], "scopes": about["scopes"], "by": about["by"]});
    for k in ["of", "resource", "wants", "gone"] {
        if !about[k].is_null() {
            v[k] = about[k].clone();
        }
    }
    match sealed_with() {
        None => v["held"] = held.written(),
        Some(key) => {
            let now = crate::inbox::now_ms();
            let place = format!("{set} {whose} {now} {}", crate::login::own_number());
            let text = held.written().to_string();
            v["sealed"] = crate::seals::seal(&text, &key, &place)?.into();
        }
    }
    let tmp = path.with_extension(format!("{}.tmp", crate::login::own_number()));
    crate::private::write(&tmp, v.to_string())
        .and_then(|()| crate::durable::rename(&tmp, &path))
        .map_err(said)
}

/// One at a time for one person at one service, in every process.
fn turn(runs: &Path, set: &str, whose: &str) -> Result<std::fs::File, String> {
    let lock = file(runs, set, whose).with_extension("lock");
    crate::durable::hold(&lock, Duration::from_secs(60), "the sign-in")
}

/// Every connection to `set`, or to any, in the order they were made.
pub fn all(runs: &Path) -> Vec<(String, Value)> {
    let mut out = vec![];
    let folders = std::fs::read_dir(runs.join(FOLDER)).into_iter().flatten();
    for folder in folders.flatten() {
        let set = folder.file_name().to_string_lossy().into_owned();
        for f in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if f.path().extension().is_none_or(|e| e != "json") {
                continue;
            }
            let text = std::fs::read_to_string(f.path()).unwrap_or_default();
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if let Some(whose) = v["for"].as_str() {
                if let Some(v) = read(runs, &set, whose) {
                    out.push((set.clone(), v));
                }
            }
        }
    }
    out.sort_by_key(|(set, v)| (set.clone(), v["since"].as_u64()));
    out
}

/// When the last of them was made, renewed or taken away: what another
/// process does here is seen by it.
pub fn moved_at(runs: &Path) -> Option<std::time::SystemTime> {
    let folders = std::fs::read_dir(runs.join(FOLDER)).ok()?;
    let when = |f: std::fs::DirEntry| f.metadata().and_then(|m| m.modified()).ok();
    folders.flatten().filter_map(when).max()
}

/// What a connection held that its service is to be told of (`revoked`).
pub struct Left {
    pub tokens: Vec<String>,
    /// The name this program had there, where it was given one.
    pub client: Option<Client>,
}

/// Takes a connection away. None: there was none.
pub fn drop(runs: &Path, set: &str, whose: &str) -> Result<Option<Left>, String> {
    if !file(runs, set, whose).is_file() {
        return Ok(None);
    }
    let _turn = turn(runs, set, whose)?;
    let path = file(runs, set, whose);
    let had = held(runs, set, whose);
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    crate::bell::written();
    // Sealed with a key that is gone, it is of no use to anybody.
    let had = had.ok().flatten().map(|(_, h)| h).unwrap_or_default();
    Ok(Some(Left {
        tokens: [had.refresh, had.token].into_iter().flatten().collect(),
        client: had.client.map(|(id, secret)| Client { id, secret }),
    }))
}

// ---- the token of a call --------------------------------------------------------

/// What a call without a connection is told: it is the kind of failure that a
/// refused key is.
pub(crate) fn none_of(set: &str, whose: &str, why: Option<&str>) -> String {
    let why = why.map(|w| format!(" ({w})")).unwrap_or_default();
    format!(
        "HTTP 401 before `{set}` was asked: {whose} is not signed in there{why}. `connect {set} for ...` asks them to"
    )
}

/// The token they have there while it is good: nobody is asked for another.
pub fn fresh(runs: &Path, set: &str, whose: &str) -> Option<String> {
    let (v, h) = held(runs, set, whose).ok()??;
    let now = crate::inbox::now_ms();
    let there = h.token.filter(|_| h.until.is_none_or(|t| t > now));
    there.filter(|_| v["gone"].is_null())
}

/// The server let this person in, and not to this: the next `connect` asks
/// them for these too. Only where the program leaves it to the server to say
/// what it asks for.
pub fn wants(runs: &Path, set: &str, whose: &str, scopes: &[String]) {
    let Ok(_turn) = turn(runs, set, whose) else {
        return;
    };
    if let Ok(Some((mut about, h))) = held(runs, set, whose) {
        let more = leads::both(&listed(&about["wants"]), scopes);
        about["wants"] = json!(more);
        let _ = keep(runs, set, whose, &about, &h);
    }
}

/// The token to send now for this person. `asks` is who this program is at
/// the sign-in; what it asks with is put in here.
pub fn token(
    mut asks: Asks,
    runs: &Path,
    set: &str,
    whose: &str,
    post: impl Fn(&str, Option<&str>) -> Answer,
) -> Result<String, String> {
    let now = crate::inbox::now_ms();
    let usable = |h: &Held| {
        let there = h.token.clone();
        there.filter(|_| h.until.is_none_or(|t| t > now))
    };
    let read = || match held(runs, set, whose)? {
        None => Err(none_of(set, whose, None)),
        Some((v, _)) if !v["gone"].is_null() => Err(none_of(set, whose, v["gone"].as_str())),
        Some(both) => Ok(both),
    };
    if let Some(t) = usable(&read()?.1) {
        return Ok(t);
    }
    let _turn = turn(runs, set, whose)?;
    // Another may have asked meanwhile.
    let (mut about, mut h) = read()?;
    if let Some(t) = usable(&h) {
        return Ok(t);
    }
    let gone = |about: &mut Value, why: &str| {
        about["gone"] = why.into();
        keep(runs, set, whose, about, &Held::default())?;
        Err(none_of(set, whose, Some(why)))
    };
    let Some(refresh) = h.refresh.clone() else {
        return gone(&mut about, "the sign-in was good for a time only");
    };
    if let Some((id, secret)) = &h.client {
        (asks.client, asks.secret) = (id.clone(), secret.clone());
    }
    asks.behalf = Behalf::Refresh(refresh);
    let new = match crate::oauth::ask(&asks, None, post) {
        Ok(new) => new,
        // The one answer that says that asking again is no use (RFC 6749, 5.2).
        Err(n) if n.code.as_deref() == Some("invalid_grant") => {
            return gone(&mut about, "it was taken back, or it ran out");
        }
        Err(n) => return Err(n.why),
    };
    h.take(new, now);
    keep(runs, set, whose, &about, &h)?;
    Ok(h.token.unwrap_or_default())
}

impl Held {
    fn take(&mut self, new: Given, now: u64) {
        let early = |s: u64| s - crate::oauth::early(s);
        self.until = new.lasts.map(|s| now + 1000 * early(s.min(31_536_000)));
        for t in [Some(&new.token), new.refresh.as_ref()]
            .into_iter()
            .flatten()
        {
            crate::redact::register_tenant_key("account token", t);
        }
        self.token = Some(new.token);
        self.refresh = new.refresh.or(self.refresh.take());
    }
}

/// The service did not take this token. Whether there is another to be had:
/// the next call asks for it.
pub fn refused(runs: &Path, set: &str, whose: &str, token: &str) -> bool {
    let Ok(_turn) = turn(runs, set, whose) else {
        return false;
    };
    let Ok(Some((mut about, mut h))) = held(runs, set, whose) else {
        return false;
    };
    if h.token.as_deref() != Some(token) {
        // It has been renewed since, or is about to be: another call that
        // was refused has taken it away and asks for the next.
        return h.token.is_some() || h.refresh.is_some();
    }
    let again = h.refresh.is_some();
    match again {
        true => h.token = None,
        false => {
            about["gone"] = "the service no longer takes it".into();
            h = Held::default();
        }
    }
    keep(runs, set, whose, &about, &h).is_ok() && again
}

// ---- where people sign in -------------------------------------------------------

/// Asks an address, as `signed::request` does.
pub type Get<'a> = dyn Fn(&str) -> Answer + 'a;

/// What a sign-in says of itself.
pub(crate) fn described(issuer: &str, get: &Get) -> Result<Value, String> {
    static ALL: OnceLock<Mutex<HashMap<String, (Value, Instant)>>> = OnceLock::new();
    let all = || {
        let all = ALL.get_or_init(Default::default).lock();
        all.unwrap_or_else(|e| e.into_inner())
    };
    let had = all().get(issuer).cloned();
    if let Some((v, _)) = had.filter(|(_, at)| at.elapsed() < Duration::from_secs(600)) {
        return Ok(v);
    }
    let v = crate::signed::describes(issuer, get)?;
    all().insert(issuer.to_string(), (v.clone(), Instant::now()));
    Ok(v)
}

/// One address of a sign-in: written in the program, or what the `issuer`
/// says of it. On https, or on this machine.
fn at(o: &OAuth, written: Option<&Told>, name: &str, get: &Get) -> Result<String, String> {
    if let Some(w) = written {
        return crate::oauth::address(w, "a sign-in");
    }
    let hide = crate::net::hide;
    let issuer = &crate::oauth::address(o.at(), "a sign-in")?;
    let said = described(issuer, get)?;
    let at = said[name]
        .as_str()
        .ok_or_else(|| format!("{} does not say its `{name}`", hide(issuer)))?;
    match at.starts_with("https://") || at.starts_with("http://") && crate::net::is_local(at) {
        true => Ok(at.to_string()),
        false => Err(format!(
            "the `{name}` of {} is not on https://",
            hide(issuer)
        )),
    }
}

/// Whether a place where people sign in checks the proof that goes with it
/// (PKCE), by what it says of itself. `sure`: it must say so.
pub fn proves(issuer: &str, said: &Value, sure: bool) -> Result<(), String> {
    let who = crate::net::hide(issuer);
    match said["code_challenge_methods_supported"].as_array() {
        Some(all) if all.iter().any(|m| m == "S256") => Ok(()),
        Some(_) => Err(format!(
            "{who} takes no proof by `S256` (its `code_challenge_methods_supported`): a sign-in there could be taken over by somebody else"
        )),
        None if sure => Err(format!(
            "{who} does not say that it checks who asks (`code_challenge_methods_supported`), and the program says `pkce: required`"
        )),
        None => Ok(()),
    }
}

/// This program, as a sign-in knows it: with the values in hand.
pub struct Client {
    pub id: String,
    pub secret: Option<String>,
}

/// What the server says of this program at `WHO`: `base` is its address, and
/// `backs` where at it people come back to.
pub fn who(base: &str, program: &str, backs: &[&str]) -> Value {
    let backs: Vec<String> = backs.iter().map(|b| format!("{base}{b}")).collect();
    json!({
        "client_id": format!("{base}{WHO}"), "client_name": program, "client_uri": base,
        "redirect_uris": backs, "application_type": "web",
        "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    })
}

/// The name this program goes by at a sign-in that takes whoever asks. It is
/// the address where this server says who it is, at one that reads it there;
/// elsewhere the sign-in gives a name (RFC 7591), for one address to come
/// back to: it is asked for once and kept.
pub fn registered(
    runs: &Path,
    (ep, o): (&Endpoint, &OAuth),
    program: &str,
    back: &str,
    get: &Get,
    post: &dyn Fn(&str, &Value) -> Answer,
) -> Result<Client, String> {
    let base = back.strip_suffix(o.back()).unwrap_or("");
    let said = match o.issuer {
        Some(_) => described(&crate::oauth::address(o.at(), "a sign-in")?, get)?,
        // The program says all the addresses itself.
        None => Value::Null,
    };
    let reads = said["client_id_metadata_document_supported"] == true;
    // It has to come here to read it: from outside, and over HTTPS.
    if reads && base.starts_with("https://") && !crate::net::is_local(base) {
        return Ok(Client {
            id: format!("{base}{WHO}"),
            secret: None,
        });
    }
    if reads && said["registration_endpoint"].is_null() && o.register.is_none() {
        return Err(format!(
            "{} reads who this program is at its own address, and {back} is not one that it can come to: serve the program at an https address (`LEASH_PUBLIC_URL`)",
            crate::net::hide(&o.place())
        ));
    }
    let folder = runs.join(FOLDER).join(ep.account());
    let own = o.register.as_ref().and_then(Told::now);
    let own = own.map_or_else(|| o.place(), |r| format!("{} {r}", o.place()));
    let path = folder.join(format!("{}.client", hashed(&format!("{own} {back}"))));
    let _turn = crate::durable::hold(
        &path.with_extension("lock"),
        Duration::from_secs(60),
        "the sign-in",
    )?;
    let read = |v: &Value| {
        let id = v["client_id"].as_str()?.to_string();
        let secret = v["client_secret"].as_str().map(str::to_string);
        Some(Client { id, secret })
    };
    let had = crate::journal::text_if_any(&path)?;
    let had = had.and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let now = crate::inbox::now_ms() / 1000;
    let fresh = |v: &Value| {
        v["client_secret_expires_at"]
            .as_u64()
            .is_none_or(|t| t == 0 || t > now)
    };
    if let Some(c) = had.filter(fresh).as_ref().and_then(read) {
        return Ok(c);
    }
    let to = at(o, o.register.as_ref(), "registration_endpoint", get)?;
    let asked = json!({
        "client_name": program, "redirect_uris": [back],
        // One that a sign-in lets come back to this machine.
        "application_type": if crate::net::is_local(back) { "native" } else { "web" },
        "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
        "token_endpoint_auth_method": "none", "scope": o.scopes.join(" "),
    });
    let shown = crate::net::hide(&to);
    let (status, body) = post(&to, &asked)?;
    let said: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let c = read(&said).filter(|_| status < 300).ok_or_else(|| {
        let why = said["error_description"]
            .as_str()
            .or(said["error"].as_str());
        format!(
            "HTTP {status} from {shown}, asked for a name for this program: {}",
            why.unwrap_or("it did not say why")
        )
    })?;
    crate::durable::replace(&path, said.to_string().as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(c)
}

/// What this server makes of a secret of its own, for one thing at a time.
fn made(secret: &[u8], of: &[&str]) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    let over = json!(["leash account", of]).to_string();
    B64.encode(ring::hmac::sign(&key, over.as_bytes()))
}

/// Whose account is asked for, by a link that only this server can have made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ticket {
    pub set: String,
    pub whose: String,
    /// Which program of the server, and which tenant's runs.
    pub member: String,
    pub tenant: String,
    /// The run that waits for it, and where in it.
    pub run: Option<(String, String)>,
    /// Only whoever began the run may use it, signed in on the page.
    pub own: bool,
    /// When it was made, in milliseconds: one that is for no run is used once.
    pub made: u64,
    /// Until when it opens anything, in seconds.
    pub until: u64,
}

impl Ticket {
    pub fn written(&self, secret: &[u8]) -> String {
        let (run, addr) = self.run.clone().unwrap_or_default();
        let all = json!([
            self.set,
            self.whose,
            self.member,
            self.tenant,
            run,
            addr,
            self.own,
            self.made,
            self.until
        ]);
        let text = B64.encode(all.to_string());
        let mark = made(secret, &["ticket", &text]);
        format!("{text}.{mark}")
    }

    /// What a link says, before it is known to be good: whose secret it is
    /// held to depends on it.
    pub fn claims(text: &str) -> Option<Ticket> {
        let (text, _) = text.split_once('.')?;
        let all: Value = serde_json::from_slice(&B64.decode(text).ok()?).ok()?;
        let of = |i: usize| all[i].as_str().map(str::to_string);
        let run = (of(4)?, of(5)?);
        Some(Ticket {
            set: of(0)?,
            whose: of(1)?,
            member: of(2)?,
            tenant: of(3)?,
            run: (!run.0.is_empty()).then_some(run),
            own: all[6].as_bool()?,
            made: all[7].as_u64()?,
            until: all[8].as_u64()?,
        })
    }

    pub fn read(text: &str, secret: &[u8], now: u64) -> Option<Ticket> {
        let (said, mark) = text.split_once('.')?;
        let good = crate::endpoint::same_token(mark, &made(secret, &["ticket", said]));
        Ticket::claims(text).filter(|t| good && now / 1000 < t.until)
    }
}

/// Where a server answers, and where what its links are signed with is kept:
/// read at the first of them.
struct Served {
    member: String,
    tenant: String,
    kept: String,
    secret: Option<Vec<u8>>,
}

/// The folders of runs that this process serves, and at which address.
#[derive(Default)]
struct Serving {
    base: String,
    of: HashMap<PathBuf, Served>,
}

fn serving() -> std::sync::MutexGuard<'static, Serving> {
    static ALL: OnceLock<Mutex<Serving>> = OnceLock::new();
    let all = ALL.get_or_init(Default::default).lock();
    all.unwrap_or_else(|e| e.into_inner())
}

/// The runs of this folder are served, by this program of the server, whose
/// secret is in the folder `kept`.
pub fn served(runs: &Path, member: &str, tenant: &str, base: &str, kept: &str) {
    let mut all = serving();
    all.base = base.to_string();
    let its = Served {
        member: member.to_string(),
        tenant: tenant.to_string(),
        kept: kept.to_string(),
        secret: None,
    };
    all.of.insert(runs.to_path_buf(), its);
}

/// The address at which this server says it is reached.
pub fn base() -> String {
    serving().base.clone()
}

/// The link by which a person signs in, where the runs of this folder are
/// served. What is not said of `t` is whose folder it is.
pub fn link(runs: &Path, t: Ticket) -> Option<String> {
    let mut all = serving();
    let base = all.base.clone();
    let s = all.of.get_mut(runs)?;
    let t = Ticket {
        member: s.member.clone(),
        tenant: s.tenant.clone(),
        ..t
    };
    if s.secret.is_none() {
        s.secret = match crate::serve::kept_secret(&s.kept) {
            Ok(secret) => Some(secret),
            Err(m) => {
                crate::held_up::told(&m);
                None
            }
        };
    }
    Some(format!("{base}/connect/{}", t.written(s.secret.as_ref()?)))
}

/// The link for what a run waits for (`until::open_waits`): good for as long
/// as it waits.
pub fn link_of(runs: &Path, run: &str, wait: &Value, own: bool) -> Option<String> {
    let c = &wait["connect"];
    let t = Ticket {
        set: c["set"].as_str()?.to_string(),
        whose: c["for"].as_str()?.to_string(),
        run: Some((run.to_string(), wait["addr"].as_str()?.to_string())),
        own,
        until: wait["until"].as_u64()? / 1000,
        ..Ticket::default()
    };
    link(runs, t)
}

/// What a page of ours is known by to its own form.
pub fn mark(secret: &[u8], page: &str, ticket: &str) -> String {
    made(secret, &["page", page, ticket])
}

/// What a browser keeps while somebody signs in: for which link, and at
/// whose place. Sealed, so that it comes back as it was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Begun {
    pub ticket: String,
    /// The name of the place they were sent to, as it says it itself, and
    /// whether it says it with each answer (RFC 9207).
    issuer: Option<String>,
    says_who: bool,
    /// Where the set's own server led them.
    pub led: Option<leads::Led>,
}

impl Begun {
    fn written(&self) -> String {
        let led = self.led.as_ref();
        let led = led.map(|l| json!([l.issuer, l.resource, l.scopes]));
        B64.encode(json!([self.issuer, self.says_who, led]).to_string())
    }

    fn read(text: &str, ticket: &str) -> Option<Begun> {
        let v: Value = serde_json::from_slice(&B64.decode(text).ok()?).ok()?;
        let of = |v: &Value| v.as_str().map(str::to_string);
        let led = |v: &Value| {
            Some(leads::Led {
                issuer: of(&v[0])?,
                resource: of(&v[1])?,
                scopes: listed(&v[2]),
            })
        };
        Some(Begun {
            ticket: ticket.to_string(),
            issuer: of(&v[0]),
            says_who: v[1] == true,
            led: led(&v[2]),
        })
    }

    /// Whether an answer is from the place they were sent to: another's code
    /// is never shown to this one, nor what another says of an error.
    pub fn is_from(&self, iss: Option<&str>) -> bool {
        match (iss, &self.issuer) {
            (Some(iss), Some(own)) => iss == own,
            (Some(_), None) => true,
            (None, _) => !self.says_who,
        }
    }

    /// The sign-in as it was when they left for it.
    pub fn put(&self, o: &OAuth) -> OAuth {
        match self.led.clone() {
            Some(led) => led.put(o),
            None => o.clone(),
        }
    }
}

/// The link that a browser says it was sent to sign in by, before that is
/// known to be so.
pub fn ticket_in(kept: &str) -> Option<&str> {
    kept.rsplit('~').next()
}

/// Sends a person to sign in: the address, and what their browser keeps
/// meanwhile.
#[allow(clippy::too_many_arguments)]
pub fn begin(
    (ep, o): (&Endpoint, &OAuth),
    client: &Client,
    back: &str,
    ticket: &str,
    secret: &[u8],
    now: u64,
    get: &Get,
) -> Result<(String, String), String> {
    let to = at(o, o.authorize.as_ref(), "authorization_endpoint", get)?;
    let must = o.pkce || o.authorize.is_none();
    let mut begun = Begun {
        ticket: ticket.to_string(),
        ..Begun::default()
    };
    if o.issuer.is_some() {
        let issuer = &crate::oauth::address(o.at(), "a sign-in")?;
        match described(issuer, get) {
            Ok(said) => {
                if must {
                    proves(issuer, &said, o.pkce)?;
                }
                begun.issuer = said["issuer"].as_str().map(str::to_string);
                begun.says_who = said["authorization_response_iss_parameter_supported"] == true;
            }
            Err(why) if must => return Err(why),
            Err(_) => begun.issuer = Some(issuer.clone()),
        }
    }
    if o.discovers {
        begun.led = Some(leads::Led {
            issuer: o.place(),
            resource: o.resource.clone().unwrap_or_default(),
            scopes: o.scopes.clone(),
        });
    }
    let mut url = url::Url::parse(&to).map_err(|e| format!("{}: {e}", crate::net::hide(&to)))?;
    let state = crate::login::own_number();
    let until = (now / 1000 + MEANWHILE).to_string();
    let proof = made(secret, &["proof", &state, ticket]);
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", back);
        if !o.scopes.is_empty() {
            q.append_pair("scope", &o.scopes.join(" "));
        }
        q.append_pair("state", &state)
            .append_pair(
                "code_challenge",
                &B64.encode(Sha256::digest(proof.as_bytes())),
            )
            .append_pair("code_challenge_method", "S256");
        if let Some(r) = resource(ep, o) {
            q.append_pair("resource", &r);
        }
        for a in &o.audience {
            q.append_pair("audience", a);
        }
    }
    let from = begun.written();
    let seal = made(secret, &["begun", &state, &until, &from, ticket]);
    let kept = format!("{state}~{until}~{seal}~{from}~{ticket}");
    Ok((url.to_string(), kept))
}

/// The service its token is for: an MCP server's is for that server alone.
pub fn resource(ep: &Endpoint, o: &OAuth) -> Option<String> {
    let one = |u: &String| ep.apis.is_empty() && !u.contains('{');
    let own = || ep.url.clone().filter(one);
    o.resource.clone().or_else(own)
}

/// What a browser kept, if it is good and answers this `state`.
pub fn came_back(
    kept: Option<&str>,
    state: Option<&str>,
    secret: &[u8],
    now: u64,
) -> Option<Begun> {
    let same = crate::endpoint::same_token;
    let mut parts = kept?.splitn(5, '~');
    let (its, until) = (parts.next()?, parts.next()?);
    let (seal, from, ticket) = (parts.next()?, parts.next()?, parts.next()?);
    let good = same(seal, &made(secret, &["begun", its, until, from, ticket]))
        && until.parse::<u64>().is_ok_and(|t| now / 1000 < t)
        && same(state?, its);
    good.then(|| Begun::read(from, ticket)).flatten()
}

/// They came back with a code: it is exchanged, and what it gives is kept.
/// `asks` is who this program is at the sign-in.
#[allow(clippy::too_many_arguments)]
pub fn finish(
    mut asks: Asks,
    (ep, o): (&Endpoint, &OAuth),
    t: &Ticket,
    (state, ticket): (&str, &str),
    code: &str,
    back: &str,
    secret: &[u8],
    runs: &Path,
    post: impl Fn(&str, &str, Option<&str>) -> Answer,
) -> Result<(), String> {
    let client = o
        .registers
        .then(|| (asks.client.clone(), asks.secret.clone()));
    asks.behalf = Behalf::Code {
        code: code.to_string(),
        back: back.to_string(),
        proof: made(secret, &["proof", state, ticket]),
    };
    let to = asks.at.clone();
    let new = crate::oauth::ask(&asks, None, |form, basic| post(&to, form, basic));
    let new = new.map_err(|n| n.why)?;
    let now = crate::inbox::now_ms();
    let mut h = Held {
        client,
        ..Held::default()
    };
    h.take(new, now);
    let mut about = json!({"since": now, "scopes": o.scopes, "by": o.place()});
    if o.discovers {
        about["of"] = json!(leads::server(ep));
        about["resource"] = json!(o.resource);
    }
    let _turn = turn(runs, &t.set, &t.whose)?;
    keep(runs, &t.set, &t.whose, &about, &h)?;
    // Runs of this process that wait for it look again.
    crate::bell::written();
    Ok(())
}

/// Tells a sign-in that what it gave is good for nothing any more (RFC 7009),
/// where it says how. Whether it was told.
pub fn revoked(
    o: &OAuth,
    client: &Client,
    tokens: &[String],
    get: &Get,
    post: impl Fn(&str, &str, Option<&str>) -> Answer,
) -> bool {
    let Some(to) = (o.issuer.is_some() || o.revoke.is_some())
        .then(|| at(o, o.revoke.as_ref(), "revocation_endpoint", get).ok())
        .flatten()
    else {
        return false;
    };
    let mut told = false;
    for t in tokens {
        let mut form = vec![("token", t.as_str()), ("client_id", &client.id)];
        if let Some(s) = &client.secret {
            form.push(("client_secret", s));
        }
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        told |= post(&to, &form, None).is_ok_and(|a| a.0 < 300);
    }
    told
}
