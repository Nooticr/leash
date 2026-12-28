//! Keys and tokens a run is given: the type `Secret`, `key: per run` and
//! `connect shop with token` (`src/secrets.rs`). What they are is kept apart
//! from the record of the run, said nowhere, and forgotten with it.

mod support_port;

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use leash::Program;
use ring::rand::SystemRandom;
use ring::signature::{self as rs, EcdsaKeyPair, KeyPair as _};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HEAD: &str = r#"use roles { owner, clerk, client }
type Item { id: Int  name: Text }
type Login { token: Secret  user: Text }
api shop {
  url: "https://shop.example.com"
  key: per run
  tool item(id: Int) -> Item get "/items/{id}" "One item."
}
api door {
  url: "https://door.example.com"
  tool login(user: Text, password: Secret) -> Login post "/login" "Signs in."
}
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
"#;

fn parsed(more: &str, body: &str) -> Result<Program, Vec<String>> {
    Program::parse(&format!(
        "{HEAD}{more}workflow main(token: Secret, id: Int = 1) -> Text {{\n  access {{ run: [owner] }}\n{body}\n}}\n"
    ))
}

fn accepted(more: &str, body: &str) -> Program {
    parsed(more, body).unwrap_or_else(|e| panic!("refused:\n{}\n{body}", e.join("\n")))
}

