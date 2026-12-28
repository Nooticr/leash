//! Who this machine is, at the cloud it runs on. A program that says
//! `identity: machine` (of `aws { ... }` and `oci { ... }`), `identity:
//! google` or `identity: azure` (of `oauth { ... }`) names no key: the cloud
//! gives the machine one that is good for an hour or so, where the cloud's own
//! tools find it too. `credentials: GOOGLE_CREDENTIALS` is the file that
//! Google gives with an account, and `profile: "work"` what the tools of
//! Amazon or Oracle have been told on this machine.
//!
//! What a cloud keeps for a machine is asked for on the machine itself
//! (`169.254.169.254`), never through a proxy.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Sends this to an address outside of the machine (address, headers, body):
/// the status and what was answered.
pub type Far<'a> = &'a dyn Fn(&str, &[(String, String)], &[u8]) -> Result<(u16, String), String>;

/// What a variable of the machine holds, if anything.
fn var(name: &str) -> Option<String> {
    let held = std::env::var(name).ok()?;
    let held = held.trim();
    (!held.is_empty()).then(|| held.to_string())
}

/// A path as a variable or a file says it: `~/.oci/key.pem`.
fn path(said: &str) -> PathBuf {
    match (said.strip_prefix("~/"), crate::started::home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(said),
    }
}

fn read(at: &std::path::Path, what: &str) -> Result<String, String> {
    std::fs::read_to_string(at).map_err(|e| format!("{what} ({}): {e}", at.display()))
}

/// What a cloud keeps on the machine: asked for without a proxy, and not for
/// long, since nobody answers on a machine that is not that cloud's.
fn near(method: &str, url: &str, headers: &[(&str, &str)]) -> Result<(u16, String), String> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout_connect(Duration::from_secs(2))
            .timeout(Duration::from_secs(10))
            .build()
    });
    let mut tries = 0;
    loop {
        tries += 1;
        let mut req = agent.request(method, url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        return match req.call() {
            Ok(r) => {
                let code = r.status();
                let text = r.into_string().map_err(|e| format!("{url}: {e}"))?;
                Ok((code, text))
            }
            Err(ureq::Error::Status(429 | 500 | 502 | 503 | 504, _)) if tries < 4 => {
                std::thread::sleep(Duration::from_millis(200 << tries));
                continue;
            }
            Err(ureq::Error::Status(code, r)) => Ok((code, r.into_string().unwrap_or_default())),
            Err(_) => Err(format!("{} does not answer", crate::net::hide(url))),
        };
    }
}

/// The same, where only a yes is of use.
fn told(method: &str, url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
    match near(method, url, headers)? {
        (200..=299, text) => Ok(text),
        (code, text) => Err(format!(
            "{} answered {code}{}",
            crate::net::hide(url),
            short(&text)
        )),
    }
}

/// What a refusal says, on one line.
fn short(text: &str) -> String {
    let one: Vec<&str> = text.split_whitespace().collect();
    let one: String = one.join(" ").chars().take(300).collect();
    match one.is_empty() {
        true => String::new(),
        false => format!(": {one}"),
    }
}

fn as_json(text: &str, of: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|_| format!("{of} answered no JSON"))
}

/// What was given for a while, by who asked for what: steps side by side that
/// need the same ask for it once.
type Slot = Arc<Mutex<Option<(Vec<String>, Instant)>>>;

fn slots() -> std::sync::MutexGuard<'static, HashMap<String, Slot>> {
    static ALL: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    let all = ALL.get_or_init(Default::default).lock();
    all.unwrap_or_else(|e| e.into_inner())
}

/// What is held under this name, or what `ask` gives now: some texts, and for
/// how many seconds they are good.
fn kept(
    name: &str,
    ask: impl FnOnce() -> Result<(Vec<String>, u64), String>,
) -> Result<Vec<String>, String> {
    let slot = slots().entry(name.to_string()).or_default().clone();
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((all, until)) = held.as_ref() {
        if *until > Instant::now() {
            return Ok(all.clone());
        }
    }
    *held = None;
    let (all, lasts) = ask()?;
    let lasts = lasts.min(86_400);
    let until = Instant::now() + Duration::from_secs(lasts - crate::oauth::early(lasts));
    *held = Some((all.clone(), until));
    Ok(all)
}

