//! Pages that people sign in to (SPEC §12): `page: yes` beside `signed_in`.
//! A stand-in for where they sign in runs on this machine; the browser is a
//! few functions here, and a real one in `tests/form_page.js`.

mod support_port;

use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{self as rs, EcdsaKeyPair, KeyPair};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

// ---- where people sign in ----

/// What the place gave a code for: the request, and what it will say.
struct Given {
    asked: HashMap<String, String>,
    claims: Value,
}

#[derive(Default)]
struct Held {
    codes: HashMap<String, Given>,
    /// What the token's address was sent: the header, and the form.
    sent: Vec<(String, HashMap<String, String>)>,
    /// What is said of a person where one asks with their access token.
    more: Value,
    /// What it says of itself besides.
    says: Value,
    away: bool,
}

struct Place {
    url: String,
    held: Arc<Mutex<Held>>,
    key: Arc<EcdsaKeyPair>,
}

fn form(text: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(text.as_bytes())
        .into_owned()
        .collect()
}

impl Place {
    fn signs(&self, claims: &Value) -> String {
        let head = json!({"alg": "ES256", "kid": "k1"});
        let text = format!(
            "{}.{}",
            B64.encode(head.to_string()),
            B64.encode(claims.to_string())
        );
        let sig = self.key.sign(&SystemRandom::new(), text.as_bytes());
        format!("{text}.{}", B64.encode(sig.unwrap().as_ref()))
    }

    /// A person signs in at the address they were sent to: where they are
    /// sent back to.
    fn signs_in(&self, at: &str, claims: Value) -> String {
        let (to, query) = at.split_once('?').unwrap();
        assert_eq!(to, format!("{}/authorize", self.url));
        let asked = form(query);
        let mut held = self.held.lock().unwrap();
        let code = format!("code+/{}", held.codes.len());
        let back = format!(
            "{}?code={}&state={}",
            asked["redirect_uri"],
            url::form_urlencoded::byte_serialize(code.as_bytes()).collect::<String>(),
            asked["state"]
        );
        held.codes.insert(code, Given { asked, claims });
        back
    }
}

fn place() -> Place {
    let (alg, rng) = (&rs::ECDSA_P256_SHA256_FIXED_SIGNING, SystemRandom::new());
    let der = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
    let key = EcdsaKeyPair::from_pkcs8(alg, der.as_ref(), &rng).unwrap();
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", on.local_addr().unwrap());
    let mine = Place {
        url: url.clone(),
        held: Default::default(),
        key: Arc::new(key),
    };
    let its = Place {
        url,
        held: mine.held.clone(),
        key: mine.key.clone(),
    };
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let _ = its.answers(s);
        }
    });
    mine
}