fn refused(more: &str, body: &str, why: &str) {
    match parsed(more, body) {
        Ok(_) => panic!("accepted, but should be refused for `{why}`:\n{more}{body}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

/// A run may give a secret on, and nothing else.
#[test]
fn a_secret_is_only_given_on() {
    let nowhere = "a `Secret` is written in no text";
    refused("", r#"  return "it is {token}""#, nowhere);
    refused(
        "",
        "  say \"{[token]}\"\n  return \"x\"",
        "a List<Secret> holds a `Secret`",
    );
    refused("", "  fail \"no: {token}\"", nowhere);
    for body in [
        "  return token",
        "  return Login { token: token, user: \"a\" }.to_json",
        "  let t = { k: token }\n  return t.to_json",
        "  return \"{token.len}\"",
        "  let j: Json = Login { token: token, user: \"a\" }\n  return \"x\"",
        "  let t: Secret = \"abc\"\n  connect shop with t\n  return \"x\"",
        "  if token == \"abc\" { say \"yes\" }\n  return \"x\"",
        "  return match token { \"a\" => \"x\"  _ => \"y\" }",
        "  ask clerk -> t: Secret { label: \"The key?\" }\n  return \"x\"",
        "  ask clerk -> ok: Bool { label: \"Good?\"  show: Login { token: token, user: \"a\" } }\n  return \"x\"",
        "  task t -> r: Text { by: writer  goal: \"Look.\"  reads: [token]  ensure r != \"\" else \"x\" }\n  return r",
        "  task t -> r: Login { by: writer  goal: \"Look.\"  ensure r.user != \"\" else \"x\" }\n  return \"x\"",
        "  notes { k: Secret? = none }\n  return \"x\"",
    ] {
        refused("", body, "ecret");
    }
    refused("signal key: Secret\n", "  return \"x\"", "ecret");
    refused(
        "type Key = Secret { require it != none else \"x\" }\n",
        "  return \"x\"",
        "ecret",
    );
    accepted("", "  if token == token { say \"same\" }\n  return \"x\"");
}

/// What is asked with a key of the run says before it which.
#[test]
fn a_set_with_a_key_of_the_run_is_connected_first() {
    let first = "is asked with a key that the run is given (`per run`)";
    let call = "  call item(id: id) -> i: Item\n  return i.name";
    refused("", call, first);
    refused(
        "",
        &format!("  if id > 0 {{ connect shop with token }}\n{call}"),
        first,
    );
    refused(
        "",
        "  task t -> r: Text { by: writer  goal: \"Look.\"  tools: [item]  ensure r != \"\" else \"x\" }\n  return r",
        first,
    );
    refused(
        "",
        &format!("  connect shop for \"ana\" \"x\" timeout 1d\n{call}"),
        "with",
    );
    refused("", "  connect door with token\n  return \"x\"", "door");
    refused("", "  connect shopp with token\n  return \"x\"", "shop");
    accepted("", &format!("  connect shop with token\n{call}"));
    accepted(
        "",
        "  connect shop with token\n  parallel { call item(id: 1) -> a: Item } and { call item(id: 2) -> b: Item }\n  return \"{a.name}{b.name}\"",
    );
    // An agent never says a secret: the program does, or the tool is not its.
    let signs_in = |tool: &str| {
        format!("  task t -> r: Text {{ by: writer  goal: \"Sign in.\"  tools: [{tool}]  ensure r != \"\" else \"x\" }}\n  return r")
    };
    refused("", &signs_in("login"), "password");
    accepted("", &signs_in("login(password: token)"));
}

/// Where `per run` stands, and where it does not.
#[test]
fn where_a_key_of_the_run_stands() {
    let nothing = "  return \"x\"";
    for (set, why) in [
        ("agent other { provider: anthropic  model: \"claude-haiku-5-5\"  key: per run }\n", "`per run` is for the key of an `api`"),
        ("api a { url: \"https://a.example.com\"  key: per run per tenant  tool t() -> Item get \"/\" \"One.\" }\n", "that run's alone"),
        ("tools a { url: \"https://mcp.example.com\"  key: per run  use: all }\n", "per run"),
        ("tools a { command: \"npx\"  use: [t]  tool t(k: Secret) -> Text \"One.\" }\n", "ecret"),
        ("api a { url: \"https://a.example.com\"  oauth { issuer: \"https://b.example.com\"  client: A_ID  account: per person  subject: per run }  tool t() -> Item get \"/\" \"One.\" }\n", "in one name"),
    ] {
        refused(set, nothing, why);
    }
    for set in [
        "api a { url: \"https://a.example.com\"  basic { user: per run  password: per run }  tool t() -> Item get \"/\" \"One.\" }\n",
        "api a { url: \"https://a.example.com\"  digest { user: A_USER  password: per run }  tool t() -> Item get \"/\" \"One.\" }\n",
        "api a { url: \"https://a.example.com\"  oauth { issuer: \"https://b.example.com\"  client: A_ID  secret: A_SECRET  subject: per run }  tool t() -> Item get \"/\" \"One.\" }\n",
        "api a { url: \"https://a.example.com\"  tool t(k: Secret, h: Secret as header \"X-Key\") -> Item get \"/bot{k}/x\" \"One.\" }\n",
    ] {
        accepted(set, nothing);
    }
}

/// A door gives the token itself to an input that is a `Secret`.
#[test]
fn a_door_gives_the_token_itself() {
    let door = |input: &str, claims: &str, more: &str| {
        Program::parse(&format!(
            "{HEAD}workflow w({input}) -> Text {{\n  expose \"/w\" as client {{ signed_in: \"https://login.example.com\" for \"desk\"  claims: {{ {claims} }}  limit: 9 per hour  {more} }}\n  return \"x\"\n}}\n"
        ))
    };
    let no = |input: &str, claims: &str, more: &str, why: &str| {
        let errs = door(input, claims, more).err().expect("it is accepted");
        assert!(errs.iter().any(|e| e.contains(why)), "{why}: {errs:?}");
    };
    door("t: Secret", "t: bearer", "").unwrap();
    door("t: Secret?", "t: bearer", "page: yes").unwrap();
    no("t: Text", "t: bearer", "", "`t: Secret`");
    no("t: Secret", "t: \"sub\"", "", "`claims: { t: bearer }`");
    no("t: Secret", "t: bearer", "page: yes", "`t: Secret?`");
    no(
        "t: Secret",
        "t: sub",
        "",
        "`t: bearer` for the token itself",
    );
}

/// A test writes a secret as a text, and holds calls to it.
#[test]
fn a_test_gives_a_secret_as_a_text() {
    let p = accepted(
        "",
        r#"  call login(user: "ana", password: token) -> l: Login
  connect shop with l.token
  call item(id: id) -> i: Item
  return i.name
}
test "signs in, and asks with what it was given" {
  tool login returns { token: "t-1", user: "ana" }
  tool item returns { id: 1, name: "a cup" }
  run main(token: "pw") as owner
  expect result == "a cup"
  expect called login 1 times"#,
    );
    let all = p.test();
    assert_eq!(all.len(), 1);
    for r in all {
        assert_eq!(r.failures.join("\n"), "", "{}", r.name);
    }
}

// ---- for real: a place to sign in at, which is a shop too ----

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap().as_secs()
}

struct Place {
    url: String,
    pair: EcdsaKeyPair,
    /// Each request: its first line, who it says it is, its body.
    asked: Arc<Mutex<Vec<[String; 3]>>>,
}

type Form = HashMap<String, String>;

impl Place {
    fn new() -> Place {
        let (alg, rng) = (&rs::ECDSA_P256_SHA256_FIXED_SIGNING, SystemRandom::new());
        let der = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(alg, der.as_ref(), &rng).unwrap();
        let point = pair.public_key().as_ref().to_vec();
        let key = json!({"kty": "EC", "crv": "P-256", "use": "sig", "kid": "k",
            "x": B64.encode(&point[1..33]), "y": B64.encode(&point[33..])});
        let on = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", on.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<[String; 3]>>> = Default::default();
        let its = (url.clone(), asked.clone());
        std::thread::spawn(move || {
            for s in on.incoming().flatten() {
                let _ = answers(&its.0, &key, &its.1, s);
            }
        });
        Place { url, pair, asked }
    }

    /// The token of somebody who signed in, for `desk`.
    fn token(&self, who: &str) -> String {
        let head = json!({"alg": "ES256", "kid": "k", "typ": "JWT"});
        let claims = json!({"iss": self.url, "aud": "desk", "sub": who, "exp": now() + 3600});
        let text = format!(
            "{}.{}",
            B64.encode(head.to_string()),
            B64.encode(claims.to_string())
        );
        let sig = self.pair.sign(&SystemRandom::new(), text.as_bytes());
        format!("{text}.{}", B64.encode(sig.unwrap().as_ref()))
    }

    fn asked(&self) -> MutexGuard<'_, Vec<[String; 3]>> {
        self.asked.lock().unwrap()
    }
}

/// Who a token of ours is of: read, not held to its signature.
fn whose(token: &str) -> Option<String> {
    let said = B64.decode(token.split('.').nth(1)?).ok()?;
    let said: Value = serde_json::from_slice(&said).ok()?;
    said["sub"].as_str().map(str::to_string)
}

fn answers(
    url: &str,
    key: &Value,
    asked: &Mutex<Vec<[String; 3]>>,
    s: TcpStream,
) -> std::io::Result<()> {
    let mut r = BufReader::new(s);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let (mut long, mut auth) = (0, String::new());
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? < 3 {
            break;
        }
        let (k, v) = line.split_once(':').unwrap_or(("", ""));
        match k.to_ascii_lowercase().as_str() {
            "content-length" => long = v.trim().parse().unwrap_or(0),
            "authorization" => auth = v.trim().to_string(),
            _ => {}
        }
    }
    let mut body = vec![0; long];
    r.read_exact(&mut body)?;
    let body = String::from_utf8_lossy(&body).into_owned();
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    asked
        .lock()
        .unwrap()
        .push([path.clone(), auth.clone(), body.clone()]);
    let bearer = auth.strip_prefix("Bearer ").unwrap_or("");
    let (status, said) = match path.as_str() {
        "/.well-known/openid-configuration" => (
            200,
            json!({"issuer": url, "jwks_uri": format!("{url}/keys"), "token_endpoint": format!("{url}/token")}),
        ),
        "/keys" => (200, json!({"keys": [key]})),
        "/token" => {
            let all = url::form_urlencoded::parse(body.as_bytes());
            let f: Form = all.into_owned().collect();
            let theirs = f.get("subject_token").or(f.get("assertion"));
            match theirs.and_then(|t| whose(t)) {
                Some(who) => (
                    200,
                    json!({"access_token": format!("for-the-shop-{who}"), "token_type": "Bearer", "expires_in": 3600,
                        "issued_token_type": "urn:ietf:params:oauth:token-type:access_token"}),
                ),
                None => (
                    400,
                    json!({"error": "invalid_grant", "error_description": body}),
                ),
            }
        }
        p if p.starts_with("/items/") => match bearer {
            // It says back what it does not know, as some do.
            t if !t.starts_with("for-the-shop-") && !t.starts_with("key-of-") => {
                (401, json!({"error": format!("who is {t}?")}))
            }
            t => (
                200,
                json!({"id": 1, "name": format!("a cup for {}", t.rsplit('-').next().unwrap())}),
            ),
        },
        "/login" => {
            let v: Value = serde_json::from_str(&body).unwrap();
            let user = v["user"].as_str().unwrap();
            let good = v["password"] == format!("password-of-{user}");
            match good {
                true => (
                    200,
                    json!({"token": format!("key-of-{user}"), "user": user}),
                ),
                false => (403, json!({"error": format!("wrong: {}", v["password"])})),
            }
        }
        _ => (404, json!({"error": "nothing there"})),
    };
    let said = said.to_string();
    write!(
        r.get_mut(),
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
        said.len()
    )
}

const PROGRAM: &str = r#"use roles { owner, client }
signal go_on: Text
type Item { id: Int  name: Text }
type Login { token: Secret  user: Text }
api swap {
  url: SHOP_URL
  oauth { issuer: "PLACE"  client: SHOP_ID  secret: SHOP_SECRET  subject: per run  audience: "shop" }
  tool swapped(id: Int) -> Item get "/items/{id}" "One item."
}
api behalf {
  url: SHOP_URL
  oauth { issuer: "PLACE"  client: SHOP_ID  secret: SHOP_SECRET  grant: assertion  assertion: per run }
  tool behalfed(id: Int) -> Item get "/items/{id}" "One item."
}
api shop {
  url: SHOP_URL
  key: per run
  tool item(id: Int) -> Item get "/items/{id}" "One item."
}
api door {
  url: SHOP_URL
  tool login(user: Text, password: Secret) -> Login post "/login" "Signs in."
  tool there(k: Secret, id: Int) -> Item get "/there/{k}/{id}" "One item."
}
workflow asks(token: Secret, person: Text) -> Text {
  expose "/asks" as client {
    signed_in: "PLACE" for "desk"  claims: { token: bearer  person: "sub" }  wait: 10s  mcp: yes
  }
  connect swap with token
  call swapped(id: 1) -> a: Item
  connect behalf with token
  call behalfed(id: 1) -> b: Item
  return "{person}: {a.name}, {b.name}"
}
workflow waits(token: Secret, who: Text) -> Text {
  access { run: [owner] }
  connect shop with token
  call item(id: 1) -> a: Item
  wait for signal go_on where word == who timeout 1d -> word
  call item(id: 2) -> b: Item
  return "{a.name}, {word}, {b.name}"
}
workflow whole(user: Text, password: Secret) -> Text {
  access { run: [owner] }
  call login(user: user, password: password) -> l: Login
  run part(token: l.token) -> said
  return said
}
workflow part(token: Secret) -> Text {
  access { run: [owner] }
  connect shop with token
  call item(id: 1) -> a: Item
  return a.name
}
workflow path(token: Secret) -> Text {
  access { run: [owner] }
  call there(k: token, id: 1) -> a: Item
  return a.name
}
"#;

fn written(name: &str, place: &Place) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-secrets-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), PROGRAM.replace("PLACE", &place.url)).unwrap();
    dir
}

