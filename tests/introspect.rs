//! Tokens that the place which gave them is asked about (`introspect:`, RFC
//! 7662): an opaque one, and one that was taken back.

mod support_port;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use leash::signed::asked::{person, Asking};
use leash::signed::No;
use leash::Program;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_secs())
}

fn asking(keep: u64) -> Asking {
    Asking {
        client: "desk api".into(),
        secret: "s:1/ü".into(),
        at: None,
        keep: Duration::from_secs(keep),
    }
}

/// What a place answers a form that came with a header.
type Says = dyn Fn(&str, Option<&str>) -> (u16, String);

/// A place in this process: `said` answers a question, and what it was asked
/// is written down.
struct Place<'a> {
    more: Value,
    said: &'a Says,
    asked: RefCell<Vec<String>>,
}

impl Place<'_> {
    fn ask(
        &self,
        url: &str,
        header: Option<&str>,
        form: Option<&str>,
    ) -> Result<(u16, String), String> {
        self.asked.borrow_mut().push(format!(
            "{url} {} {}",
            header.unwrap_or("-"),
            form.unwrap_or("-")
        ));
        if url.ends_with("/.well-known/openid-configuration") {
            let at = url.trim_end_matches(".well-known/openid-configuration");
            let mut card = json!({"issuer": at, "introspection_endpoint": format!("{at}ask")});
            for (k, v) in self.more.as_object().into_iter().flatten() {
                card[k] = v.clone();
            }
            return Ok((200, card.to_string()));
        }
        match url.ends_with("/ask") {
            true => Ok((self.said)(form.unwrap_or(""), header)),
            false => Ok((404, String::new())),
        }
    }
}

fn why(r: Result<leash::signed::Person, No>) -> String {
    match r {
        Err(No::Token(m)) => m,
        Err(No::Away(m)) => format!("away: {m}"),
        Ok(p) => panic!("let in: {p:?}"),
    }
}

#[test]
fn a_place_says_whose_a_token_is() {
    let said = |form: &str, _: Option<&str>| {
        let token = form.split('&').next().unwrap().trim_start_matches("token=");
        let v = match token {
            "good" => {
                json!({"active": true, "sub": "ada", "aud": ["other", "desk"], "exp": now() + 60, "scope": "read write"})
            }
            "machine" => json!({"active": true, "sub": "robot", "client_id": "desk", "aud": []}),
            "over" => json!({"active": true, "sub": "ada", "aud": "desk", "exp": now() - 90}),
            "early" => json!({"active": true, "sub": "ada", "aud": "desk", "nbf": now() + 90}),
            "other" => json!({"active": true, "sub": "ada", "aud": "shop", "client_id": "desk"}),
            "whose" => json!({"active": true, "sub": "ada"}),
            "nobody" => json!({"active": true, "aud": "desk", "username": "ada"}),
            "from" => {
                json!({"active": true, "sub": "ada", "aud": "desk", "iss": "https://elsewhere.example"})
            }
            "odd" => json!({"active": "yes", "sub": "ada", "aud": "desk"}),
            _ => json!({"active": false}),
        };
        (200, v.to_string())
    };
    let at = "https://says.example";
    let p = Place {
        more: json!({}),
        said: &said,
        asked: Default::default(),
    };
    let ask = |url: &str, h: Option<&str>, f: Option<&str>| p.ask(url, h, f);
    let of = |token: &str| person(at, "desk", token, &asking(30), &ask);
    let ada = of("good").unwrap();
    // As it writes its own name: the same person as by a token it signs.
    assert_eq!(
        (ada.subject.as_str(), ada.issuer.as_str()),
        ("ada", "https://says.example/")
    );
    assert_eq!(ada.claims["scope"], "read write");
    // It is asked with a header, each part of it written as in a form.
    let both = STANDARD.encode("desk+api:s%3A1%2F%C3%BC");
    assert_eq!(
        p.asked.borrow()[1],
        format!("https://says.example/ask Basic {both} token=good&token_type_hint=access_token")
    );
    // What was said holds for a while, and where it is asked too.
    of("good").unwrap();
    assert_eq!(p.asked.borrow().len(), 2);
    assert_eq!(of("machine").unwrap().subject, "robot");
    for (token, says) in [
        ("over", "it has run out"),
        ("early", "it is not good yet"),
        ("other", "it is for another program"),
        ("whose", "does not say for which program it is (`aud`)"),
        ("nobody", "does not say who its bearer is (`sub`)"),
        ("from", "it is from another sign-in"),
        ("taken-back", "it is not good, or no longer: sign in again"),
        ("two words", "it is not the token of a sign-in"),
        ("", "it is not the token of a sign-in"),
    ] {
        let why = why(of(token));
        assert!(
            why.contains(says) && !why.contains("away"),
            "{token}: {why}"
        );
    }
    // It is not a yes unless it is one; and then it is left alone a moment.
    let n = p.asked.borrow().len();
    assert!(why(of("odd")).contains("away: https://says.example/ask does not say whether"));
    assert!(why(of("another")).contains("does not say whether"));
    assert_eq!(p.asked.borrow().len(), n + 1);
}