impl Place {
    fn answers(&self, s: TcpStream) -> std::io::Result<()> {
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
        let body = form(&String::from_utf8_lossy(&body));
        let url = &self.url;
        if self.held.lock().unwrap().away {
            return write!(
                r.get_mut(),
                "HTTP/1.1 503 X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            );
        }
        let (status, said) = match first.split(' ').nth(1).unwrap_or("") {
            "/.well-known/openid-configuration" => {
                let mut all = json!({"issuer": url, "jwks_uri": format!("{url}/keys"),
                    "authorization_endpoint": format!("{url}/authorize"),
                    "token_endpoint": format!("{url}/token"),
                    "userinfo_endpoint": format!("{url}/me")});
                let held = self.held.lock().unwrap();
                for (k, v) in held.says.as_object().into_iter().flatten() {
                    all[k] = v.clone();
                }
                (200, all)
            }
            "/keys" => {
                let point = self.key.public_key().as_ref();
                (
                    200,
                    json!({"keys": [{"kty": "EC", "crv": "P-256", "kid": "k1",
                        "x": B64.encode(&point[1..33]), "y": B64.encode(&point[33..])}]}),
                )
            }
            "/token" => self.gives(&auth, body),
            "/me" if auth == "Bearer the-access" => (200, self.held.lock().unwrap().more.clone()),
            _ => (404, json!({})),
        };
        let said = said.to_string();
        write!(
            r.get_mut(),
            "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
            said.len()
        )
    }

    /// A code is good once, for who asked for it, and with their proof.
    fn gives(&self, auth: &str, body: HashMap<String, String>) -> (u16, Value) {
        let mut held = self.held.lock().unwrap();
        let of = |k: &str| body.get(k).cloned().unwrap_or_default();
        let given = held.codes.remove(&of("code"));
        held.sent.push((auth.to_string(), body.clone()));
        drop(held);
        let Some(Given { asked, claims }) = given else {
            return (400, json!({"error": "invalid_grant"}));
        };
        let proof = B64.encode(Sha256::digest(of("code_verifier").as_bytes()));
        if asked["code_challenge"] != proof || asked["code_challenge_method"] != "S256" {
            return (
                400,
                json!({"error": "invalid_grant", "error_description": "the proof"}),
            );
        }
        if asked["redirect_uri"] != of("redirect_uri") || of("grant_type") != "authorization_code" {
            return (
                400,
                json!({"error": "invalid_grant", "error_description": "the address"}),
            );
        }
        let mut all = json!({"iss": self.url, "aud": asked["client_id"], "exp": now() + 300,
            "nonce": asked.get("nonce")});
        for (k, v) in claims.as_object().unwrap() {
            all[k] = v.clone();
        }
        (
            200,
            json!({"access_token": "the-access", "token_type": "Bearer", "expires_in": 300,
                "id_token": self.signs(&all)}),
        )
    }
}

// ---- the program and its server ----

const PROGRAM: &str = r#"use roles { owner, customer }

workflow desk(note: Text, person: Text, groups: List<Text> = []) -> Text {
  expose "/desk" as customer {
    signed_in: LOGIN_URL for "desk-api"
    claims: { person: "sub"  groups: "realm.groups" }
    page: yes { client: PAGE_CLIENT  secret: PAGE_SECRET  scopes: ["groups"]  lasts: 2h }
    wait: 5s
  }
  access { decide: [owner] }
  if note == "ask" { ask customer -> sure: Approval { label: "Sure?" } }
  return "{person} of {groups.join(",")}: {note}"
}

api diary {
  url: "PLACE"
  oauth { account: per person  issuer: "PLACE"  client: DIARY_CLIENT }
  tool me() -> Text reads get "/me" "Whose diary it is."
}

workflow diary_of(person: Text) -> Text {
  access { run: [customer] }
  expose "/diary" as customer {
    signed_in: LOGIN_URL for "desk-api"
    claims: { person: "sub" }
    page: yes { client: PAGE_CLIENT  secret: PAGE_SECRET  lasts: 2h }
  }
  connect diary for person timeout 1d
  call me() -> whose: Text
  return "{person} has {whose}"
}

workflow talk(message: Text, person: Text, thread: Text) -> Text {
  expose "/help/talk" as customer {
    signed_in: LOGIN_URL for "talk-page" tenant "org"
    claims: { person: "email" }
    page: chat { hello: "Hello." }
  }
  access { decide: [owner] }
  return "{person}: {message}"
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

impl Served {
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("err.txt")).unwrap()
    }
}

