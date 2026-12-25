//! The ways an `api` signs in: a name and a password (`basic`, `digest`), and
//! OAuth in somebody's name, for a token of somebody's, with a signed
//! statement, at a place that says itself where its sign-in is.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64};
use base64::Engine as _;
use leash::live::LiveHost;
use leash::{Engine, Outcome, Program};
use md5::Digest as _;
use ring::signature as rs;
use ring::signature::KeyPair as _;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
struct Asked {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

impl Asked {
    fn auth(&self) -> &str {
        self.headers.get("authorization").map_or("", String::as_str)
    }
    fn form(&self) -> HashMap<String, String> {
        url::form_urlencoded::parse(self.body.as_bytes())
            .into_owned()
            .collect()
    }
}

/// A status, header lines, and a body.
type Said = (u16, Vec<String>, Value);
type Seen = Arc<Mutex<Vec<Asked>>>;

fn serve(says: impl Fn(&Asked, &str) -> Said + Send + Sync + 'static) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let seen: Seen = Default::default();
    let (kept, own) = (seen.clone(), at.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut a = Asked::default();
            let mut first = line.split_whitespace().map(str::to_string);
            a.method = first.next().unwrap_or_default();
            a.path = first.next().unwrap_or_default();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    a.headers.insert(k.to_lowercase(), v.trim().to_string());
                }
            }
            let n = a.headers.get("content-length");
            let mut body = vec![0; n.and_then(|n| n.parse().ok()).unwrap_or(0)];
            r.read_exact(&mut body).unwrap();
            a.body = String::from_utf8(body).unwrap();
            let (status, lines, v) = says(&a, &own);
            kept.lock().unwrap().push(a);
            let v = v.to_string();
            let more: String = lines.iter().map(|l| format!("{l}\r\n")).collect();
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n{more}\r\n{v}", v.len()).as_bytes());
        }
    });
    (at, seen)
}

/// What a program gives, run for real: its result, or why it failed.
fn run(src: &str) -> Result<Value, String> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("leash-sign-ins-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let r = Engine::new(&p, LiveHost::new(&p.file))
        .journal(dir.join("run.jsonl").to_str().unwrap())
        .run(None, &json!({}), &json!({}), "");
    let _ = std::fs::remove_dir_all(&dir);
    match r.map(|r| r.outcome) {
        Ok(Outcome::Done(v)) => Ok(v),
        other => Err(format!("{other:?}")),
    }
}

fn set(all: &[(&str, &str)]) {
    for (k, v) in all {
        std::env::set_var(k, v);
    }
}

/// A new key of the curve P-256, and one of RSA made for this test alone:
/// what is in PEM, and what checks what they sign.
fn ec() -> (String, Vec<u8>) {
    let rng = ring::rand::SystemRandom::new();
    let alg = &rs::ECDSA_P256_SHA256_FIXED_SIGNING;
    let der = rs::EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
    let key = rs::EcdsaKeyPair::from_pkcs8(alg, der.as_ref(), &rng).unwrap();
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(der.as_ref())
    );
    (pem, key.public_key().as_ref().to_vec())
}

/// The head and the claims of a signed statement, its signature checked.
fn read(jwt: &str, public: &[u8]) -> (Value, Value) {
    let parts: Vec<&str> = jwt.split('.').collect();
    let json = |s: &str| serde_json::from_slice::<Value>(&B64.decode(s).unwrap()).unwrap();
    let said = format!("{}.{}", parts[0], parts[1]);
    let sig = B64.decode(parts[2]).unwrap();
    let head = json(parts[0]);
    match head["alg"].as_str().unwrap() {
        "ES256" => rs::UnparsedPublicKey::new(&rs::ECDSA_P256_SHA256_FIXED, public)
            .verify(said.as_bytes(), &sig)
            .unwrap(),
        "HS256" => {
            let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, public);
            ring::hmac::verify(&k, said.as_bytes(), &sig).unwrap()
        }
        other => panic!("{other}"),
    }
    (head, json(parts[1]))
}

