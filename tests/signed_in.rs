//! Callers who signed in (`signed_in:`): an endpoint, a route and the tools
//! of a program take the token that an identity provider gave a person, know
//! who it is, and keep each person's runs to them.

mod support_port;

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use leash::signed::{self, No};
use ring::rand::SystemRandom;
use ring::signature::{self as rs, EcdsaKeyPair, Ed25519KeyPair, KeyPair as _};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A place people sign in at: it signs tokens, and publishes its keys.
struct Place {
    url: String,
    keys: Arc<Mutex<Vec<Value>>>,
    /// What it was asked, and whether it answers.
    asked: Arc<Mutex<Vec<String>>>,
    down: Arc<Mutex<bool>>,
}

struct Key {
    pair: EcdsaKeyPair,
    kid: String,
}

impl Key {
    fn new(kid: &str) -> Key {
        let (alg, rng) = (&rs::ECDSA_P256_SHA256_FIXED_SIGNING, SystemRandom::new());
        let der = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        Key {
            pair: EcdsaKeyPair::from_pkcs8(alg, der.as_ref(), &rng).unwrap(),
            kid: kid.into(),
        }
    }

    fn published(&self) -> Value {
        let point = self.pair.public_key().as_ref();
        json!({"kty": "EC", "crv": "P-256", "use": "sig", "kid": self.kid,
            "x": B64.encode(&point[1..33]), "y": B64.encode(&point[33..])})
    }

    fn signs(&self, claims: &Value) -> String {
        self.signs_as(
            json!({"alg": "ES256", "typ": "at+jwt", "kid": self.kid}),
            claims,
        )
    }

    fn signs_as(&self, head: Value, claims: &Value) -> String {
        let text = format!(
            "{}.{}",
            B64.encode(head.to_string()),
            B64.encode(claims.to_string())
        );
        let sig = self
            .pair
            .sign(&SystemRandom::new(), text.as_bytes())
            .unwrap();
        format!("{text}.{}", B64.encode(sig.as_ref()))
    }
}

fn place() -> Place {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", on.local_addr().unwrap());
    let p = Place {
        url: url.clone(),
        keys: Default::default(),
        asked: Default::default(),
        down: Default::default(),
    };
    let (keys, asked, down) = (p.keys.clone(), p.asked.clone(), p.down.clone());
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut first = String::new();
            let _ = r.read_line(&mut first);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) < 3 {
                    break;
                }
            }
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            asked.lock().unwrap().push(path.clone());
            let (status, body) = match path.as_str() {
                _ if *down.lock().unwrap() => (503, json!({})),
                "/.well-known/openid-configuration" => (
                    200,
                    json!({"issuer": url, "jwks_uri": format!("{url}/keys")}),
                ),
                "/keys" => (200, json!({"keys": *keys.lock().unwrap()})),
                _ => (404, json!({})),
            };
            let body = body.to_string();
            let _ = write!(
                r.get_mut(),
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    p
}

const PROGRAM: &str = r#"use roles { owner, customer }

type Mine { person: Text, email: Text?, groups: List<Text>, note: Text }

workflow desk(note: Text, person: Text, email: Text?, groups: List<Text> = []) -> Mine {
  expose "/desk" as customer {
    signed_in: LOGIN_URL for "desk"
    claims: { person: "sub"  email: "email"  groups: "realm.groups" }
    mcp: yes
    a2a: yes
    wait: 5s
  }
  access { decide: [owner] }
  if note == "ask" {
    ask customer -> sure: Approval { label: "Sure?" }
  }
  let out = Mine { person: person, email: email, groups: groups, note: note }
  ensure out.person.exists
  return out
}

workflow page(person: Text, n: Int = 1) -> Text {
  route get "/me/{n}" as customer { signed_in: LOGIN_URL for "desk"  claims: { person: "sub" }  reply: text }
  access { decide: [owner] }
  let out = "{person} {n}"
  ensure out.exists
  return out
}

workflow ours(person: Text) -> Text {
  expose "/ours" as customer { signed_in: LOGIN_URL for "desk" tenant "org"  claims: { person: "sub" } }
  access { decide: [owner] }
  let out = "ours {person}"
  ensure out.exists
  return out
}

test "who asks is an input like another in a test" {
  run desk(note: "n", person: "u1", email: none) as customer
  expect result == Mine { person: "u1", email: none, groups: [], note: "n" }
}
"#;