/// One that says itself that it is of another place, or over, is not worth a
/// question; what it says otherwise is not believed.
#[test]
fn what_a_token_says_itself_is_no_proof() {
    let jwt = |claims: Value| {
        let part = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
        format!("{}.{}.x", part(json!({"alg": "none"})), part(claims))
    };
    let said = |_: &str, _: Option<&str>| (200, json!({"active": false}).to_string());
    let p = Place {
        more: json!({}),
        said: &said,
        asked: Default::default(),
    };
    let ask = |url: &str, h: Option<&str>, f: Option<&str>| p.ask(url, h, f);
    let of = |claims: Value| {
        why(person(
            "https://proof.example",
            "desk",
            &jwt(claims),
            &asking(0),
            &ask,
        ))
    };
    assert!(of(json!({"iss": "https://x.example", "sub": "a"})).contains("another sign-in"));
    assert!(of(json!({"iss": "https://proof.example", "exp": now() - 90})).contains("run out"));
    assert_eq!(p.asked.borrow().len(), 0);
    let good =
        json!({"iss": "https://proof.example", "sub": "ada", "aud": "desk", "exp": now() + 60});
    assert!(of(good.clone()).contains("not good, or no longer"));
    // `keep: 0s` asks each time.
    let n = p.asked.borrow().len();
    of(good);
    assert_eq!(p.asked.borrow().len(), n + 1);
}

#[test]
fn a_client_proves_itself_as_the_place_takes_it() {
    // It says nothing, and takes no header: found out once.
    let said = |form: &str, header: Option<&str>| match header {
        Some(_) => (401, "{}".to_string()),
        None if form.contains("client_id=desk+api&client_secret=s%3A1%2F%C3%BC") => (
            200,
            json!({"active": true, "sub": "ada", "aud": "desk"}).to_string(),
        ),
        None => (401, "{}".to_string()),
    };
    let p = Place {
        more: json!({}),
        said: &said,
        asked: Default::default(),
    };
    let ask = |url: &str, h: Option<&str>, f: Option<&str>| p.ask(url, h, f);
    let at = "https://form.example/realms/a";
    for (token, more) in [("t1", 3), ("t2", 1)] {
        let n = p.asked.borrow().len();
        person(at, "desk", token, &asking(30), &ask).unwrap();
        assert_eq!(p.asked.borrow().len(), n + more, "{token}");
    }
    // A secret that is not taken is said to whoever runs the server.
    let said = |_: &str, _: Option<&str>| (401, "{}".to_string());
    let p = Place {
        more: json!({"introspection_endpoint_auth_methods_supported": ["client_secret_basic"]}),
        said: &said,
        asked: Default::default(),
    };
    let ask = |url: &str, h: Option<&str>, f: Option<&str>| p.ask(url, h, f);
    let r = why(person("https://no.example", "desk", "t", &asking(30), &ask));
    assert!(
        r.contains(
            "away: HTTP 401 from POST https://no.example/ask: it does not take the `client`"
        ),
        "{r}"
    );
    assert_eq!(p.asked.borrow().len(), 2);
    // One that does not say where it is asked, and a program that does.
    let said = |_: &str, _: Option<&str>| {
        (
            200,
            json!({"active": true, "sub": "b", "client_id": "desk"}).to_string(),
        )
    };
    let p = Place {
        more: json!({"introspection_endpoint": null}),
        said: &said,
        asked: Default::default(),
    };
    let ask = |url: &str, h: Option<&str>, f: Option<&str>| p.ask(url, h, f);
    let r = why(person(
        "https://mute.example",
        "desk",
        "t",
        &asking(30),
        &ask,
    ));
    assert!(
        r.contains("does not say where it is asked about a token"),
        "{r}"
    );
    let how = Asking {
        at: Some("https://mute.example/x/ask".into()),
        ..asking(30)
    };
    assert_eq!(
        person("https://mute.example", "desk", "t", &how, &ask)
            .unwrap()
            .subject,
        "b"
    );
}

const PROGRAM: &str = r#"use roles { owner, customer }

workflow desk(note: Text, person: Text) -> Text {
  expose "/desk" as customer {
    signed_in: LOGIN_URL for "desk"
    claims: { person: "sub" }
    introspect: { client: "desk-api"  secret: DESK_SECRET  keep: 1s }
    wait: 5s
  }
  access { decide: [owner] }
  let out = "{person}: {note}"
  ensure out.exists
  return out
}
"#;

type Tokens = Arc<Mutex<Vec<(String, Value)>>>;