/// A sign-in that gives a token to whoever asks, and says where it is; the
/// service that takes the token is there too.
fn place() -> (String, Seen) {
    serve(|a, own| match a.path.as_str() {
        "/id/.well-known/openid-configuration" => (
            200,
            vec![],
            json!({"issuer": format!("{own}/id"), "token_endpoint": format!("{own}/token")}),
        ),
        "/token" => (
            200,
            vec![],
            json!({"access_token": "the-token", "token_type": "Bearer", "expires_in": 3600}),
        ),
        _ if a.auth() == "Bearer the-token" => (200, vec![], json!("let in")),
        _ => (401, vec![], json!("no")),
    })
}

fn api(service: &str, how: &str) -> String {
    format!(
        "api stock {{\n  url: \"{service}\"\n  {how}\n  tool look(item: Text) -> Text get \"/stock\" \"Look.\"\n}}\nworkflow main() -> Text {{\n  call look(item: \"a\") -> a: Text\n  call look(item: \"b c\") -> b: Text\n  return \"{{a}}; {{b}}\"\n}}\n"
    )
}

/// The form that was sent to the sign-in, once for both calls.
fn asked(oauth: &str) -> (String, Asked) {
    let (at, seen) = place();
    let src = api(&at, &oauth.replace("AT", &at));
    assert_eq!(run(&src), Ok(json!("let in; let in")), "{src}");
    let seen = seen.lock().unwrap();
    let mut to = seen.iter().filter(|a| a.path == "/token");
    let first = to.next().unwrap().clone();
    assert!(to.next().is_none(), "{seen:?}");
    (at, first)
}

const BEARER: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";

#[test]
fn a_place_says_where_its_sign_in_is_and_somebodys_password_is_sent_there() {
    set(&[
        ("SI_CLIENT", "cl"),
        ("SI_SECRET", "a secret/1"),
        ("SI_USER", "ana@shop.example"),
        ("SI_PASSWORD", "pa ssé&1"),
    ]);
    let (_, a) = asked("oauth { issuer: \"AT/id\" client: SI_CLIENT secret: SI_SECRET secret_in: form user: SI_USER password: SI_PASSWORD audience: \"https://stock.example/\" }");
    let f = a.form();
    let get = |k: &str| f.get(k).map_or("", String::as_str);
    assert_eq!(get("grant_type"), "password");
    assert_eq!(
        (get("username"), get("password")),
        ("ana@shop.example", "pa ssé&1")
    );
    assert_eq!(
        (get("client_id"), get("client_secret")),
        ("cl", "a secret/1")
    );
    assert_eq!(get("audience"), "https://stock.example/");
    assert_eq!(a.auth(), "");
}

#[test]
fn a_token_of_somebodys_is_exchanged_for_one_of_the_service() {
    let (pem, public) = ec();
    set(&[
        ("SI_CLIENT", "cl"),
        ("SI_KEY_ONE", &pem.replace('\n', "\\n")),
        ("SI_THEIRS", "token-of-ana"),
        ("SI_OURS", "token-of-the-agent"),
    ]);
    let (at, a) = asked("oauth { token: \"AT/token\" client: SI_CLIENT signs: SI_KEY_ONE kid: \"k-1\" subject: SI_THEIRS as jwt actor: SI_OURS scopes: [\"stock:read\"] }");
    let f = a.form();
    let kind = "urn:ietf:params:oauth:token-type:";
    for (k, v) in [
        (
            "grant_type",
            "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
        ),
        ("subject_token", "token-of-ana".into()),
        ("subject_token_type", format!("{kind}jwt")),
        ("actor_token", "token-of-the-agent".into()),
        ("actor_token_type", format!("{kind}access_token")),
        ("scope", "stock:read".into()),
        ("client_assertion_type", BEARER.into()),
    ] {
        assert_eq!(f.get(k), Some(&v), "{k}: {f:?}");
    }
    let (head, claims) = read(&f["client_assertion"], &public);
    assert_eq!(head, json!({"alg": "ES256", "typ": "JWT", "kid": "k-1"}));
    assert_eq!(
        (&claims["iss"], &claims["sub"]),
        (&json!("cl"), &json!("cl"))
    );
    assert_eq!(claims["aud"], json!(format!("{at}/token")));
    let long = claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap();
    assert_eq!(long, 300);
    assert!(claims["jti"].as_str().unwrap().len() >= 32);
}