struct Served {
    child: Child,
    url: String,
    dir: std::path::PathBuf,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn serve(name: &str, login: &str, more: &[&str]) -> Served {
    let dir = std::env::temp_dir().join(format!("leash-signed-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), PROGRAM).unwrap();
    let port = support_port::free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .args(more)
        .current_dir(&dir)
        .env("LOGIN_URL", login)
        .env("LEASH_TOKEN", "the-owner")
        .stdout(Stdio::null())
        .stderr(Stdio::from(
            std::fs::File::create(dir.join("err.txt")).unwrap(),
        ))
        .spawn()
        .unwrap();
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Served {
        child,
        url: format!("http://127.0.0.1:{port}"),
        dir,
    }
}

fn call(method: &str, url: &str, token: &str, body: Option<Value>) -> (u16, Value, String) {
    let mut req = ureq::request(method, url)
        .timeout(Duration::from_secs(20))
        .set("accept", "application/json, text/event-stream");
    if !token.is_empty() {
        req = req.set("authorization", &format!("Bearer {token}"));
    }
    let r = match body {
        Some(b) => req
            .set("content-type", "application/json")
            .send_string(&b.to_string()),
        None => req.call(),
    };
    let r = match r {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let (status, how) = (
        r.status(),
        r.header("www-authenticate").unwrap_or("").to_string(),
    );
    let text = r.into_string().unwrap_or_default();
    let v = serde_json::from_str(&text).unwrap_or(json!(text));
    (status, v, how)
}

/// As a client that takes JSON alone.
fn ask(method: &str, url: &str, token: &str, body: Option<Value>) -> (u16, Value) {
    let mut req = ureq::request(method, url)
        .timeout(Duration::from_secs(20))
        .set("authorization", &format!("Bearer {token}"));
    if body.is_some() {
        req = req.set("content-type", "application/json");
    }
    let r = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let r = match r {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = r.status();
    let text = r.into_string().unwrap_or_default();
    (status, serde_json::from_str(&text).unwrap_or(json!(text)))
}

#[test]
fn a_token_is_held_to_all_it_must_say() {
    let (key, other) = (Key::new("a"), Key::new("a"));
    let issuer = "https://one.example.com/realms/shop";
    let asked = Mutex::new(vec![]);
    let get = |url: &str| -> signed::Answer {
        asked.lock().unwrap().push(url.to_string());
        Ok(match url {
            "https://one.example.com/realms/shop/.well-known/openid-configuration" => {
                (404, "".into())
            }
            "https://one.example.com/.well-known/oauth-authorization-server/realms/shop" => (
                200,
                json!({"issuer": issuer, "jwks_uri": "https://keys.example.com/k"}).to_string(),
            ),
            "https://keys.example.com/k" => (200, json!({"keys": [key.published()]}).to_string()),
            _ => panic!("{url}"),
        })
    };
    let good = json!({"iss": issuer, "aud": "desk", "sub": "u1", "exp": now() + 600});
    let with = |k: &str, v: Value| {
        let mut c = good.clone();
        c[k] = v;
        c
    };
    let is = |token: &str| signed::person(issuer, "desk", token, &get);
    let who = is(&key.signs(&good)).unwrap();
    assert_eq!((who.issuer.as_str(), who.subject.as_str()), (issuer, "u1"));
    assert_eq!(asked.lock().unwrap().len(), 3);
    // The keys are kept.
    is(&key.signs(&with("aud", json!(["x", "desk"])))).unwrap();
    is(&key.signs(&with("exp", json!(now() - 30)))).unwrap();
    assert_eq!(asked.lock().unwrap().len(), 3);

    let no = |token: &str, why: &str| match is(token) {
        Err(No::Token(m)) if m.contains(why) => {}
        other => panic!("not refused for `{why}`: {other:?}"),
    };
    no("s3cret", "not the token of a sign-in");
    no("a.b.c", "not the token of a sign-in");
    no(
        &key.signs(&with("iss", json!("https://two.example.com"))),
        "from another sign-in",
    );
    no(
        &key.signs(&with("aud", json!("shop"))),
        "for another program",
    );
    no(
        &key.signs(&with("aud", json!(["shop"]))),
        "for another program",
    );
    no(
        &key.signs(&with("aud", json!("desk-2"))),
        "for another program",
    );
    no(&key.signs(&with("exp", json!(now() - 120))), "run out");
    no(&key.signs(&with("exp", Value::Null)), "until when");
    no(&key.signs(&with("exp", json!("4102444800"))), "until when");
    no(&key.signs(&with("nbf", json!(now() + 600))), "not good yet");
    no(&key.signs(&with("sub", Value::Null)), "who its bearer is");
    no(&key.signs(&with("sub", json!(""))), "who its bearer is");
    // Signed by somebody else, or not at all, or with what everyone knows.
    no(&other.signs(&good), "its signature is not of the sign-in");
    let whole = key.signs(&good);
    let (text, _) = whole.rsplit_once('.').unwrap();
    no(&format!("{text}."), "its signature is not of the sign-in");
    let (head, rest) = whole.split_once('.').unwrap();
    let (_, sig) = rest.split_once('.').unwrap();
    let theirs = B64.encode(with("sub", json!("u2")).to_string());
    no(
        &format!("{head}.{theirs}.{sig}"),
        "its signature is not of the sign-in",
    );
    for alg in ["none", "HS256", "ES256K", "RS1"] {
        no(
            &key.signs_as(json!({"alg": alg, "kid": "a"}), &good),
            "not checked here",
        );
    }
    no(
        &key.signs_as(json!({"alg": "RS256", "kid": "a"}), &good),
        "its signature is not of the sign-in",
    );
    no(
        &key.signs_as(json!({"alg": "ES256", "kid": "b"}), &good),
        "its signature is not of the sign-in",
    );
    no(
        &key.signs_as(json!({"alg": "ES256", "kid": "a", "crit": ["x"]}), &good),
        "`crit`",
    );
    // With no name of a key, each is tried.
    is(&key.signs_as(json!({"alg": "ES256"}), &good)).unwrap();
}

#[test]
fn the_ways_a_token_is_signed() {
    const N: &str = "rW0qaXUIHnvcKJQ1Nr3BxfW0ek3nI1RKqTrOEx8d_SxkMCRLVCnlP_yI16FncQcp5sZmrww_UbnYLWVfFjcWcGXkSWWkEI1C7fbSP8-JWVPon6Iqa_BoU7GKlNYJnLzqdCkRh3BJhQ07Wz5EkX5s0kqPpqZ5QXMrWlqkj0_0vH6n99JulNYT1Id2ImHxXxnFSxXyaRgzGg3cT4hMELNLSQJzsiprWFoS87igRWFcyXG7sN0jeVUyCr7OMd8lRU3995hXXyq5Aye2IBeLJ1QH7zgq0eHuIqXAI-FmM0HJXv98gqXIM40Y1HwPfetlTk3osyW5Cl_Y63BcyoVoSoGtsQ";
    const RS256: &str = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6InIxIn0.eyJpc3MiOiJodHRwczovL2xvZ2luLmV4YW1wbGUuY29tLyIsImF1ZCI6WyJkZXNrIiwib3RoZXIiXSwic3ViIjoiYXV0aDB8MSIsImV4cCI6NDEwMjQ0NDgwMCwic2NvcGUiOiJyZWFkIHdyaXRlIiwiaHR0cHM6Ly9leGFtcGxlLmNvbS9ncm91cHMiOlsib3BzIiwiZGV2Il0sInJlYWxtX2FjY2VzcyI6eyJyb2xlcyI6WyJhZG1pbiJdfX0.KUVFrpblvQ6zlYPu5hUrzuCOzGCxi015paB2379Tx-5b8JZDWAOxPUwm19poGXLKx5bNZt0ZcfZXNBhaM-uY0GHvPPkNPikBdoTOeuxCTtj527pxY7g0aHWAkAdIDxLoQs9auMOzNSevzWcbynl_0O7sT1zdAf9oeJJvWRaFEnaEUHZnvXQ9hyL79GbVYz7-Lqh1Og8FkGCeTfnAug34VfJabnL9hr1xXOq5d8c1R3CfHF0X01pS9lLfCr0XwopobDS05YbpKyWe-4G0KdiwUgSQjla1SstKvgfSdjX-2qvhLydYz2y3k1AD6IhWduZhcdePzb9HixF3Q4nFvmb-gQ";
    const PS256: &str = "eyJhbGciOiJQUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6InIxIn0.eyJpc3MiOiJodHRwczovL2xvZ2luLmV4YW1wbGUuY29tLyIsImF1ZCI6WyJkZXNrIiwib3RoZXIiXSwic3ViIjoiYXV0aDB8MSIsImV4cCI6NDEwMjQ0NDgwMCwic2NvcGUiOiJyZWFkIHdyaXRlIiwiaHR0cHM6Ly9leGFtcGxlLmNvbS9ncm91cHMiOlsib3BzIiwiZGV2Il0sInJlYWxtX2FjY2VzcyI6eyJyb2xlcyI6WyJhZG1pbiJdfX0.S09kZjePjF-zWwCnBBZ-oJYI54TMc7NtdHbkD6SMOaSCn7eWUJij8Zghml6JPv0oC1CjinkVwJfC_QEsaz4KEPhs9j7R_ijDdRgEpF5NRRP5wrUKfEiAkG8DD3smcXsK065GQeNhZ4xOVGXRyt944DoXhoGMM3av1W-fhex0IHNDUtBTRN-E3Ge5bxwFSJu4b5213HWgb7EwYcPFJUDNBrvQNns8osIAvd49BcV4uUEaX0XEmkZsFGwTaigHFwzYGVjtHgphDc47ch8ErU8BK5DckPxWXrxEZqf7N40cTdpMhCnlaZbkTtZgTQUlmKo0JwCStFrhISR2pBmgFTTOpA";
    let der = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let ed = Ed25519KeyPair::from_pkcs8(der.as_ref()).unwrap();
    // As its place writes its name: with a stroke at the end.
    let issuer = "https://login.example.com";
    let keys = json!({"keys": [
        {"kty": "RSA", "kid": "r1", "n": N, "e": "AQAB"},
        {"kty": "OKP", "crv": "Ed25519", "kid": "e1", "x": B64.encode(ed.public_key().as_ref())},
    ]});
    let get = move |url: &str| -> signed::Answer {
        Ok(match url {
            "https://login.example.com/.well-known/openid-configuration" => (
                200,
                json!({"issuer": "https://login.example.com/", "jwks_uri": "https://login.example.com/k"})
                    .to_string(),
            ),
            _ => (200, keys.to_string()),
        })
    };
    for token in [RS256, PS256] {
        let who = signed::person(issuer, "desk", token, &get).unwrap();
        assert_eq!(who.subject, "auth0|1");
        assert_eq!(who.issuer, "https://login.example.com/");
        // A name as it is, and one of parts.
        let says = |name: &str| signed::claim(&who.claims, name).clone();
        assert_eq!(says("https://example.com/groups"), json!(["ops", "dev"]));
        assert_eq!(says("realm_access.roles"), json!(["admin"]));
        assert_eq!(says("realm_access.none.at_all"), Value::Null);
        assert_eq!(
            signed::given(&says("scope"), true),
            json!(["read", "write"])
        );
        assert_eq!(signed::given(&says("scope"), false), json!("read write"));
        // Another way of signing than the one it says.
        let (text, sig) = token.rsplit_once('.').unwrap();
        let other = match token == RS256 {
            true => PS256,
            false => RS256,
        };
        let (_, theirs) = other.rsplit_once('.').unwrap();
        assert_ne!(sig, theirs);
        assert!(signed::person(issuer, "desk", &format!("{text}.{theirs}"), &get).is_err());
    }
    let claims = json!({"iss": "https://login.example.com/", "client_id": "desk", "sub": "u", "exp": now() + 60});
    let text = format!(
        "{}.{}",
        B64.encode(json!({"alg": "EdDSA", "kid": "e1"}).to_string()),
        B64.encode(claims.to_string())
    );
    let token = format!("{text}.{}", B64.encode(ed.sign(text.as_bytes()).as_ref()));
    // Where a token names nobody it is for, the client it was given to is.
    signed::person(issuer, "desk", &token, &get).unwrap();
    assert!(signed::person(issuer, "shop", &token, &get).is_err());
}

#[test]
fn a_person_is_known_and_their_runs_are_theirs() {
    let at = place();
    let key = Key::new("k1");
    at.keys.lock().unwrap().push(key.published());
    let s = serve("known", &at.url, &[]);
    let token = |sub: &str| {
        key.signs(
            &json!({"iss": at.url, "aud": "desk", "sub": sub, "email": format!("{sub}@example.com"),
            "realm": {"groups": ["ops"]}, "exp": now() + 600, "jti": format!("{}", rand())}),
        )
    };
    let (ada, bob) = (token("ada"), token("bob"));
    let desk = format!("{}/desk", s.url);

    // With nothing, with what is not a token, and with the server's own.
    let (code, v, how) = call("POST", &desk, "", Some(json!({"inputs": {"note": "n"}})));
    assert_eq!(code, 401, "{v}");
    assert!(
        how.contains(&format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/desk\"",
            s.url
        )) && !how.contains("error="),
        "{how}"
    );
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains(&format!("signed in at {}", at.url)),
        "{v}"
    );
    let (code, v, how) = call(
        "POST",
        &desk,
        "the-owner",
        Some(json!({"inputs": {"note": "n"}})),
    );
    assert_eq!(code, 401, "{v}");
    assert!(how.contains("error=\"invalid_token\""), "{how}");
    // Where to sign in is for anyone to read.
    let (code, v, _) = call(
        "GET",
        &format!("{}/.well-known/oauth-protected-resource/desk", s.url),
        "",
        None,
    );
    assert_eq!(
        (code, &v["authorization_servers"]),
        (200, &json!([at.url])),
        "{v}"
    );
    assert_eq!(v["resource"], json!(desk));

    // Who asks is known, and no input of theirs.
    let (code, v) = ask(
        "POST",
        &format!("{desk}?wait=5"),
        &ada,
        Some(json!({"inputs": {"note": "n"}})),
    );
    assert_eq!(code, 201, "{v}");
    assert_eq!(
        v["result"],
        json!({"person": "ada", "email": "ada@example.com", "groups": ["ops"], "note": "n"})
    );
    let mine = v["id"].as_str().unwrap().to_string();
    let (code, v) = ask(
        "POST",
        &desk,
        &ada,
        Some(json!({"inputs": {"note": "n", "person": "bob"}})),
    );
    assert_eq!(code, 400);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("not a caller's to give"),
        "{v}"
    );
    let (_, card) = ask("GET", &desk, &ada, None);
    assert_eq!(
        card["input"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["note"]
    );
    assert_eq!(
        card["sign_in"],
        json!({"issuer": at.url, "audience": "desk"})
    );
    let (_, api) = ask("GET", &format!("{desk}/openapi.json"), &ada, None);
    assert_eq!(
        api["components"]["securitySchemes"]["token"]["openIdConnectUrl"],
        json!(format!("{}/.well-known/openid-configuration", at.url))
    );

    // The run is Ada's: with another token of hers too, and no run to Bob.
    let run = format!("{desk}/runs/{mine}");
    assert_eq!(ask("GET", &run, &token("ada"), None).0, 200);
    assert_eq!(ask("GET", &run, &bob, None).0, 404);
    assert_eq!(ask("GET", &format!("{run}/events"), &bob, None).0, 404);
    assert_eq!(ask("DELETE", &run, &bob, None).0, 404);
    let (_, v) = ask(
        "POST",
        &format!("{desk}?wait=5"),
        &ada,
        Some(json!({"inputs": {"note": "ask"}})),
    );
    assert_eq!(v["state"], "waiting", "{v}");
    let waits = format!("{desk}/runs/{}", v["id"].as_str().unwrap());
    let yes = json!({"ask": v["asks"][0]["ask"], "answer": "approve"});
    assert_eq!(
        ask("POST", &format!("{waits}/answers"), &bob, Some(yes.clone())).0,
        404
    );
    assert_eq!(
        ask("POST", &format!("{waits}/answers"), &ada, Some(yes)).0,
        200
    );
    let (_, v) = ask("GET", &format!("{waits}?wait=5"), &ada, None);
    assert_eq!(v["state"], "done", "{v}");
    // On record: who began it, and who answered.
    let journal = std::fs::read_to_string(
        s.dir
            .join(format!("runs/{}.jsonl", v["id"].as_str().unwrap())),
    )
    .unwrap();
    let of = |kind: &str| -> Value {
        journal
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|e| e["kind"] == kind)
            .unwrap()
    };
    assert_eq!(of("run.started")["data"]["who"], "ada");
    assert_eq!(of("ask.answered")["data"]["who"], "ada");

    // One key of theirs, whatever token they come with; another's is another.
    let once = |token: &str| {
        let r = ureq::post(&desk)
            .set("authorization", &format!("Bearer {token}"))
            .set("idempotency-key", "k")
            .send_string(&json!({"inputs": {"note": "once"}}).to_string())
            .unwrap();
        r.into_json::<Value>().unwrap()["id"].clone()
    };
    let first = once(&ada);
    assert_eq!(first, once(&token("ada")));
    assert_ne!(first, once(&bob));

    // A route knows them too.
    let (code, v) = ask("GET", &format!("{}/me/7?person=eve", s.url), &bob, None);
    assert_eq!((code, v), (200, json!("bob 7")));
    let (code, v, how) = call("GET", &format!("{}/me/7", s.url), "", None);
    assert_eq!(code, 401, "{v}");
    assert!(how.contains("oauth-protected-resource/me/"), "{how}");

    // One that lacks what the workflow needs.
    let bare = key.signs(
        &json!({"iss": at.url, "aud": "desk", "sub": "x", "email": ["a"], "exp": now() + 600}),
    );
    let (code, v) = ask("POST", &desk, &bare, Some(json!({"inputs": {"note": "n"}})));
    assert_eq!(code, 403, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("the `email` of your sign-in is not Text"),
        "{v}"
    );
}

fn rand() -> u64 {
    let mut b = [0u8; 8];
    ring::rand::SecureRandom::fill(&SystemRandom::new(), &mut b).unwrap();
    u64::from_le_bytes(b)
}

#[test]
fn an_assistant_finds_where_its_person_signs_in() {
    let at = place();
    let key = Key::new("k1");
    at.keys.lock().unwrap().push(key.published());
    let s = serve("tools", &at.url, &[]);
    let mcp = format!("{}/mcp", s.url);
    let token = |sub: &str| {
        key.signs(&json!({"iss": at.url, "aud": "desk", "sub": sub, "exp": now() + 600}))
    };
    let (ada, bob) = (token("ada"), token("bob"));
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}});
    let (code, v, how) = call("POST", &mcp, "", Some(hello.clone()));
    assert_eq!(code, 401, "{v}");
    let card = how.split('"').nth(1).unwrap();
    assert_eq!(
        card,
        format!("{}/.well-known/oauth-protected-resource/mcp", s.url)
    );
    let (_, v, _) = call("GET", card, "", None);
    assert_eq!(
        v,
        json!({"resource": mcp, "authorization_servers": [at.url], "bearer_methods_supported": ["header"]})
    );
    let (_, bare, _) = call(
        "GET",
        &format!("{}/.well-known/oauth-protected-resource", s.url),
        "",
        None,
    );
    assert_eq!(bare, v);
    assert_eq!(call("POST", &mcp, &ada, Some(hello)).0, 200);

    let does = |token: &str, method: &str, params: Value| {
        let (code, v, _) = call(
            "POST",
            &mcp,
            token,
            Some(json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params})),
        );
        assert_eq!(code, 200, "{v}");
        v["result"].clone()
    };
    let all = does(&ada, "tools/list", json!({}));
    assert_eq!(all["tools"][0]["name"], "desk");
    assert_eq!(all["tools"][0]["inputSchema"]["required"], json!(["note"]));
    let v = does(
        &ada,
        "tools/call",
        json!({"name": "desk", "arguments": {"note": "n"}}),
    );
    let done = &v["structuredContent"];
    assert_eq!(done["result"]["person"], "ada", "{v}");
    let look = |token: &str| {
        does(
            token,
            "tools/call",
            json!({"name": "run_look", "arguments": {"id": done["id"]}}),
        )
    };
    assert_eq!(look(&ada)["structuredContent"]["state"], "done");
    assert_eq!(look(&bob)["isError"], true);
    let theirs = |token: &str| {
        does(token, "resources/list", json!({}))["resources"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!((theirs(&ada), theirs(&bob)), (1, 0));

    // The card of the agent it is to others says the same.
    let (_, card, _) = call(
        "GET",
        &format!("{}/desk/.well-known/agent-card.json", s.url),
        "",
        None,
    );
    assert_eq!(
        card["securitySchemes"]["token"]["openIdConnectUrl"],
        json!(format!("{}/.well-known/openid-configuration", at.url))
    );
    assert!(
        !card["skills"][0]["description"]
            .as_str()
            .unwrap()
            .contains("person"),
        "{card}"
    );
}

#[test]
fn keys_change_and_a_place_that_is_down_is_no_ones_fault() {
    let at = place();
    let (old, new) = (Key::new("old"), Key::new("new"));
    at.keys.lock().unwrap().push(old.published());
    let s = serve("keys", &at.url, &[]);
    let claims = json!({"iss": at.url, "aud": "desk", "sub": "ada", "exp": now() + 600});
    let me = format!("{}/me/1", s.url);
    assert_eq!(ask("GET", &me, &old.signs(&claims), None).0, 200);
    let asked = at.asked.lock().unwrap().len();
    // Tokens that name a key nobody has do not have it asked each time.
    at.keys.lock().unwrap().push(new.published());
    for _ in 0..5 {
        assert_eq!(ask("GET", &me, &Key::new("x").signs(&claims), None).0, 401);
    }
    assert!(at.asked.lock().unwrap().len() <= asked + 2);

    // One that is down when it is first asked: nobody can be let in, and
    // they are told to come back.
    let away = place();
    *away.down.lock().unwrap() = true;
    let s = serve("away", &away.url, &[]);
    let claims = json!({"iss": away.url, "aud": "desk", "sub": "ada", "exp": now() + 600});
    let (code, v) = ask("GET", &format!("{}/me/1", s.url), &old.signs(&claims), None);
    assert_eq!(code, 503, "{v}");
    assert!(v.as_str().unwrap().contains("does not answer"), "{v}");
    // Said by the server on its own as it starts, which may be after a caller
    // was answered.
    let began = std::time::Instant::now();
    loop {
        let said = std::fs::read_to_string(s.dir.join("err.txt")).unwrap();
        if said.contains("where callers sign in, cannot be read") {
            break;
        }
        assert!(began.elapsed().as_secs() < 20, "{said}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_tenants_address_takes_its_own_people() {
    let at = place();
    let key = Key::new("k1");
    at.keys.lock().unwrap().push(key.published());
    let s = serve("tenants", &at.url, &["--tenants", "yes"]);
    let of = |org: Value| {
        key.signs(
            &json!({"iss": at.url, "aud": "desk", "sub": "ada", "org": org, "exp": now() + 600}),
        )
    };
    let go = |at: &str, token: &str| {
        ask(
            "POST",
            &format!("{}{at}?wait=5", s.url),
            token,
            Some(json!({})),
        )
    };
    let (code, v) = go("/tenants/acme/ours", &of(json!("acme")));
    assert_eq!((code, &v["result"]), (201, &json!("ours ada")), "{v}");
    assert_eq!(
        go("/tenants/acme/ours", &of(json!(["other", "acme"]))).0,
        201
    );
    let (code, v) = go("/tenants/acme/ours", &of(json!("other")));
    assert_eq!(code, 401);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("not the tenant of this address"),
        "{v}"
    );
    assert_eq!(go("/tenants/acme/ours", &of(Value::Null)).0, 401);
    assert_eq!(go("/ours", &of(json!("acme"))).0, 401);
    assert_eq!(go("/ours", &of(Value::Null)).0, 201);
    // One that does not say which claim it is takes nobody there.
    let (code, v) = go("/tenants/acme/desk", &of(json!("acme")));
    assert_eq!(code, 401);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("which claim names a person's tenant"),
        "{v}"
    );
}

#[test]
fn a_socket_goes_on_as_long_as_the_sign_in_does() {
    let at = place();
    let key = Key::new("k1");
    at.keys.lock().unwrap().push(key.published());
    let s = serve("socket", &at.url, &[]);
    let addr = s.url.trim_start_matches("http://").to_string();
    let mut line = TcpStream::connect(&addr).unwrap();
    line.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(line, "GET /desk/socket HTTP/1.1\r\nhost: {addr}\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\nsec-websocket-version: 13\r\n\r\n").unwrap();
    let mut r = BufReader::new(line.try_clone().unwrap());
    loop {
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        if l.trim().is_empty() {
            break;
        }
    }
    let mut say = |v: Value| {
        let text = v.to_string();
        let mut f = vec![0x81u8];
        match text.len() {
            n if n < 126 => f.push(0x80 | n as u8),
            n => {
                f.push(0x80 | 126);
                f.extend((n as u16).to_be_bytes());
            }
        }
        f.extend([0, 0, 0, 0]);
        f.extend(text.as_bytes());
        line.write_all(&f).unwrap();
    };
    let mut hear = || -> Value {
        let mut h = [0u8; 2];
        r.read_exact(&mut h).unwrap();
        let n = match h[1] {
            126 => {
                let mut b = [0u8; 2];
                r.read_exact(&mut b).unwrap();
                u16::from_be_bytes(b) as usize
            }
            n => n as usize,
        };
        let mut b = vec![0; n];
        r.read_exact(&mut b).unwrap();
        serde_json::from_slice(&b).unwrap()
    };
    let until = |t: u64| key.signs(&json!({"iss": at.url, "aud": "desk", "sub": "ada", "exp": t}));
    say(json!({"type": "start", "inputs": {"note": "n"}}));
    assert!(hear()["message"].as_str().unwrap().contains("first send"));
    // Good for two seconds more, with the minute that clocks may differ by.
    say(json!({"type": "auth", "token": until(now() - 58)}));
    assert_eq!(hear()["type"], "ready");
    say(json!({"type": "start", "inputs": {"note": "n"}}));
    assert_eq!(hear()["type"], "started");
    while hear()["type"] != "done" {}
    std::thread::sleep(Duration::from_millis(3200));
    say(json!({"type": "start", "inputs": {"note": "n"}}));
    assert!(hear()["message"]
        .as_str()
        .unwrap()
        .contains("no longer good"));
    say(json!({"type": "auth", "token": until(now() + 60)}));
    assert_eq!(hear()["type"], "ready");
    say(json!({"type": "start", "inputs": {"note": "n"}}));
    assert_eq!(hear()["type"], "started");
}

#[test]
fn what_the_compiler_refuses_of_a_sign_in() {
    let with = |door: &str| {
        format!(
            r#"use roles {{ owner, customer }}
type Thing {{ a: Int }}
workflow desk(note: Text, person: Text, thing: Thing = Thing {{ a: 1 }}) -> Text {{
  {door}
  access {{ decide: [owner] }}
  let out = "{{person}} {{note}} {{thing.a}}"
  ensure out.exists
  return out
}}
"#
        )
    };
    let refused = |door: &str, why: &str| match leash::Program::parse(&with(door)) {
        Ok(_) => panic!("accepted, but should be refused for: {why}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    };
    let expose = |more: &str| {
        format!(
            r#"expose "/desk" as customer {{ signed_in: "https://a.example.com" for "desk"  {more} }}"#
        )
    };
    for good in [
        expose(r#"claims: { person: "sub" }"#),
        r#"expose "/desk" as customer { signed_in: LOGIN_URL for DESK_ID tenant "org_id" }"#.into(),
        r#"route post "/desk" as customer { signed_in: LOGIN_URL for "desk"  claims: { person: "sub" } }"#.into(),
    ] {
        leash::Program::parse(&with(&good)).unwrap_or_else(|e| panic!("{good}: {}", e.join("\n")));
    }
    refused(&expose("open: yes"), "it has `signed_in` and `open: yes`");
    refused(
        &expose("key: DESK_KEY"),
        "it has `signed_in` and `key: DESK_KEY`",
    );
    refused(
        &expose(r#"claims: { persn: "sub" }"#),
        "did you mean `person`?",
    );
    refused(
        &expose(r#"claims: { person: "sub"  person: "email" }"#),
        "is there twice",
    );
    refused(
        &expose(r#"claims: { thing: "sub" }"#),
        "is Thing: what a sign-in says of someone",
    );
    refused(&expose(r#"claims: { person: " " }"#), "names no claim");
    refused(&expose(r#"claims: { person: sub }"#), "its name in quotes");
    refused(
        r#"expose "/desk" as customer { claims: { person: "sub" } }"#,
        "say where that is, `signed_in:",
    );
    refused(
        r#"expose "/desk" as customer { signed_in: "https://a.example.com" }"#,
        "for whom the token is",
    );
    refused(
        r#"expose "/desk" as customer { signed_in: "https://a.example.com" for "" }"#,
        "and is not empty",
    );
    refused(
        r#"expose "/desk" as customer { signed_in: "http://a.example.com" for "desk" }"#,
        "is not one",
    );
    refused(
        r#"expose "/desk" as customer { signed_in: "a.example.com" for "desk" }"#,
        "is not one",
    );
    refused(
        r#"expose "/desk" as customer { }"#,
        "`signed_in: \"https://login.example.com\" for \"desk\"`",
    );
    refused(
        r#"route get "/desk/{person}" as customer { signed_in: LOGIN_URL for "desk"  claims: { person: "sub" } }"#,
        "from the request too",
    );
    refused(
        r#"route post "/desk" as customer { signed_in: LOGIN_URL for "desk"  claims: { person: "sub" }  body: person }"#,
        "from the request too",
    );
}

#[test]
fn a_test_gives_who_asks_like_any_input() {
    for r in leash::Program::parse(PROGRAM).unwrap().test() {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
}