/// A service turned this one down: it is asked for anew. Whether it was one
/// of those held.
pub fn forget(token: &str) -> bool {
    let all: Vec<Slot> = slots().values().cloned().collect();
    all.into_iter().any(|slot| {
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        let its = (held.as_ref()).is_some_and(|(all, _)| all.iter().any(|t| t == token));
        if its {
            *held = None;
        }
        its
    })
}

/// How many seconds there are until then.
fn until(when: &Value) -> Option<u64> {
    let at = chrono::DateTime::parse_from_rfc3339(when.as_str()?).ok()?;
    let left = at.timestamp() - chrono::Utc::now().timestamp();
    Some(left.max(0) as u64)
}

/// A number, as JSON has it or in quotes.
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

/// One part of a file of settings (`[work]`, then `region = eu-west-1`).
fn part(text: &str, name: &str) -> Option<HashMap<String, String>> {
    let mut out: Option<HashMap<String, String>> = None;
    let mut inside = false;
    for line in text.lines() {
        // (A line set in belongs to the one before it.)
        let set_in = line.starts_with([' ', '\t']);
        let l = line.trim();
        if l.is_empty() || l.starts_with(['#', ';']) {
            continue;
        }
        if let Some(head) = l.strip_prefix('[').and_then(|l| l.split(']').next()) {
            let head = head.split_whitespace().collect::<Vec<_>>().join(" ");
            inside = head == name;
            if inside {
                out.get_or_insert_with(Default::default);
            }
            continue;
        }
        if let (true, false, Some((k, v))) = (inside, set_in, l.split_once('=')) {
            let all = out.get_or_insert_with(Default::default);
            all.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    out
}

/// Where this machine has it from who it is at that cloud, as far as that is
/// known before the cloud is asked: for `leash doctor`.
pub fn found(cloud: &str, profile: Option<&str>) -> Result<String, String> {
    let itself = || "what the machine itself is told there, once it is asked".to_string();
    let by = |v: &str| format!("`{v}`");
    let set = |v: &str| var(v).is_some();
    Ok(match (cloud, profile) {
        ("aws", Some(name)) => {
            let there = profile_of_amazon(name)?;
            there.ok_or_else(|| format!("Amazon's tools have no profile `{name}` here"))?;
            format!("the profile `{name}`")
        }
        ("oci", Some(name)) => {
            profile_of_oracle(name)?;
            format!("the profile `{name}`")
        }
        ("google", _) => google_here()?.map_or_else(itself, |(_, what)| what),
        ("azure", _) if set("AZURE_FEDERATED_TOKEN_FILE") => by("AZURE_FEDERATED_TOKEN_FILE"),
        ("azure", _) if set("IDENTITY_ENDPOINT") => by("IDENTITY_ENDPOINT"),
        ("aws", _) if set("AWS_ACCESS_KEY_ID") && set("AWS_SECRET_ACCESS_KEY") => {
            by("AWS_ACCESS_KEY_ID")
        }
        ("aws", _) if set("AWS_WEB_IDENTITY_TOKEN_FILE") && set("AWS_ROLE_ARN") => {
            by("AWS_WEB_IDENTITY_TOKEN_FILE")
        }
        ("aws", _) => {
            let own = var("AWS_PROFILE").unwrap_or("default".into());
            match (profile_of_amazon(&own), container_of_amazon()?) {
                (Ok(Some(_)), _) => format!("the profile `{own}`"),
                (_, Some(_)) => "what its container is told".into(),
                (Err(why), _) => return Err(why),
                _ => itself(),
            }
        }
        ("oci", _) if set("OCI_RESOURCE_PRINCIPAL_VERSION") => by("OCI_RESOURCE_PRINCIPAL_RPST"),
        _ => itself(),
    })
}

/// How the maker of a cloud is called.
pub fn maker(cloud: &str) -> &'static str {
    match cloud {
        "aws" => "Amazon",
        "oci" => "Oracle",
        "azure" => "Microsoft",
        _ => "Google",
    }
}

// ---- Amazon -------------------------------------------------------------

/// What Amazon knows somebody by.
#[derive(Debug, Clone, PartialEq)]
pub struct Keys {
    pub id: String,
    pub secret: String,
    pub session: Option<String>,
}

impl Keys {
    fn of(all: Vec<String>) -> Keys {
        let mut all = all.into_iter();
        let mut next = || all.next().unwrap_or_default();
        Keys {
            id: next(),
            secret: next(),
            session: Some(next()).filter(|s| !s.is_empty()),
        }
    }

    /// As Amazon's services write them, with how long they are good for.
    fn read(text: &str, of: &str) -> Result<(Vec<String>, u64), String> {
        let v = as_json(text, of)?;
        let get = |k: &str| v[k].as_str().map(String::from);
        let (Some(id), Some(secret)) = (get("AccessKeyId"), get("SecretAccessKey")) else {
            let why = v["Message"].as_str().or(v["Code"].as_str());
            return Err(format!(
                "{of} gave no keys{}",
                why.map(|w| format!(": {w}")).unwrap_or_default()
            ));
        };
        let session = get("Token").or(get("SessionToken")).unwrap_or_default();
        let lasts = until(&v["Expiration"]).unwrap_or(900);
        Ok((vec![id, secret, session], lasts))
    }
}

/// The keys of a profile of Amazon's tools, in the files where they keep them.
/// None: there is no such profile.
fn profile_of_amazon(name: &str) -> Result<Option<Keys>, String> {
    let (own, home) = (
        var("AWS_SHARED_CREDENTIALS_FILE").unwrap_or("~/.aws/credentials".into()),
        var("AWS_CONFIG_FILE").unwrap_or("~/.aws/config".into()),
    );
    let mut all: HashMap<String, String> = HashMap::new();
    let mut there = false;
    let long = format!("profile {name}");
    for (at, names) in [(home, [name, long.as_str()]), (own, [name, name])] {
        let Ok(text) = std::fs::read_to_string(path(&at)) else {
            continue;
        };
        if let Some(its) = names.iter().find_map(|n| part(&text, n)) {
            there = true;
            all.extend(its);
        }
    }
    if !there {
        return Ok(None);
    }
    let get = |k: &str| all.get(k).filter(|v| !v.is_empty()).cloned();
    match (get("aws_access_key_id"), get("aws_secret_access_key")) {
        (Some(id), Some(secret)) => Ok(Some(Keys {
            id,
            secret,
            session: get("aws_session_token"),
        })),
        _ => {
            let other = [
                "role_arn",
                "sso_session",
                "sso_start_url",
                "credential_process",
            ];
            let other = other.into_iter().find(|k| all.contains_key(*k));
            Err(match other {
                Some(k) => format!("the profile `{name}` of Amazon's tools has a `{k}`, and Leash takes one that holds keys (`aws_access_key_id`, `aws_secret_access_key`): `aws configure export-credentials --profile {name}` writes them out"),
                None => format!("the profile `{name}` of Amazon's tools holds no `aws_access_key_id` and `aws_secret_access_key`"),
            })
        }
    }
}

/// What Amazon knows this machine by, or the profile that the program names:
/// where Amazon's own tools look for it, and in their order.
pub fn aws(profile: Option<&str>, region: Option<&str>, far: Far) -> Result<Keys, String> {
    if let Some(name) = profile {
        return profile_of_amazon(name)?
            .ok_or_else(|| format!("Amazon's tools have no profile `{name}` on this machine"));
    }
    if let (Some(id), Some(secret)) = (var("AWS_ACCESS_KEY_ID"), var("AWS_SECRET_ACCESS_KEY")) {
        let session = var("AWS_SESSION_TOKEN");
        return Ok(Keys {
            id,
            secret,
            session,
        });
    }
    if let (Some(file), Some(role)) = (var("AWS_WEB_IDENTITY_TOKEN_FILE"), var("AWS_ROLE_ARN")) {
        let name = format!("aws role {role} {file}");
        return kept(&name, || role_of_amazon(&file, &role, region, far)).map(Keys::of);
    }
    let own = var("AWS_PROFILE").unwrap_or("default".into());
    let of_profile = profile_of_amazon(&own);
    if let Ok(Some(keys)) = of_profile {
        return Ok(keys);
    }
    if let Some((url, own)) = container_of_amazon()? {
        let own = own.as_deref().map(|t| ("authorization", t));
        return kept(&format!("aws container {url}"), || {
            Keys::read(
                &told("GET", &url, own.as_slice())?,
                "the container's own service",
            )
        })
        .map(Keys::of);
    }
    let off = var("AWS_EC2_METADATA_DISABLED").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let asked = match off {
        true => Err("`AWS_EC2_METADATA_DISABLED` says not to ask the machine".into()),
        false => kept("aws machine", machine_of_amazon).map(Keys::of),
    };
    // A profile that is there and holds something else is what somebody meant.
    asked.map_err(|why| match of_profile {
        Err(said) => said,
        Ok(_) => format!("this machine has no identity at Amazon: no `AWS_ACCESS_KEY_ID`, no role given to it by variables, no profile `{own}`, and {why}"),
    })
}

/// A role that is given for a token in a file, as Kubernetes puts it there.
fn role_of_amazon(
    file: &str,
    role: &str,
    region: Option<&str>,
    far: Far,
) -> Result<(Vec<String>, u64), String> {
    let token = read(&path(file), "`AWS_WEB_IDENTITY_TOKEN_FILE`")?;
    let session = var("AWS_ROLE_SESSION_NAME").unwrap_or("leash".into());
    let its = var("AWS_REGION").or(var("AWS_DEFAULT_REGION"));
    let at = match (var("AWS_ENDPOINT_URL_STS"), region.or(its.as_deref())) {
        (Some(at), _) => at,
        (None, None) => "https://sts.amazonaws.com/".into(),
        (None, Some(r)) => {
            let of = if r.starts_with("cn-") { ".cn" } else { "" };
            format!("https://sts.{r}.amazonaws.com{of}/")
        }
    };
    let form: Vec<String> = [
        ("Action", "AssumeRoleWithWebIdentity"),
        ("Version", "2011-06-15"),
        ("RoleArn", role),
        ("RoleSessionName", &session),
        ("WebIdentityToken", token.trim()),
    ]
    .iter()
    .map(|(k, v)| format!("{k}={}", crate::live::encoded(v)))
    .collect();
    let kind = "application/x-www-form-urlencoded".to_string();
    let kind = [("content-type".to_string(), kind)];
    let (code, text) = far(&at, &kind, form.join("&").as_bytes())?;
    let one = |name: &str| {
        let (_, rest) = text.split_once(&format!("<{name}>"))?;
        let (it, _) = rest.split_once(&format!("</{name}>"))?;
        Some(it.trim().to_string())
    };
    let shown = crate::net::hide(&at);
    match (one("AccessKeyId"), one("SecretAccessKey")) {
        (Some(id), Some(secret)) if code == 200 => {
            let ends = one("Expiration").map(Value::from).unwrap_or_default();
            let session = one("SessionToken").unwrap_or_default();
            Ok((vec![id, secret, session], until(&ends).unwrap_or(900)))
        }
        _ => {
            let why = one("Message").map(|m| short(&m)).unwrap_or_default();
            Err(format!(
                "{shown} did not give the role `{role}` ({code}){why}"
            ))
        }
    }
}

/// Where a container of Amazon's is told its keys, and what it shows there.
fn container_of_amazon() -> Result<Option<(String, Option<String>)>, String> {
    let url = match (
        var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI"),
        var("AWS_CONTAINER_CREDENTIALS_FULL_URI"),
    ) {
        (Some(rest), _) => format!("http://169.254.170.2{rest}"),
        (None, Some(whole)) => whole,
        (None, None) => return Ok(None),
    };
    // It is shown a token: over plain http, only on the machine itself.
    let host = crate::net::host_of(&url);
    let own = ["169.254.170.2", "169.254.170.23", "fd00:ec2::23"];
    let own = own.contains(&host.trim_matches(['[', ']'])) || crate::net::is_local(&url);
    if !url.starts_with("https://") && !own {
        return Err(format!("`AWS_CONTAINER_CREDENTIALS_FULL_URI` is {}, which is neither on https:// nor on this machine", crate::net::hide(&url)));
    }
    let shows = match var("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE") {
        Some(f) => {
            let t = read(&path(&f), "`AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE`")?;
            Some(t.trim().to_string())
        }
        None => var("AWS_CONTAINER_AUTHORIZATION_TOKEN"),
    };
    Ok(Some((url, shows)))
}

/// The role that a machine of Amazon's has.
fn machine_of_amazon() -> Result<(Vec<String>, u64), String> {
    let at = var("AWS_EC2_METADATA_SERVICE_ENDPOINT").unwrap_or("http://169.254.169.254".into());
    let at = at.trim_end_matches('/');
    let lasts = [("x-aws-ec2-metadata-token-ttl-seconds", "21600")];
    let token = told("PUT", &format!("{at}/latest/api/token"), &lasts)?;
    let shows = [("x-aws-ec2-metadata-token", token.trim())];
    let of = format!("{at}/latest/meta-data/iam/security-credentials/");
    let role = match near("GET", &of, &shows)? {
        (200, text) if !text.trim().is_empty() => text,
        (200 | 404, _) => return Err("this machine of Amazon's was given no role".into()),
        (code, text) => return Err(format!("{of} answered {code}{}", short(&text))),
    };
    let role = role.lines().next().unwrap_or_default().trim();
    Keys::read(&told("GET", &format!("{of}{role}"), &shows)?, &of)
}

// ---- Oracle -------------------------------------------------------------

/// The name a request to Oracle is signed under and the key it is signed
/// with, of this machine or of the profile that the program names.
pub fn oci(profile: Option<&str>, far: Far) -> Result<(String, String), String> {
    if let Some(name) = profile {
        return profile_of_oracle(name);
    }
    if let Some(v) = var("OCI_RESOURCE_PRINCIPAL_VERSION") {
        if v != "2.2" {
            return Err(format!("`OCI_RESOURCE_PRINCIPAL_VERSION` is {v}: Leash knows 2.2, by which Oracle's functions and containers are told who they are"));
        }
        let get = |name: &str| {
            let held = var(name).ok_or_else(|| {
                format!("`OCI_RESOURCE_PRINCIPAL_VERSION` is set, and `{name}` is not")
            })?;
            match std::path::Path::new(&held).is_absolute() {
                true => read(&path(&held), &format!("`{name}`")),
                false => Ok(held),
            }
        };
        let token = get("OCI_RESOURCE_PRINCIPAL_RPST")?;
        return Ok((shows(&token), get("OCI_RESOURCE_PRINCIPAL_PRIVATE_PEM")?));
    }
    let all = kept("oci machine", || machine_of_oracle(far)).map_err(|why| {
        format!("this machine has no identity at Oracle: no `OCI_RESOURCE_PRINCIPAL_VERSION`, and {why}")
    })?;
    let mut all = all.into_iter();
    let mut next = || all.next().unwrap_or_default();
    Ok((next(), next()))
}

/// How a request names a token that Oracle gave.
pub fn shows(token: &str) -> String {
    format!("ST${}", token.trim())
}

fn profile_of_oracle(name: &str) -> Result<(String, String), String> {
    let at = path(&var("OCI_CONFIG_FILE").unwrap_or("~/.oci/config".into()));
    let text = read(&at, "what Oracle's tools have been told")?;
    let (own, usual) = (part(&text, name), part(&text, "DEFAULT"));
    let own = own.ok_or_else(|| format!("{} has no profile `{name}`", at.display()))?;
    // (What a profile does not say is said by the usual one.)
    let get = |k: &str| {
        let said = own.get(k).or(usual.as_ref().and_then(|u| u.get(k)));
        said.filter(|v| !v.is_empty())
            .cloned()
            .ok_or_else(|| format!("the profile `{name}` of {} has no `{k}`", at.display()))
    };
    let file = path(&get("key_file")?);
    let key = read(&file, &format!("the `key_file` of the profile `{name}`"))?;
    if key.contains("ENCRYPTED") {
        return Err(format!("the `key_file` of the profile `{name}` ({}) is locked with a pass phrase, which Leash does not ask for", file.display()));
    }
    let id = match get("security_token_file") {
        Ok(f) => shows(&read(&path(&f), "its `security_token_file`")?),
        Err(_) => format!(
            "{}/{}/{}",
            get("tenancy")?,
            get("user")?,
            get("fingerprint")?
        ),
    };
    Ok((id, key))
}

/// The lines between those that say what a PEM file holds, as one.
fn bare(pem: &str) -> String {
    pem.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("-----"))
        .collect()
}