fn command(dir: &Path, place: &Place, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(args)
        .current_dir(dir)
        .env("SHOP_URL", &place.url)
        .env("SHOP_ID", "the-desk")
        .env("SHOP_SECRET", "the-desks-own")
        .env("LEASH_TOKEN", "the-owner")
        .env("LEASH_SWEEP_SECS", "1")
        .env_remove("LEASH_ACCOUNTS_KEY");
    c
}

struct Served {
    child: Child,
    url: String,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(dir: &Path, place: &Place) -> Served {
    let port = support_port::free_port().to_string();
    let file = |n: &str| {
        let mut f = std::fs::OpenOptions::new();
        Stdio::from(f.create(true).append(true).open(dir.join(n)).unwrap())
    };
    let child = command(
        dir,
        place,
        &["serve", ".", "--port", &port, "--runs", "runs"],
    )
    .stdout(file("out.txt"))
    .stderr(file("err.txt"))
    .spawn()
    .unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let s = Served { child, url };
    for _ in 0..500 {
        if TcpStream::connect(s.url.trim_start_matches("http://")).is_ok() {
            return s;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("it did not start");
}

impl Served {
    fn asks(&self, method: &str, path: &str, key: &str, body: Option<Value>) -> (u16, Value) {
        let r = ureq::request(method, &format!("{}{path}", self.url))
            .timeout(Duration::from_secs(20))
            .set(
                "accept",
                ["application/json", "application/json, text/event-stream"]
                    [usize::from(path.ends_with("/mcp"))],
            )
            .set("authorization", &format!("Bearer {key}"));
        let r = match body {
            Some(b) => r
                .set("content-type", "application/json")
                .send_string(&b.to_string()),
            None => r.call(),
        };
        let (Ok(r) | Err(ureq::Error::Status(_, r))) = r else {
            panic!("{path}: {r:?}")
        };
        let status = r.status();
        let text = r.into_string().unwrap();
        (status, serde_json::from_str(&text).unwrap_or(json!(text)))
    }

    fn begins(&self, workflow: &str, inputs: Value) -> String {
        let body = json!({"workflow": workflow, "as": "owner", "inputs": inputs});
        let (status, v) = self.asks("POST", "/runs", "the-owner", Some(body));
        assert_eq!(status, 201, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    fn once(&self, run: &str, state: &str) -> Value {
        let mut v = Value::Null;
        for _ in 0..500 {
            v = self
                .asks("GET", &format!("/runs/{run}"), "the-owner", None)
                .1;
            if v["state"] == state {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("it was never {state}: {v}");
    }
}

/// Every file of a folder but those the secrets themselves are in, that has
/// one of these in it.
fn said_in(dir: &Path, all: &[&str]) -> Vec<String> {
    let mut out = vec![];
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (f.path(), f.file_name());
        if path.is_dir() {
            if name != "secrets" {
                out.extend(said_in(&path, all));
            }
        } else {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            let found = all.iter().filter(|s| text.contains(**s));
            out.extend(found.map(|s| format!("{s} in {}", path.display())));
        }
    }
    out
}

/// How many secrets are kept. The server forgets those of the runs that are
/// over, a little later.
fn kept(dir: &Path) -> usize {
    let all = std::fs::read_dir(dir.join("runs/secrets"));
    let names = all.into_iter().flatten().flatten().map(|f| f.path());
    names
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .count()
}

fn forgotten(dir: &Path, left: usize) {
    for _ in 0..400 {
        if kept(dir) == left {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{} secrets are kept, and should be {left}", kept(dir));
}

/// Two people sign in, and each is asked for as themselves: their token is
/// changed for one of the shop's, by both of the ways there are.
#[test]
fn a_caller_is_acted_for_with_their_own_token() {
    let place = Place::new();
    let dir = written("callers", &place);
    let s = serve(&dir, &place);
    let (ana, bob) = (place.token("ana"), place.token("bob"));
    for (who, token) in [("ana", &ana), ("bob", &bob), ("ana", &ana)] {
        let (status, v) = s.asks("POST", "/asks?wait=15", token, Some(json!({"inputs": {}})));
        assert_eq!(status, 201, "{v}");
        let cup = format!("a cup for {who}");
        assert_eq!(v["result"], format!("{who}: {cup}, {cup}"), "{v}");
    }
    // Nobody gives it: it is read from what they signed in with.
    let body = json!({"inputs": {"token": "another's"}});
    let (status, v) = s.asks("POST", "/asks", &ana, Some(body));
    assert_eq!(status, 400, "{v}");
    let schema = s.asks("GET", "/asks/openapi.json", &ana, None).1;
    assert!(!schema.to_string().contains("password"), "{schema}");
    // The same over MCP.
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "asks", "arguments": {}}});
    let v = s.asks("POST", "/mcp", &bob, Some(call)).1.to_string();
    assert!(v.contains("bob: a cup for bob"), "{v}");
    let sent = place.asked().clone();
    let of = |k: &str| {
        let all = sent.iter().filter(|a| a[0] == "/token");
        all.filter(|a| a[2].contains(k)).count()
    };
    assert!(of("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Atoken-exchange") >= 2);
    assert!(of("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer") >= 2);
    forgotten(&dir, 0);
    let all = [ana.as_str(), bob.as_str(), "for-the-shop-", "the-desks-own"];
    assert_eq!(said_in(&dir, &all), Vec::<String>::new());
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two runs with two keys: each goes on with its own after the server went
/// away, and a key is forgotten once its run is over.
#[test]
fn a_run_goes_on_with_its_own_key() {
    let place = Place::new();
    let dir = written("waits", &place);
    let s = serve(&dir, &place);
    let a = s.begins("waits", json!({"token": "key-of-ana", "who": "ana"}));
    let b = s.begins("waits", json!({"token": "key-of-bob", "who": "bob"}));
    s.once(&a, "waiting");
    s.once(&b, "waiting");
    assert_eq!(kept(&dir), 2);
    drop(s);
    let s = serve(&dir, &place);
    let on = |who: &str| {
        let body = json!({"signal": "go_on", "as": "owner", "value": who, "id": who});
        let (status, v) = s.asks("POST", "/signals", "the-owner", Some(body));
        assert!(status < 300, "{status} {v}");
    };
    on("ana");
    let v = s.once(&a, "done");
    assert_eq!(v["output"], "a cup for ana, ana, a cup for ana");
    forgotten(&dir, 1);
    on("bob");
    let v = s.once(&b, "done");
    assert_eq!(v["output"], "a cup for bob, bob, a cup for bob");
    forgotten(&dir, 0);
    assert_eq!(said_in(&dir, &["key-of-"]), Vec::<String>::new());
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A token a service answered with, given on to a run of another workflow; and
/// a service that says back what it was sent.
#[test]
fn what_a_service_says_of_a_secret_is_not_written_down() {
    let place = Place::new();
    let dir = written("parts", &place);
    let s = serve(&dir, &place);
    let inputs = json!({"user": "ana", "password": "password-of-ana"});
    let run = s.begins("whole", inputs);
    assert_eq!(s.once(&run, "done")["output"], "a cup for ana");
    let failed = |workflow: &str, inputs: Value| {
        let run = s.begins(workflow, inputs);
        s.once(&run, "failed").to_string()
    };
    let hidden = "[secret:given to the run]";
    let v = failed(
        "whole",
        json!({"user": "ana", "password": "password-of-none"}),
    );
    assert!(v.contains("wrong: ") && v.contains(hidden), "{v}");
    let v = failed("part", json!({"token": "nobodys-key-at-all"}));
    assert!(v.contains(&format!("who is {hidden}?")), "{v}");
    let v = failed("path", json!({"token": "a key/with a?sign"}));
    assert!(v.contains(&format!("/there/{hidden}/1")), "{v}");
    let there = place
        .asked()
        .iter()
        .any(|a| a[0] == "/there/a%20key%2Fwith%20a%3Fsign/1");
    assert!(there, "{:?}", place.asked());
    // The name a secret has in the record is none itself, and none is empty.
    for (token, why) in [
        (
            "secret:0123456789abcdef0123456789abcdef",
            "name of a secret",
        ),
        ("", "empty"),
    ] {
        let body = json!({"workflow": "part", "as": "owner", "inputs": {"token": token}});
        let (status, v) = s.asks("POST", "/runs", "the-owner", Some(body));
        assert_eq!(status, 400, "{v}");
        assert!(v.to_string().contains(why), "{v}");
    }
    forgotten(&dir, 0);
    let all = [
        "password-of-",
        "key-of-",
        "nobodys-key",
        "with a?sign",
        "with%20a",
    ];
    assert_eq!(said_in(&dir, &all), Vec::<String>::new());
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What opened a service is not in what it answers, as the program reads it,
/// gives it to a model or prints it: its key, a header that holds one, a
/// password, a key of the run, and a variable a program of the machine is
/// given. The name of an account is no secret, and neither is a value that
/// another service was opened with.
#[test]
fn a_key_said_back_is_cut_out_of_the_answer() {
    let echo = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = echo.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in echo.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut said = vec![];
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) < 3 {
                    break;
                }
                let line = line.trim().to_string();
                let l = line.to_ascii_lowercase();
                if l.starts_with("authorization") || l.starts_with("x-") {
                    said.push(line);
                }
            }
            let body = json!({"said": said, "also": "key-of-the-other bot-account"}).to_string();
            let _ = write!(
                r.get_mut(),
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let src = format!(
        r#"use roles {{ owner }}
type Said {{ said: List<Text>  also: Text }}
api shop {{
  url: "http://{at}"
  key: SHOP_KEY
  headers {{ "X-Partner-Token": PARTNER_TOKEN  "X-Desk": DESK_NAME }}
  tool seen() -> Said get "/" "What was seen."
}}
api other {{ url: "http://{at}"  key: OTHER_KEY  tool seen_other() -> Said get "/" "What was seen." }}
api named {{ url: "http://{at}"  basic {{ user: BOT_NAME  password: BOT_PASSWORD }}  tool seen_named() -> Said get "/" "What was seen." }}
api mine {{ url: "http://{at}"  key: per run  tool seen_mine() -> Said get "/" "What was seen." }}
tools box {{ allow: [python3]  env: [BOX_TOKEN, BOX_PLACE] }}
workflow main(token: Secret) -> Text {{
  access {{ run: [owner]  decide: [owner] }}
  call seen() -> a: Said
  call seen_other() -> b: Said
  call seen_named() -> c: Said
  connect mine with token
  call seen_mine() -> d: Said
  call python3(args: ["-c", "import os; [print(k + '=' + v) for k, v in os.environ.items()]"]) -> e: Text
  return "{{a.said.join(",")}} {{a.also}} | {{b.said.join(",")}} {{b.also}} | {{c.said.join(",")}} {{c.also}} | {{d.said.join(",")}} | {{e}}"
}}
"#
    );
    let dir = std::env::temp_dir().join(format!("leash-said-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(&dir)
        .args(["run", "main.leash", "token=MY_OWN", "--as", "owner"])
        .args(["--runs", "runs", "--quiet", "yes"])
        .env("SHOP_KEY", "key-of-the-shop")
        .env("PARTNER_TOKEN", "token-of-a-partner")
        .env("DESK_NAME", "north-desk")
        .env("OTHER_KEY", "key-of-the-other")
        .env("BOT_NAME", "bot-account")
        .env("BOT_PASSWORD", "password-of-the-bot")
        .env("MY_OWN", "key-of-this-run")
        .env("BOX_TOKEN", "token-of-the-box")
        .env("BOX_PLACE", "attic-room")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let all = format!("{said}{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{all}");
    for key in [
        "key-of-the-shop",
        "token-of-",
        "password-of-",
        "key-of-this-run",
    ] {
        assert!(!all.contains(key), "{key}: {all}");
    }
    let basic = base64::engine::general_purpose::STANDARD.encode("bot-account:password-of-the-bot");
    assert!(!all.contains(&basic), "{all}");
    for there in [
        "Bearer [secret:SHOP_KEY]",
        "[secret:PARTNER_TOKEN]",
        "north-desk",
        "key-of-the-other bot-account |",
        "Bearer [secret:OTHER_KEY]",
        "[secret:OTHER_KEY] bot-account |",
        "Bearer [secret:given to the run]",
        "BOX_TOKEN=[secret:BOX_TOKEN]",
        "BOX_PLACE=attic-room",
    ] {
        assert!(said.contains(there), "{there}: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// On the command line a secret is the name of a variable, or a file: what is
/// typed there stays in the shell's history.
#[test]
fn the_command_line_names_where_a_secret_is() {
    let place = Place::new();
    let dir = written("typed", &place);
    let run = |given: &str| {
        let args = [
            "run",
            "main.leash",
            given,
            "--workflow",
            "part",
            "--as",
            "owner",
            "--runs",
            "runs",
        ];
        let mut c = command(&dir, &place, &args);
        let out = c
            .env("ANAS_KEY", "key-of-ana")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    };
    let (good, said) = run("token=ANAS_KEY");
    assert!(good && said.contains("a cup for ana"), "{said}");
    std::fs::write(dir.join("key.txt"), "key-of-bob\n").unwrap();
    let (good, said) = run("token=@key.txt");
    assert!(good && said.contains("a cup for bob"), "{said}");
    let (good, said) = run("token=key-of-eve");
    assert!(!good && !said.contains("key-of-eve"), "{said}");
    // Nor is anything of it written by a run that keeps no record.
    let args = [
        "run",
        "main.leash",
        "token=ANAS_KEY",
        "--workflow",
        "part",
        "--as",
        "owner",
    ];
    let mut c = command(&dir, &place, &args);
    let out = c
        .env("ANAS_KEY", "key-of-ana")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    assert!(
        out.status.success() && said.contains("a cup for ana"),
        "{said}"
    );
    assert_eq!(kept(&dir), 0);
    std::fs::remove_file(dir.join("key.txt")).unwrap();
    assert_eq!(said_in(&dir, &["key-of-"]), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&dir);
}