#[test]
fn a_statement_is_signed_with_a_key_or_with_the_secret() {
    let (pem, public) = ec();
    set(&[
        ("SI_CLIENT", "cl"),
        ("SI_SECRET", "a secret/1"),
        ("SI_KEY_TWO", &pem),
        ("SI_USER", "ana@shop.example"),
    ]);
    // The statement is what is asked with, for a user that the client may
    // act for.
    let (_, a) = asked("oauth { token: \"AT/token\" client: SI_CLIENT signs: SI_KEY_TWO grant: assertion user: SI_USER scopes: [\"a\", \"b\"] }");
    let f = a.form();
    assert_eq!(
        f["grant_type"],
        "urn:ietf:params:oauth:grant-type:jwt-bearer"
    );
    assert_eq!(f.len(), 2, "{f:?}");
    let (_, claims) = read(&f["assertion"], &public);
    assert_eq!(claims["iss"], json!("cl"));
    assert_eq!(claims["sub"], json!("ana@shop.example"));
    assert_eq!(claims["scope"], json!("a b"));
    // The secret signs, and is not sent.
    let (_, a) = asked(
        "oauth { token: \"AT/token\" client: SI_CLIENT secret: SI_SECRET secret_in: signature }",
    );
    let f = a.form();
    assert_eq!(f["grant_type"], "client_credentials");
    assert_eq!((a.auth(), f.get("client_secret")), ("", None));
    let (head, claims) = read(&f["client_assertion"], b"a secret/1");
    assert_eq!(
        (&head["alg"], &claims["sub"]),
        (&json!("HS256"), &json!("cl"))
    );
}

#[test]
fn a_secret_that_goes_one_way_is_not_tried_the_other() {
    set(&[("SI_CLIENT", "cl"), ("SI_SECRET", "a secret/1")]);
    let (at, seen) = serve(|_, _| (401, vec![], json!({"error": "invalid_client"})));
    for (how, times) in [("", 2), ("secret_in: header", 1), ("secret_in: form", 1)] {
        seen.lock().unwrap().clear();
        let why = run(&api(
            &at,
            &format!("oauth {{ token: \"{at}/token\" client: SI_CLIENT secret: SI_SECRET {how} }}"),
        ))
        .unwrap_err();
        assert!(why.contains("invalid_client"), "{why}");
        assert!(!why.contains("a secret/1"), "{why}");
        assert_eq!(seen.lock().unwrap().len(), times, "{how}");
    }
}