/// The tenancy a machine's certificate is of: its subject says
/// `opc-tenant:ocid1.tenancy...`, with the length of that before it.
fn tenancy(der: &[u8]) -> Option<String> {
    ["opc-tenant:", "opc-identity:"].iter().find_map(|said| {
        let said = said.as_bytes();
        let at = der.windows(said.len()).position(|w| w == said)?;
        let long = *der.get(at.checked_sub(1)?)? as usize;
        let all = der.get(at + said.len()..at + long)?;
        String::from_utf8(all.to_vec()).ok()
    })
}

/// A machine of Oracle's shows its certificate, and is given a token for a key
/// that it makes for the time the token is good.
fn machine_of_oracle(far: Far) -> Result<(Vec<String>, u64), String> {
    let at = var("OCI_METADATA_BASE_URL").unwrap_or("http://169.254.169.254/opc/v2".into());
    let at = at.trim_end_matches('/');
    let get = |what: &str| {
        told(
            "GET",
            &format!("{at}/{what}"),
            &[("authorization", "Bearer Oracle")],
        )
    };
    let (cert, key) = (get("identity/cert.pem")?, get("identity/key.pem")?);
    let between = get("identity/intermediate.pem")?;
    let no = || format!("{at}/identity/cert.pem is no certificate of a machine of Oracle's");
    let der = STANDARD.decode(bare(&cert)).map_err(|_| no())?;
    let whose = tenancy(&der).ok_or_else(no)?;
    let print = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &der);
    let print: Vec<String> = print.as_ref().iter().map(|b| format!("{b:02X}")).collect();

    let to = match var("OCI_SDK_AUTH_CLIENT_REGION_URL") {
        Some(to) => format!("{}/v1/x509", to.trim_end_matches('/')),
        None => sign_in_of_oracle(&get)?,
    };
    let (public, private) = pair()?;
    let body = json!({
        "certificate": bare(&cert), "publicKey": public,
        "intermediateCertificates": [bare(&between)],
    })
    .to_string();
    let its = crate::login::Key::read(&key, "the key of this machine")?;
    let id = format!("{whose}/fed-x509/{}", print.join(":"));
    let kind = ("content-type".to_string(), "application/json".to_string());
    let mut headers = crate::clouds::asks_oracle((&id, &its), &to, &kind, body.as_bytes())?;
    headers.push(kind);
    let (code, text) = far(&to, &headers, body.as_bytes())?;
    let shown = crate::net::hide(&to);
    if code != 200 {
        return Err(format!("{shown} answered {code}{}", short(&text)));
    }
    let v = as_json(&text, &shown)?;
    let token = v["token"]
        .as_str()
        .ok_or_else(|| format!("{shown} gave no token"))?;
    Ok((vec![shows(token), private], ends(token).unwrap_or(600)))
}