fn started(name: &str, login: &str, env: &[(&str, &str)]) -> Served {
    let dir = std::env::temp_dir().join(format!("leash-pagesign-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Where people sign in to their diary is written out in a program.
    let at = match login.starts_with("http://") {
        true => login,
        false => "http://127.0.0.1:9",
    };
    std::fs::write(dir.join("main.leash"), PROGRAM.replace("PLACE", at)).unwrap();
    let port = support_port::free_port();
    let file = |n: &str| Stdio::from(std::fs::File::create(dir.join(n)).unwrap());
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .current_dir(&dir)
        .env("LOGIN_URL", login)
        .env("PAGE_CLIENT", "desk-page")
        .env("PAGE_SECRET", "s&cret")
        .env("DIARY_CLIENT", "diary")
        .env("LEASH_TOKEN", "the-owner")
        .env_remove("LEASH_PUBLIC_URL")
        .envs(env.iter().copied())
        .stdout(file("out.txt"))
        .stderr(file("err.txt"))
        .spawn()
        .unwrap();
    Served {
        child,
        url: format!("http://127.0.0.1:{port}"),
        dir,
    }
}

fn serve(name: &str, login: &str, env: &[(&str, &str)]) -> Served {
    let s = started(name, login, env);
    for _ in 0..500 {
        if TcpStream::connect(s.url.trim_start_matches("http://")).is_ok() {
            return s;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("it did not start: {}", s.log());
}

// ---- a browser ----

/// What a browser keeps of a server, and the last cookies it was told to.
#[derive(Default, Clone)]
struct Browser {
    jar: HashMap<String, String>,
    told: Vec<String>,
}

struct Page {
    status: u16,
    text: String,
    to: String,
    kind: String,
}

impl Page {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
}

impl Browser {
    fn does(
        &mut self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Page {
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(20))
            .build();
        let mut r = agent.request(method, url);
        if !self.jar.is_empty() {
            let all: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
            r = r.set("cookie", &all.join("; "));
        }
        for (k, v) in headers {
            r = r.set(k, v);
        }
        let r = match body {
            Some(b) => r
                .set("content-type", "application/json")
                .send_string(&b.to_string()),
            None => r.call(),
        };
        let r = match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{url}: {e}"),
        };
        self.told = r.all("set-cookie").iter().map(|c| c.to_string()).collect();
        for c in &self.told {
            let (k, v) = c.split(';').next().unwrap().split_once('=').unwrap();
            match c.contains("Max-Age=0;") {
                true => self.jar.remove(k),
                false => self.jar.insert(k.into(), v.into()),
            };
        }
        Page {
            status: r.status(),
            to: r.header("location").unwrap_or("").to_string(),
            kind: r.content_type().to_string(),
            text: r.into_string().unwrap_or_default(),
        }
    }

    /// Goes to an address, as a person does.
    fn goes(&mut self, url: &str) -> Page {
        self.does(
            "GET",
            url,
            &[
                ("accept", "text/html,*/*"),
                ("sec-fetch-site", "cross-site"),
            ],
            None,
        )
    }

    /// Calls the endpoint, as the page does.
    fn calls(&mut self, method: &str, url: &str, body: Option<Value>) -> Page {
        let host = url.split('/').take(3).collect::<Vec<_>>().join("/");
        let all = [
            ("accept", "application/json"),
            ("x-leash-page", "yes"),
            ("origin", host.as_str()),
            ("sec-fetch-site", "same-origin"),
        ];
        self.does(method, url, &all, body)
    }

    /// Signs in at `page` as this person, all the way.
    fn signs_in(&mut self, place: &Place, page: &str, claims: Value) -> Page {
        let sent = self.goes(&format!("{page}/sign-in"));
        assert_eq!(sent.status, 303, "{}", sent.text);
        let back = place.signs_in(&sent.to, claims);
        self.goes(&back)
    }
}

#[test]
fn a_person_signs_in_on_the_page_and_out() {
    let place = place();
    let s = serve("whole", &place.url, &[]);
    let desk = format!("{}/desk", s.url);
    let mut ana = Browser::default();

    // Anyone is given the page, which holds nothing, and is told to sign in.
    let page = ana.goes(&desk);
    assert_eq!((page.status, page.kind.as_str()), (200, "text/html"));
    let shut = ana.calls("GET", &desk, None);
    assert_eq!(
        (shut.status, &shut.json()["sign_in"]),
        (401, &json!("sign-in"))
    );

    let said = std::fs::read_to_string(s.dir.join("out.txt")).unwrap();
    assert!(
        said.contains("the address they come back to: http://127.0.0.1:"),
        "{said}"
    );

    // Sent there with where on the page they were.
    let sent = ana.goes(&format!("{desk}/sign-in?to=%3Fnote%3Dhi%23r-1"));
    assert_eq!(sent.status, 303);
    let asked = form(sent.to.split_once('?').unwrap().1);
    assert_eq!(asked["response_type"], "code");
    assert_eq!(asked["client_id"], "desk-page");
    assert_eq!(asked["redirect_uri"], format!("{desk}/signed-in"));
    assert_eq!(asked["scope"], "openid profile email groups");
    assert!(!asked.contains_key("prompt"));
    assert_eq!(ana.told.len(), 1, "{:?}", ana.told);
    let kept = ana.told[0].clone();
    assert!(
        kept.ends_with("; Path=/; Max-Age=600; HttpOnly; SameSite=Lax"),
        "{kept}"
    );
    // What proves that it is they who come back is not in the browser.
    let back = place.signs_in(
        &sent.to,
        json!({"sub": "u-1", "name": "Ana <b>", "email": "ana@example.com",
            "realm": {"groups": ["red", "blue"]}, "phone": "555-0100"}),
    );
    let home = ana.goes(&back);
    assert_eq!(
        (home.status, home.to.as_str()),
        (303, "../desk?note=hi#r-1"),
        "{}",
        s.log()
    );
    {
        let held = place.held.lock().unwrap();
        let (auth, body) = &held.sent[0];
        let both = base64::engine::general_purpose::STANDARD.encode("desk-page:s%26cret");
        assert_eq!(auth, &format!("Basic {both}"));
        assert!(!body.contains_key("client_secret"));
        assert!(!kept.contains(&body["code_verifier"]));
        assert!(!kept.contains(&asked["nonce"]));
    }
    let session = ana
        .told
        .iter()
        .find(|c| c.contains("=leash-session."))
        .unwrap();
    assert!(
        session.ends_with("; Path=/; Max-Age=7200; HttpOnly; SameSite=Strict"),
        "{session}"
    );
    assert_eq!(ana.jar.len(), 1, "{:?}", ana.jar);

    // The page's calls are hers; the cookie by itself opens nothing.
    let card = ana.calls("GET", &desk, None);
    assert_eq!((card.status, &card.json()["you"]), (200, &json!("Ana <b>")));
    assert_eq!(
        card.json()["input"]["properties"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        ana.does("GET", &desk, &[("accept", "application/json")], None)
            .status,
        401
    );
    let run = ana.calls(
        "POST",
        &format!("{desk}?wait=5"),
        Some(json!({"inputs": {"note": "hi"}})),
    );
    assert_eq!(run.json()["result"], "u-1 of red,blue: hi", "{}", run.text);
    let forged = ana.calls(
        "POST",
        &desk,
        Some(json!({"inputs": {"note": "hi", "person": "u-2"}})),
    );
    assert_eq!(forged.status, 400);

    // Nothing is kept of what the program does not read, nor the name that opens it.
    let folder = s.dir.join("runs/.signed-in");
    let files: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    let held = std::fs::read_to_string(files[0].path()).unwrap();
    assert!(held.contains("u-1") && !held.contains("555-0100"), "{held}");
    let value = ana.jar.values().next().unwrap().clone();
    assert!(!held.contains(&value) && !files[0].path().to_string_lossy().contains(&value[25..]));

    // The same person by a token of the application finds the same run, and
    // another person on the page does not.
    let asks = ana
        .calls(
            "POST",
            &format!("{desk}?wait=5"),
            Some(json!({"inputs": {"note": "ask"}})),
        )
        .json();
    let run = format!("{desk}/runs/{}", asks["id"].as_str().unwrap());
    let token = place
        .signs(&json!({"iss": place.url, "aud": "desk-api", "sub": "u-1", "exp": now() + 300}));
    let bearer = format!("Bearer {token}");
    let by_app = Browser::default().does("GET", &run, &[("authorization", &bearer)], None);
    assert_eq!(by_app.status, 200, "{}", by_app.text);
    let mut ben = Browser::default();
    assert_eq!(
        ben.signs_in(&place, &desk, json!({"sub": "u-2"})).status,
        303
    );
    assert_eq!(ben.calls("GET", &desk, None).json()["you"], "u-2");
    assert_eq!(ben.calls("GET", &run, None).status, 404);
    let q = &asks["asks"][0];
    let yes = ana.calls(
        "POST",
        &format!("{run}/answers"),
        Some(json!({"ask": q["ask"], "n": q["n"], "answer": "approve"})),
    );
    assert_eq!(yes.status, 200, "{}", yes.text);
    // A page of another site is not hers, whatever it says it is.
    let elsewhere = [
        ("x-leash-page", "yes"),
        ("origin", "https://evil.example"),
        ("sec-fetch-site", "cross-site"),
    ];
    assert_eq!(
        ana.does(
            "POST",
            &desk,
            &elsewhere,
            Some(json!({"inputs": {"note": "x"}}))
        )
        .status,
        403
    );

    // A token made for the page opens no door of the application's.
    let token = place
        .signs(&json!({"iss": place.url, "aud": "desk-page", "sub": "u-1", "exp": now() + 300}));
    let r = Browser::default().does(
        "GET",
        &desk,
        &[("authorization", &format!("Bearer {token}"))],
        None,
    );
    assert_eq!(r.status, 401);

    // Out: the session is over, wherever its name went.
    let copied = ana.clone();
    assert_eq!(
        ana.calls("POST", &format!("{desk}/sign-out"), Some(json!({})))
            .status,
        200
    );
    assert!(ana.jar.is_empty());
    assert_eq!(copied.clone().calls("GET", &desk, None).status, 401);
    assert_eq!(ben.calls("GET", &desk, None).status, 200);

    // It outlives the server.
    let dir = s.dir.clone();
    let mut old = s;
    old.child.kill().unwrap();
    old.child.wait().unwrap();
    let port = support_port::free_port();
    old.child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .current_dir(&dir)
        .envs([
            ("LOGIN_URL", place.url.as_str()),
            ("PAGE_CLIENT", "desk-page"),
            ("PAGE_SECRET", "s&cret"),
            ("DIARY_CLIENT", "diary"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        ben.calls("GET", &format!("http://127.0.0.1:{port}/desk"), None)
            .status,
        200
    );
}

#[test]
fn who_comes_back_is_who_was_sent() {
    let place = place();
    let s = serve("back", &place.url, &[]);
    let desk = format!("{}/desk", s.url);
    let again = |p: Page, why: &str| {
        assert_eq!(
            (p.status, p.kind.as_str()),
            (400, "text/html"),
            "{why}: {}",
            p.text
        );
        assert!(
            p.text.contains("begun in another window")
                && p.text.contains("href=\"sign-in?anew=yes&amp;to="),
            "{why}: {}",
            p.text
        );
    };
    let sent = |b: &mut Browser| b.goes(&format!("{desk}/sign-in")).to;

    // The link of somebody else's sign-in signs nobody in as them.
    let (mut mallory, mut ana) = (Browser::default(), Browser::default());
    let to = sent(&mut mallory);
    let hers = place.signs_in(&to, json!({"sub": "mallory"}));
    again(ana.goes(&hers), "no cookie");
    let _ = sent(&mut ana);
    again(ana.goes(&hers), "another state");
    assert!(ana.jar.is_empty());
    assert!(
        place.held.lock().unwrap().sent.is_empty(),
        "nothing was asked of the place"
    );

    // What the browser kept is as it was given.
    let to = sent(&mut ana);
    let back = place.signs_in(&to, json!({"sub": "u-1"}));
    let whole = ana.jar.clone();
    for v in ana.jar.values_mut() {
        let parts: Vec<&str> = v.split('.').collect();
        *v = format!("{}.{}.{}.{}", parts[0], "99999999999", parts[2], parts[3]);
    }
    again(ana.goes(&back), "a longer time");
    ana.jar = whole.clone();
    again(
        ana.goes(&format!("{back}&iss=https%3A%2F%2Fother.example")),
        "another place",
    );
    ana.jar = whole.clone();
    assert_eq!(ana.goes(&back).status, 303);
    // A code is good once.
    ana.jar = whole;
    let twice = ana.goes(&back);
    assert_eq!(twice.status, 502);
    assert!(
        twice.text.contains("The sign-in did not finish") && !twice.text.contains("invalid_grant")
    );
    assert!(s.log().contains("invalid_grant"), "{}", s.log());

    // What the token says is held to all it must say.
    for (claims, why) in [
        (json!({"sub": "u", "nonce": "other"}), "(`nonce`)"),
        (json!({"sub": "u", "aud": "another"}), "for another program"),
        (
            json!({"sub": "u", "aud": ["desk-page", "x"], "azp": "x"}),
            "(`azp`)",
        ),
        (
            json!({"sub": "u", "iss": "https://other.example"}),
            "from another sign-in",
        ),
        (json!({"sub": "u", "exp": now() - 100}), "has run out"),
        (json!({"sub": ""}), "who its bearer is"),
    ] {
        let mut b = Browser::default();
        assert_eq!(b.signs_in(&place, &desk, claims).status, 502, "{why}");
        assert!(b.jar.is_empty());
        assert!(s.log().contains(why), "{why}: {}", s.log());
    }

    // A no is said, and as text.
    let mut b = Browser::default();
    let state = form(sent(&mut b).split_once('?').unwrap().1)["state"].clone();
    let no = b.goes(&format!("{desk}/signed-in?state={state}&error=access_denied&error_description=Not+for+%3Cimg+src%3Dx%3E"));
    assert_eq!(no.status, 403);
    assert!(
        no.text
            .contains("The sign-in says: Not for &lt;img src=x&gt;"),
        "{}",
        no.text
    );

    // Where they go back to is on the page.
    for to in [
        "//evil.example",
        "https://evil.example",
        "/other",
        "#a b",
        "%23x%0d%0ay:%20z",
        "?a\"b",
    ] {
        let mut b = Browser::default();
        let to: String = url::form_urlencoded::byte_serialize(to.as_bytes()).collect();
        let sent = b.goes(&format!("{desk}/sign-in?to={to}"));
        let home = b.goes(&place.signs_in(&sent.to, json!({"sub": "u"})));
        assert_eq!((home.status, home.to.as_str()), (303, "../desk"), "{to}");
    }
}

#[test]
fn a_place_is_spoken_to_as_it_says() {
    // One that takes the secret in the form, asks anew, and says little in
    // its token; a page with no secret, known by the name its tokens are for.
    let place = place();
    place.held.lock().unwrap().says = json!({
        "token_endpoint_auth_methods_supported": ["client_secret_post"],
        "prompt_values_supported": ["none", "login"]});
    place.held.lock().unwrap().more = json!({"sub": "u-1", "realm": {"groups": ["green"]}, "email": "ana@example.com", "org": "default"});
    let s = serve(
        "says",
        &place.url,
        &[("LEASH_PUBLIC_URL", "https://desk.example.com/ai")],
    );
    let desk = format!("{}/desk", s.url);
    let mut ana = Browser::default();
    let sent = ana.goes(&format!("{desk}/sign-in?anew=yes"));
    let asked = form(sent.to.split_once('?').unwrap().1);
    assert_eq!(asked["prompt"], "login");
    assert_eq!(
        asked["redirect_uri"],
        "https://desk.example.com/ai/desk/signed-in"
    );
    // On https a cookie is this very host's, and goes over https alone.
    let kept = &ana.told[0];
    assert!(
        kept.starts_with("__Host-leash-") && kept.ends_with("SameSite=Lax; Secure"),
        "{kept}"
    );
    let back = place.signs_in(&sent.to, json!({"sub": "u-1"}));
    let back = back.replace("https://desk.example.com/ai", &s.url);
    assert_eq!(ana.goes(&back).status, 303, "{}", s.log());
    {
        let held = place.held.lock().unwrap();
        let (auth, body) = &held.sent[0];
        assert_eq!(
            (auth.as_str(), body["client_secret"].as_str()),
            ("", "s&cret")
        );
    }
    let run = ana.calls(
        "POST",
        &format!("{desk}?wait=5"),
        Some(json!({"inputs": {"note": "hi"}})),
    );
    // The page is at its own address, which the browser names.
    assert_eq!(run.json()["result"], "u-1 of green: hi", "{}", run.text);

    let talk = format!("{}/help/talk", s.url);
    let sent = ana.goes(&format!("{talk}/sign-in"));
    let asked = form(sent.to.split_once('?').unwrap().1);
    assert_eq!(asked["client_id"], "talk-page");
    let back = place.signs_in(&sent.to, json!({"sub": "u-1"}));
    let home = ana.goes(&back.replace("https://desk.example.com/ai", &s.url));
    assert_eq!(
        (home.status, home.to.as_str()),
        (303, "../talk"),
        "{}",
        home.text
    );
    assert_eq!(
        place.held.lock().unwrap().sent[1].1["client_id"],
        "talk-page"
    );
    assert_eq!(ana.jar.len(), 2, "each page has its own");
    let card = ana.calls("GET", &talk, None).json();
    assert_eq!(
        (&card["you"], &card["chat"]["hello"]),
        (&json!("ana@example.com"), &json!("Hello."))
    );

    // What is said of another person is not this one's.
    let mut ben = Browser::default();
    let sent = ben.goes(&format!("{desk}/sign-in"));
    let back = place.signs_in(&sent.to, json!({"sub": "u-2"}));
    assert_eq!(
        ben.goes(&back.replace("https://desk.example.com/ai", &s.url))
            .status,
        303
    );
    let run = ben.calls(
        "POST",
        &format!("{desk}?wait=5"),
        Some(json!({"inputs": {"note": "hi"}})),
    );
    assert_eq!(run.json()["result"], "u-2 of : hi");
}

#[test]
fn each_organization_has_its_page() {
    let place = place();
    let s = serve("tenants", &place.url, &[]);
    let owner = [("authorization", "Bearer the-owner")];
    let made = Browser::default().does(
        "PUT",
        &format!("{}/tenants/acme", s.url),
        &owner,
        Some(json!({})),
    );
    assert!(made.status < 300, "{}", made.text);
    let (acme, plain) = (
        format!("{}/tenants/acme/help/talk", s.url),
        format!("{}/help/talk", s.url),
    );
    let who = json!({"sub": "u-1", "email": "ana@acme.example", "org": "acme"});
    let mut ana = Browser::default();
    let sent = ana.goes(&format!("{acme}/sign-in"));
    assert_eq!(
        form(sent.to.split_once('?').unwrap().1)["redirect_uri"],
        format!("{acme}/signed-in")
    );
    let home = ana.goes(&place.signs_in(&sent.to, who.clone()));
    assert_eq!(
        (home.status, home.to.as_str()),
        (303, "../talk"),
        "{}",
        home.text
    );
    assert_eq!(
        ana.calls("GET", &acme, None).json()["you"],
        "ana@acme.example"
    );
    assert_eq!(ana.calls("GET", &plain, None).status, 401);
    // The name of a session here opens nothing there.
    let (name, session) = ana
        .jar
        .iter()
        .next()
        .map(|(k, v)| (k.clone(), v.clone()))
        .unwrap();
    let mut there = Browser::default();
    let _ = there.goes(&format!("{plain}/sign-in"));
    let other = there.told[0].split("-in=").next().unwrap().to_string();
    assert_ne!(name, other);
    there.jar = HashMap::from([(other, session)]);
    assert_eq!(there.calls("GET", &plain, None).status, 401);
    // Someone of another organization is told so, and is not let in.
    let mut ben = Browser::default();
    let no = ben.signs_in(
        &place,
        &acme,
        json!({"sub": "u-2", "name": "Ben", "org": "other"}),
    );
    assert_eq!(no.status, 403);
    assert!(
        no.text.contains("Ben has no place here") && ben.jar.is_empty(),
        "{}",
        no.text
    );
}

#[test]
fn a_page_is_told_how_it_is_known() {
    let with = |door: &str| {
        format!("use roles {{ owner, customer }}\nworkflow desk(message: Text, person: Text, thread: Text = \"\") -> Text {{\n  expose \"/desk\" as customer {{ {door} }}\n  access {{ decide: [owner] }}\n  return \"{{person}} {{message}}\"\n}}\n")
    };
    let door = |page: &str| {
        with(&format!(
            "signed_in: LOGIN_URL for \"desk\"  claims: {{ person: \"sub\" }}  {page}"
        ))
    };
    for good in [
        "page: yes",
        "page: yes { secret: PAGE_SECRET }",
        "page: yes { client: \"abc\"  scopes: [\"groups\", \"roles\"]  lasts: 30m }",
        "page: chat { hello: \"Hi\"  client: PAGE_CLIENT  secret: PAGE_SECRET }",
    ] {
        let p = leash::Program::parse(&door(good))
            .unwrap_or_else(|e| panic!("{good}: {}", e.join("\n")));
        drop(p);
    }
    for (bad, why) in [
        (
            door("page: yes { secret: \"abc123\" }"),
            "the secret itself is never written in a program",
        ),
        (
            door("page: yes { secret: page_secret }"),
            "in capitals (`PAGE_SECRET`)",
        ),
        (door("page: yes { client: \"\" }"), "`client` is empty"),
        (door("page: yes { scopes: [\"a b\"] }"), "one scope a text"),
        (door("page: yes { lasts: 10s }"), "between 1m and 30d"),
        (door("page: yes { lasts: 8 }"), "`lasts: 8h`"),
        (
            door("page: yes { hello: \"Hi\" }"),
            "`hello` is of a chat page",
        ),
        (door("page: yes { title: \"Hi\" }"), "a page takes `client`"),
        (
            with("open: yes  page: yes { client: \"abc\" }"),
            "are of a page that people sign in to",
        ),
    ] {
        match leash::Program::parse(&bad) {
            Ok(_) => panic!("accepted: {bad}"),
            Err(errs) => assert!(
                errs.iter().any(|e| e.contains(why)),
                "not for `{why}`:\n{}",
                errs.join("\n")
            ),
        }
    }
    // A server that lacks what the page needs does not begin.
    let mut s = started("unset", "http://127.0.0.1:9", &[("PAGE_SECRET", "")]);
    assert!(!s.child.wait().unwrap().success());
    assert!(s.log().contains("`PAGE_SECRET` is not set"), "{}", s.log());
}

#[test]
fn a_place_that_is_away_is_said() {
    let s = serve("away", "http://127.0.0.1:9", &[]);
    let p = Browser::default().goes(&format!("{}/desk/sign-in", s.url));
    assert_eq!((p.status, p.kind.as_str()), (503, "text/html"));
    assert!(p.text.contains("Nobody can sign in here now"), "{}", p.text);
    assert!(
        s.log().contains("could not sign in on the page"),
        "{}",
        s.log()
    );
}

#[test]
fn a_place_that_came_back_is_believed_at_once() {
    let place = place();
    place.held.lock().unwrap().away = true;
    let s = serve("later", &place.url, &[]);
    for _ in 0..200 {
        if s.log().contains("cannot be read") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.log().contains("cannot be read"), "{}", s.log());
    place.held.lock().unwrap().away = false;
    let desk = format!("{}/desk", s.url);
    let mut ana = Browser::default();
    let home = ana.signs_in(&place, &desk, json!({"sub": "u-1"}));
    assert_eq!(home.status, 303, "{}", s.log());
    assert_eq!(ana.calls("GET", &desk, None).status, 200);
}

/// A run begun on a page by somebody who is signed in there: the link to sign
/// in to their diary is theirs, whoever else has it.
#[test]
fn a_link_to_sign_in_is_of_who_began_the_run() {
    let place = place();
    place.held.lock().unwrap().more = json!("the diary of ana");
    let s = serve("own-link", &place.url, &[]);
    let diary = format!("{}/diary", s.url);
    let (mut ana, mut eve) = (Browser::default(), Browser::default());
    ana.signs_in(&place, &diary, json!({"sub": "u-ana"}));
    eve.signs_in(&place, &diary, json!({"sub": "u-eve"}));
    let run = ana.calls("POST", &diary, Some(json!({"inputs": {}})));
    let run = run.json();
    let id = run["id"].as_str().unwrap_or_else(|| panic!("{run}"));
    let its = format!("{diary}/runs/{id}");
    let mut link = Value::Null;
    for _ in 0..200 {
        link = ana.calls("GET", &its, None).json()["connects"][0]["url"].clone();
        if link.is_string() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let told = ana.calls("GET", &its, None).json();
    let link = link
        .as_str()
        .unwrap_or_else(|| panic!("{told}"))
        .to_string();
    assert_eq!(eve.calls("GET", &its, None).status, 404);
    // With the link in hand: neither somebody else, nor nobody in particular.
    assert_eq!(eve.goes(&link).status, 403);
    assert_eq!(Browser::default().goes(&link).status, 403);
    let page = ana.goes(&link);
    assert_eq!(page.status, 200, "{}", page.text);
    let (_, on) = page.text.split_once("action=\"").unwrap();
    let on = on.split('"').next().unwrap().replace("&amp;", "&");
    let to = url::Url::parse(&link).unwrap().join(&on).unwrap();
    let sent = ana.does("POST", to.as_str(), &[], None);
    assert_eq!(sent.status, 303, "{}", sent.text);
    let back = place.signs_in(&sent.to, json!({}));
    // The way back is hers as well.
    assert_eq!(eve.goes(&back).status, 400);
    assert_eq!(ana.goes(&back).status, 200);
    let mut said = Value::Null;
    for _ in 0..500 {
        said = ana.calls("GET", &its, None).json();
        if said["state"] == "done" {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(said["result"], r#"u-ana has "the diary of ana""#, "{said}");
}