/// A place on this machine that gives tokens with nothing in them.
fn place() -> (String, Tokens) {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", on.local_addr().unwrap());
    let tokens: Tokens = Default::default();
    let (at, all) = (url.clone(), tokens.clone());
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let mut r = BufReader::new(s);
            let (mut first, mut length, mut known) = (String::new(), 0, false);
            let _ = r.read_line(&mut first);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) < 3 {
                    break;
                }
                let low = line.to_ascii_lowercase();
                if let Some(n) = low.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                let proof = STANDARD.encode("desk-api:s3cret-of-the-desk");
                known |= line.trim().ends_with(&format!("Basic {proof}"));
            }
            let mut form = vec![0u8; length];
            let _ = r.read_exact(&mut form);
            let form = String::from_utf8(form).unwrap();
            let (status, body) = match first.split(' ').nth(1).unwrap_or("") {
                "/.well-known/openid-configuration" => (
                    200,
                    json!({"issuer": at, "introspection_endpoint": format!("{at}/introspect")}),
                ),
                "/introspect" if known => {
                    let all = all.lock().unwrap();
                    let one = all
                        .iter()
                        .find(|(t, _)| form.starts_with(&format!("token={t}&")));
                    (
                        200,
                        one.map_or(json!({"active": false}), |(_, v)| v.clone()),
                    )
                }
                "/introspect" => (401, json!({})),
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
    (url, tokens)
}

fn ask(url: &str, token: &str) -> (u16, String) {
    let r = ureq::post(&format!("{url}/desk"))
        .set("authorization", &format!("Bearer {token}"))
        .set("content-type", "application/json")
        .set("prefer", "wait=5")
        .send_string(&json!({"inputs": {"note": "hello"}}).to_string());
    match r {
        Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap()),
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn a_token_taken_back_opens_nothing() {
    let (login, tokens) = place();
    let dir = std::env::temp_dir().join(format!("leash-introspect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), PROGRAM).unwrap();
    let port = support_port::free_port();
    let serve = |secret: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
            .current_dir(&dir)
            .env("LOGIN_URL", &login)
            .env("LEASH_TOKEN", "the-owner")
            .env_remove("DESK_SECRET")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(s) = secret {
            c.env("DESK_SECRET", s);
        }
        c.spawn().unwrap()
    };
    // With no secret at hand it does not begin.
    let out = serve(None).wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        !out.status.success() && said.contains("`DESK_SECRET` is not set"),
        "{said}"
    );
    let mut child = serve(Some("s3cret-of-the-desk"));
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let url = format!("http://127.0.0.1:{port}");
    let good = json!({"active": true, "sub": "ada", "aud": "desk"});
    tokens.lock().unwrap().push(("opaque-1".into(), good));
    let first = ask(&url, "opaque-1");
    let unknown = ask(&url, "opaque-2");
    let owner = ask(&url, "the-owner");
    tokens.lock().unwrap().clear();
    std::thread::sleep(Duration::from_millis(1200));
    let later = ask(&url, "opaque-1");
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(first.0 < 300 && first.1.contains("ada: hello"), "{first:?}");
    assert_eq!(unknown.0, 401, "{unknown:?}");
    assert_eq!(owner.0, 401, "{owner:?}");
    assert_eq!(later.0, 401, "{later:?}");
    assert!(later.1.contains("not good, or no longer"), "{later:?}");
}

#[test]
fn what_the_compiler_refuses() {
    let said = |door: &str| {
        let src = format!("use roles {{ customer }}\nworkflow w(a: Text) -> Text {{\n  expose \"/w\" as customer {{\n    {door}\n  }}\n  access {{ run: [customer] }}\n  return a\n}}");
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    const IN: &str = "signed_in: \"https://login.example\" for \"desk\"\n    ";
    assert_eq!(said(&format!("{IN}introspect: {{ client: DESK_CLIENT, secret: DESK_SECRET, at: \"https://login.example/ask\", keep: 0s }}")), "");
    for (door, says) in [
        (
            "key: K\n    introspect: { client: \"a\"  secret: S }".to_string(),
            "`introspect` asks about the token of who signed in",
        ),
        (
            format!("{IN}introspect: yes"),
            "says as whom the place that gave a token is asked about it",
        ),
        (
            format!("{IN}introspect: {{ client: \"a\" }}"),
            "with the name and the secret it gave this program",
        ),
        (
            format!("{IN}introspect: {{ client: \"a\"  secret: \"s\" }}"),
            "the secret itself is never written in a program",
        ),
        (
            format!(
                "{IN}introspect: {{ client: \"a\"  secret: S  at: \"http://login.example/ask\" }}"
            ),
            "on `https://`",
        ),
        (
            format!("{IN}introspect: {{ client: \"a\"  secret: S  keep: 1h }}"),
            "`keep` is at most 10m",
        ),
        (
            format!("{IN}introspect: {{ client: \"a\"  secret: S  keep: 5 }}"),
            "`keep` is a duration",
        ),
        (
            format!("{IN}introspect: {{ client: \"a\"  secret: S  every: 5s }}"),
            "takes `client`, `secret`, `at` and `keep`, not `every`",
        ),
    ] {
        let why = said(&door);
        assert!(why.contains(says), "{door}\n{why}");
    }
}