/// Where the machines of a region are given their tokens.
fn sign_in_of_oracle(get: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
    if let Some(v) = get("instance/regionInfo")
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    {
        let of = |k: &str| v[k].as_str().map(str::to_lowercase);
        if let (Some(region), Some(realm)) = (of("regionIdentifier"), of("realmDomainComponent")) {
            return Ok(format!("https://auth.{region}.{realm}/v1/x509"));
        }
    }
    let region = get("instance/region")?.trim().to_lowercase();
    // The oldest regions are told by three letters.
    let region = match region.as_str() {
        "phx" => "us-phoenix-1",
        "iad" => "us-ashburn-1",
        "fra" => "eu-frankfurt-1",
        "lhr" => "uk-london-1",
        r => r,
    };
    Ok(format!("https://auth.{region}.oraclecloud.com/v1/x509"))
}

/// A key made now: its public half as Oracle is told it, its private one in
/// PEM.
fn pair() -> Result<(String, String), String> {
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
    fn no<E>(_: E) -> String {
        "no key could be made to sign with".into()
    }
    let mut rng = getrandom::rand_core::UnwrapErr(getrandom::SysRng);
    let key = rsa::PrivateKey::new(&mut rng, 2048).map_err(no)?;
    let public = key.to_public_key().to_public_key_der().map_err(no)?;
    let private = key.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF).map_err(no)?;
    Ok((STANDARD.encode(public.as_bytes()), private.to_string()))
}