#[test]
fn a_key_that_is_none_is_said_by_its_variable_alone() {
    set(&[("SI_CLIENT", "cl"), ("SI_NO_KEY", "c29tZXRoaW5nLWVsc2U=")]);
    let (at, seen) = place();
    let why = run(&api(
        &at,
        &format!("oauth {{ token: \"{at}/token\" client: SI_CLIENT signs: SI_NO_KEY }}"),
    ))
    .unwrap_err();
    assert!(why.contains("SI_NO_KEY is no private key"), "{why}");
    assert!(!why.contains("c29tZXRoaW5n"), "{why}");
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_name_and_a_password_go_with_every_request() {
    set(&[
        ("SI_PASSWORD", "pa ssé&1"),
        ("SI_USER", "ana@shop.example"),
        ("SI_COLON", "a:b"),
    ]);
    let (at, seen) = serve(|_, _| (200, vec![], json!("in")));
    assert_eq!(
        run(&api(&at, "basic { user: SI_USER  password: SI_PASSWORD }")),
        Ok(json!("in; in"))
    );
    assert_eq!(
        run(&api(
            &at,
            "basic { user: \"shop-1\", password: SI_PASSWORD }"
        )),
        Ok(json!("in; in"))
    );
    let sent = |a: &Asked| {
        let b = STANDARD
            .decode(a.auth().strip_prefix("Basic ").unwrap())
            .unwrap();
        String::from_utf8(b).unwrap()
    };
    let all: Vec<String> = seen.lock().unwrap().iter().map(sent).collect();
    let (a, b) = ("ana@shop.example:pa ssé&1", "shop-1:pa ssé&1");
    assert_eq!(all, [a, a, b, b]);
    // A name with a `:` would be read as another name and another password.
    let why = run(&api(&at, "basic { user: SI_COLON  password: SI_PASSWORD }")).unwrap_err();
    assert!(why.contains("has no `:`"), "{why}");
    let why = run(&api(&at, "basic { user: SI_USER  password: SI_NOT_THERE }")).unwrap_err();
    assert!(why.contains("SI_NOT_THERE, which is not set"), "{why}");
}

/// `digest`, as a service holds a caller to it: each number is good for two
/// requests, counted.
#[test]
fn a_digest_answers_the_number_it_was_given_and_counts_with_it() {
    set(&[("SI_PASSWORD", "pa ssé&1"), ("SI_USER", "ana@shop.example")]);
    let md5 = |s: String| -> String {
        md5::Md5::digest(s.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let given = Mutex::new((0, 0));
    let (at, seen) = serve(move |a, _| {
        let mut g = given.lock().unwrap();
        let said: HashMap<String, String> = (a.auth().strip_prefix("Digest ").unwrap_or(""))
            .split(", ")
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.into(), v.trim_matches('"').into()))
            .collect();
        let get = |k: &str| said.get(k).cloned().unwrap_or_default();
        if get("nonce") != format!("n{}", g.0) || g.1 == 2 {
            *g = (g.0 + 1, 0);
            let line = format!("WWW-Authenticate: Digest realm=\"stock\", qop=\"auth\", nonce=\"n{}\", opaque=\"o\"", g.0);
            return (
                401,
                vec!["WWW-Authenticate: Basic realm=\"stock\"".into(), line],
                json!("who?"),
            );
        }
        g.1 += 1;
        assert_eq!(get("nc"), format!("{:08x}", g.1));
        assert_eq!((get("uri"), get("opaque")), (a.path.clone(), "o".into()));
        let who = md5("ana@shop.example:stock:pa ssé&1".into());
        let what = md5(format!("{}:{}", a.method, a.path));
        let good = md5(format!(
            "{who}:{}:{}:{}:auth:{what}",
            get("nonce"),
            get("nc"),
            get("cnonce")
        ));
        match get("response") == good {
            true => (200, vec![], json!("in")),
            false => (403, vec![], json!("wrong")),
        }
    });
    let src = api(&at, "digest { user: SI_USER  password: SI_PASSWORD }");
    assert_eq!(run(&src), Ok(json!("in; in")));
    assert_eq!(seen.lock().unwrap().len(), 3);
    // The next run begins with the number that is held, which has run out.
    assert_eq!(run(&src), Ok(json!("in; in")));
    assert_eq!(seen.lock().unwrap().len(), 6);
    let all = seen.lock().unwrap();
    assert!(all
        .iter()
        .all(|a| !a.auth().contains("pa ss") && !a.auth().starts_with("Basic")));
}

#[test]
fn a_service_that_refuses_a_digest_is_asked_twice_and_no_more() {
    set(&[("SI_PASSWORD", "pa ssé&1"), ("SI_USER", "ana@shop.example")]);
    let line = "WWW-Authenticate: Digest realm=\"stock\", qop=\"auth\", nonce=\"n\"";
    let (at, seen) = serve(move |_, _| (401, vec![line.into()], json!("no")));
    let src = api(&at, "digest { user: SI_USER  password: SI_PASSWORD }");
    let why = run(&src).unwrap_err();
    assert!(why.contains("401"), "{why}");
    assert_eq!(seen.lock().unwrap().len(), 2);
    let (at, _) = serve(|_, _| {
        (
            401,
            vec!["WWW-Authenticate: Basic realm=\"x\"".into()],
            json!("no"),
        )
    });
    let why = run(&api(&at, "digest { user: SI_USER  password: SI_PASSWORD }")).unwrap_err();
    assert!(why.contains("does not ask for a `digest`"), "{why}");
}

/// What the address of a sign-in is said to be is held to the policy as one
/// that the program wrote.
#[test]
fn a_place_cannot_send_the_secret_where_the_policy_does_not_let_it() {
    set(&[("SI_CLIENT", "cl"), ("SI_SECRET", "a secret/1")]);
    let (at, _) = serve(|_, own| {
        (
            200,
            vec![],
            json!({"issuer": format!("{own}/id"), "token_endpoint": "https://elsewhere.example/token"}),
        )
    });
    let src = format!(
        "policy {{ egress allow [\"127.0.0.1\"] }}\n{}",
        api(
            &at,
            &format!("oauth {{ issuer: \"{at}/id\" client: SI_CLIENT secret: SI_SECRET }}")
        )
    );
    let why = run(&src).unwrap_err();
    assert!(
        why.contains("signs in at https://elsewhere.example/token"),
        "{why}"
    );
    let (at, _) = serve(|_, own| {
        (
            200,
            vec![],
            json!({"issuer": format!("{own}/id"), "token_endpoint": "http://elsewhere.example/token"}),
        )
    });
    let why = run(&api(
        &at,
        &format!("oauth {{ issuer: \"{at}/id\" client: SI_CLIENT secret: SI_SECRET }}"),
    ))
    .unwrap_err();
    assert!(why.contains("not on https://"), "{why}");
}

#[test]
fn a_sign_in_that_makes_no_sense_is_refused_by_the_compiler() {
    let said = |how: &str| {
        Program::parse(&api("https://a.example", how))
            .err()
            .unwrap_or_default()
            .join("\n")
    };
    let o = |more: &str| {
        said(&format!(
            "oauth {{ token: \"https://a.example/t\" client: C {more} }}"
        ))
    };
    for good in [
        said("oauth { issuer: \"https://a.example\" client: C secret: S per tenant }"),
        said("basic { user: \"a\" password: P per tenant }"),
        o("secret: S user: U password: P"),
        o("user: U password: P"),
        o("signs: K kid: \"1\" grant: assertion"),
        o("secret: S subject: T actor: A as saml2"),
    ] {
        assert_eq!(good, "");
    }
    for (said, says) in [
        (
            o("secret: S issuer: \"https://a.example\""),
            "has both `token` and `issuer`",
        ),
        (o("secret: S signs: K"), "has both `secret` and `signs`"),
        (
            o("secret: S refresh: R user: U password: P"),
            "has both `refresh` and `password`",
        ),
        (
            o("secret: S grant: assertion"),
            "no `signs: MY_PRIVATE_KEY`",
        ),
        (o("secret: S kid: \"1\""), "has a `kid`"),
        (
            o("signs: K secret_in: form"),
            "has a `secret_in` and no `secret`",
        ),
        (o("secret: S password: P"), "has a `password` and no `user`"),
        (o("secret: S user: U"), "has a `user` and no `password`"),
        (o("secret: S actor: A"), "has an `actor` and no `subject`"),
        (
            o("secret: S subject: T as cookie"),
            "a token is one of access_token",
        ),
        (o("secret: S secret_in: cookie"), "`secret_in: cookie`"),
        (o("secret: S grant: password"), "`grant: password`"),
        (o("password: \"x\""), "never written in a program"),
        (o("client_id: C"), "`oauth` holds `token`"),
        (
            said("basic { user: U password: \"x\" }"),
            "a password is not written in a program",
        ),
        (said("basic { user: U }"), "holds a `user` and a `password`"),
        (said("basic { login: U }"), "`basic` holds `user`"),
        (
            said("key: K basic { user: U password: P }"),
            "has both `basic` and `key`",
        ),
        (
            said("basic { user: U password: P } digest { user: U password: P }"),
            "twice",
        ),
    ] {
        assert!(said.contains(says), "{says}\n{said}");
    }
    let tools = |how: &str, at: &str| {
        let src = format!("tools t {{\n  {at}\n  {how}\n  tool f() -> Text reads \"F.\"\n}}\nworkflow main() -> Text {{ return \"x\" }}\n");
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    let url = "url: \"https://a.example/mcp\"";
    assert_eq!(tools("basic { user: U password: P }", url), "");
    assert!(tools("digest { user: U password: P }", url).contains("`digest` is for an `api`"));
    let started = tools("basic { user: U password: P }", "command: \"shop-server\"");
    assert!(started.contains("is started on this machine"), "{started}");
}