/// For how many seconds a token is good, as it says itself.
fn ends(token: &str) -> Option<u64> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let claims = token.split('.').nth(1)?.trim_end_matches('=');
    let claims = URL_SAFE_NO_PAD.decode(claims).ok()?;
    let claims: Value = serde_json::from_slice(&claims).ok()?;
    let now = chrono::Utc::now().timestamp() as u64;
    Some(claims["exp"].as_u64()?.saturating_sub(now))
}

// ---- Google -------------------------------------------------------------

/// Where Google gives a token. What an account signs is for this address,
/// whichever one its file says.
pub const GOOGLE: &str = "https://oauth2.googleapis.com/token";

/// Whom a file of Google's is of.
pub enum Google {
    /// An account of a service, which signs who it is.
    Account {
        email: String,
        kid: Option<String>,
        key: String,
        at: String,
    },
    /// Somebody who signed in with Google's own tools.
    Person {
        client: String,
        secret: String,
        refresh: String,
        at: String,
    },
}

/// What `credentials: GOOGLE_CREDENTIALS` holds, in JSON. `what`: how it is
/// called where it is wrong.
pub fn google_file(text: &str, what: &str) -> Result<Google, String> {
    let v: Value = serde_json::from_str(text.trim())
        .map_err(|_| format!("{what} is not the file that Google gives for an account (JSON, with its `type`), nor the path of it"))?;
    let get = |k: &str| {
        let said = v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        said.ok_or_else(|| format!("{what} has no `{k}`"))
    };
    let at = get("token_uri").unwrap_or(GOOGLE.into());
    match v["type"].as_str() {
        Some("service_account") => Ok(Google::Account {
            email: get("client_email")?,
            kid: get("private_key_id").ok(),
            key: get("private_key")?,
            at,
        }),
        Some("authorized_user") => Ok(Google::Person {
            client: get("client_id")?,
            secret: get("client_secret")?,
            refresh: get("refresh_token")?,
            at,
        }),
        Some(other) => Err(format!("{what} is of the type `{other}`: Leash reads that of a `service_account` and that of an `authorized_user`")),
        None => Err(format!("{what} does not say its `type`: it is not the file that Google gives for an account")),
    }
}

/// Where the account of a file signs in, as far as this machine knows it now:
/// the variable holds the file, or the path of it.
pub fn google_at(name: &str) -> Option<String> {
    let held = var(name)?;
    let text = match held.starts_with('{') {
        true => held,
        false => std::fs::read_to_string(path(&held)).ok()?,
    };
    match google_file(&text, name).ok()? {
        Google::Account { at, .. } | Google::Person { at, .. } => Some(at),
    }
}

/// The file that Google's own tools go by on this machine, with what it is
/// called: the one that a variable names, or that `gcloud` left.
pub fn google_here() -> Result<Option<(String, String)>, String> {
    if let Some(at) = var("GOOGLE_APPLICATION_CREDENTIALS") {
        let what = "the file of `GOOGLE_APPLICATION_CREDENTIALS`";
        return Ok(Some((read(&path(&at), what)?, what.into())));
    }
    let folder = var("CLOUDSDK_CONFIG").unwrap_or("~/.config/gcloud".into());
    let at = path(&folder).join("application_default_credentials.json");
    let text = std::fs::read_to_string(&at).ok();
    Ok(text.map(|t| (t, at.display().to_string())))
}

/// The token of the account that a machine of Google's has.
pub fn google(scopes: &[String]) -> Result<String, String> {
    let host = var("GCE_METADATA_HOST").unwrap_or("metadata.google.internal".into());
    let all: Vec<String> = scopes.iter().map(|s| crate::live::encoded(s)).collect();
    let url = format!(
        "http://{host}/computeMetadata/v1/instance/service-accounts/default/token?scopes={}",
        all.join(",")
    );
    let ask = || {
        let text = told("GET", &url, &[("metadata-flavor", "Google")])?;
        let v = as_json(&text, &host)?;
        let token = v["access_token"].as_str();
        let token = token.ok_or_else(|| format!("{host} gave no token"))?;
        Ok((
            vec![token.to_string()],
            number(&v["expires_in"]).unwrap_or(600),
        ))
    };
    let all = kept(&format!("google {url}"), ask).map_err(|why: String| {
        format!("this machine has no identity at Google: no `GOOGLE_APPLICATION_CREDENTIALS`, nobody signed in with `gcloud auth application-default login`, and {why}")
    })?;
    Ok(all.into_iter().next().unwrap_or_default())
}

// ---- Microsoft ----------------------------------------------------------

/// The token of the identity that a machine of Microsoft's has, for this
/// service. `client`: which one, where it has several.
pub fn azure(resource: &str, client: Option<&str>, far: Far) -> Result<String, String> {
    let name = format!("azure {resource} {}", client.unwrap_or_default());
    let all = kept(&name, || {
        if let Some(file) = var("AZURE_FEDERATED_TOKEN_FILE") {
            return workload_of_microsoft(&file, resource, client, far);
        }
        let of = crate::live::encoded(resource);
        let its = client.map(|c| format!("&client_id={}", crate::live::encoded(c)));
        let its = its.unwrap_or_default();
        let (url, shows) = match (var("IDENTITY_ENDPOINT"), var("IDENTITY_HEADER")) {
            (Some(at), Some(h)) => (
                format!("{at}?api-version=2019-08-01&resource={of}{its}"),
                ("x-identity-header", h),
            ),
            _ => {
                let at = var("AZURE_POD_IDENTITY_AUTHORITY_HOST");
                let at = at.unwrap_or("http://169.254.169.254".into());
                let at = at.trim_end_matches('/');
                let of = format!("api-version=2018-02-01&resource={of}{its}");
                (
                    format!("{at}/metadata/identity/oauth2/token?{of}"),
                    ("metadata", "true".to_string()),
                )
            }
        };
        let (code, text) = near("GET", &url, &[(shows.0, &shows.1)]).map_err(|why| {
            format!("this machine has no identity at Microsoft: no `AZURE_FEDERATED_TOKEN_FILE`, no `IDENTITY_ENDPOINT`, and {why}")
        })?;
        token_of_microsoft(code, &text, &crate::net::host_of(&url))
    })?;
    Ok(all.into_iter().next().unwrap_or_default())
}

fn token_of_microsoft(code: u16, text: &str, of: &str) -> Result<(Vec<String>, u64), String> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let Some(token) = v["access_token"].as_str().filter(|_| code == 200) else {
        let why = v["error_description"].as_str().unwrap_or(text);
        return Err(format!("{of} gave no token ({code}){}", short(why)));
    };
    let now = chrono::Utc::now().timestamp() as u64;
    let ends = number(&v["expires_on"]).map(|at| at.saturating_sub(now));
    let lasts = number(&v["expires_in"]).or(ends).unwrap_or(600);
    Ok((vec![token.to_string()], lasts))
}

/// A token in a file, as Kubernetes puts it there, for one of Microsoft's.
fn workload_of_microsoft(
    file: &str,
    resource: &str,
    client: Option<&str>,
    far: Far,
) -> Result<(Vec<String>, u64), String> {
    let get = |name: &str| {
        var(name).ok_or_else(|| format!("`AZURE_FEDERATED_TOKEN_FILE` is set, and `{name}` is not"))
    };
    let client = match client {
        Some(c) => c.to_string(),
        None => get("AZURE_CLIENT_ID")?,
    };
    let token = read(&path(file), "`AZURE_FEDERATED_TOKEN_FILE`")?;
    let at = var("AZURE_AUTHORITY_HOST").unwrap_or("https://login.microsoftonline.com".into());
    let at = format!(
        "{}/{}/oauth2/v2.0/token",
        at.trim_end_matches('/'),
        get("AZURE_TENANT_ID")?
    );
    let of = match resource.ends_with("/.default") {
        true => resource.to_string(),
        false => format!("{}/.default", resource.trim_end_matches('/')),
    };
    let form: Vec<String> = [
        ("grant_type", "client_credentials"),
        ("client_id", &client),
        ("scope", &of),
        (
            "client_assertion_type",
            "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
        ),
        ("client_assertion", token.trim()),
    ]
    .iter()
    .map(|(k, v)| format!("{k}={}", crate::live::encoded(v)))
    .collect();
    let kind = "application/x-www-form-urlencoded".to_string();
    let kind = [("content-type".to_string(), kind)];
    let (code, text) = far(&at, &kind, form.join("&").as_bytes())?;
    token_of_microsoft(code, &text, &crate::net::host_of(&at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_file_of_settings_is_read_as_the_tools_do() {
        let text = "# ours\n[default]\naws_access_key_id = A\n s3 =\n  max = 3\n\n[profile  work]\nregion=eu-west-1\n; not this\naws_access_key_id=B=C\n";
        assert_eq!(part(text, "default").unwrap().len(), 1);
        let work = part(text, "profile work").unwrap();
        assert_eq!(work["aws_access_key_id"], "B=C");
        assert_eq!(work["region"], "eu-west-1");
        assert_eq!(part(text, "work"), None);
    }

    #[test]
    fn the_tenancy_is_read_off_a_certificate() {
        let id = "opc-tenant:ocid1.tenancy.oc1..aaa";
        let mut der = vec![0x30, 0x03, 0x0c, id.len() as u8];
        der.extend(id.as_bytes());
        der.extend([0x30, 0x03]);
        assert_eq!(tenancy(&der).as_deref(), Some("ocid1.tenancy.oc1..aaa"));
        let long = format!("opc-tenant:{}", "x".repeat(150));
        let mut der = vec![0x0c, 0x81, long.len() as u8];
        der.extend(long.as_bytes());
        der.push(0x30);
        assert_eq!(tenancy(&der).map(|t| t.len()), Some(150));
        assert_eq!(tenancy(b"nothing of that"), None);
    }

    #[test]
    fn a_key_that_is_made_signs() {
        let (public, private) = pair().unwrap();
        let key = crate::login::Key::read(&private, "it").unwrap();
        assert!(key.over(b"a request").is_ok());
        assert!(public.starts_with("MIIB"), "{public}");
    }
}
