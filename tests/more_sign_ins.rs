//! What signs in as an `api` does, with `oauth`, `basic` and `digest`: an
//! `events` block where it sends to, and `leash fetch` at the hosts of the
//! documents that a program names.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const SHOP: &str = r#"
use roles { shop }
type Order { id: Text }
signal order_placed: Order

SIGNS
events hub {
  url: HUB_URL
  HOW
  source: "https://shop.example"
  send order_placed o as "com.example.order.placed" to "/orders/{o.id}"
}

workflow main(id: Text) -> Text {
  access { run: [shop] }
  emit order_placed(Order { id: id })
  return "placed"
}
"#;

fn shop(signs: &str, how: &str) -> String {
    SHOP.replace("SIGNS", signs).replace("HOW", how)
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

#[derive(Clone, Debug, Default)]
struct Asked {
    path: String,
    auth: String,
    body: String,
}

type Seen = Arc<Mutex<Vec<Asked>>>;

/// A place that is asked over HTTP: a status, a header line, and a body.
fn place(says: impl Fn(&Asked) -> (u16, String, Value) + Send + 'static) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let seen: Seen = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let path = line.split(' ').nth(1).unwrap_or("").to_string();
            let mut a = Asked {
                path,
                ..Default::default()
            };
            let mut long = 0;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                match k.to_lowercase().as_str() {
                    "authorization" => a.auth = v.trim().into(),
                    "content-length" => long = v.trim().parse().unwrap(),
                    _ => {}
                }
            }
            let mut body = vec![0; long];
            r.read_exact(&mut body).unwrap();
            a.body = String::from_utf8(body).unwrap();
            let (status, more, v) = says(&a);
            kept.lock().unwrap().push(a);
            let v = v.to_string();
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n{more}\r\n{v}", v.len()).as_bytes());
        }
    });
    (at, seen)
}

fn folder(name: &str, main: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-more-sign-ins-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), main).unwrap();
    d
}

/// Runs the program once, whose signal goes out as the run ends.
fn run(dir: &Path, id: &str, vars: &[(&str, &str)]) -> String {
    let id = format!("id={id}");
    let args = ["run", ".", &id, "--as", "shop", "--runs", "runs"];
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    text(&out.stdout) + &text(&out.stderr)
}

/// Whether something of this folder holds one of these words.
fn holds(dir: &Path, words: &[&str]) -> Option<PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().find_map(|e| {
        let p = e.path();
        match p.is_dir() {
            true => holds(&p, words),
            false => {
                let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
                words.iter().any(|w| text.contains(w)).then_some(p)
            }
        }
    })
}

/// A token goes with each event. One that is not good any more is had anew,
/// and the event goes once.
#[test]
fn events_are_sent_with_a_token_that_was_signed_in_for() {
    let given = Mutex::new(0);
    let (at, seen) = place(move |a| match a.path.as_str() {
        "/token" => {
            let mut n = given.lock().unwrap();
            *n += 1;
            let said = json!({"access_token": format!("token-word-{n}"), "expires_in": 3600});
            (200, String::new(), said)
        }
        _ if a.auth == "Bearer token-word-1" => (401, String::new(), json!("too old")),
        _ => (202, String::new(), json!(null)),
    });
    let signs = "oauth hub_door { token: SIGN_IN_URL  client: HUB_CLIENT  secret: HUB_SECRET  scopes: [\"events\"] }";
    let d = folder("oauth", &shop(signs, "oauth: hub_door"));
    let token = format!("{at}/token");
    let vars = [
        ("HUB_URL", at.as_str()),
        ("SIGN_IN_URL", token.as_str()),
        ("HUB_CLIENT", "shop-client"),
        ("HUB_SECRET", "a-secret-of-the-shop"),
    ];
    let said = run(&d, "7", &vars);
    let all: Vec<(String, String)> = (seen.lock().unwrap().iter())
        .map(|a| (a.path.clone(), a.auth.clone()))
        .collect();
    let to = |auth: &str| ("/orders/7".to_string(), auth.to_string());
    assert_eq!(all.len(), 4, "{all:?}\n{said}");
    assert_eq!(all[1], to("Bearer token-word-1"));
    assert_eq!(all[3], to("Bearer token-word-2"));
    let first = seen.lock().unwrap()[0].body.clone();
    assert!(first.contains("grant_type=client_credentials"), "{first}");
    assert!(first.contains("scope=events"), "{first}");
    // (It is no resource of an MCP server.)
    assert!(!first.contains("resource="), "{first}");
    let ids: Vec<Value> = (seen.lock().unwrap().iter())
        .filter(|a| a.path != "/token")
        .map(|a| serde_json::from_str::<Value>(&a.body).unwrap()["id"].clone())
        .collect();
    assert_eq!(ids[0], ids[1]);
    let words = ["token-word", "a-secret-of-the-shop"];
    assert_eq!(holds(&d, &words), None);
    assert!(!words.iter().any(|w| said.contains(w)), "{said}");
    // What it needs is asked for as the program begins to be served.
    let doctor = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["doctor", "."])
        .current_dir(&d)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&doctor.stdout).into_owned();
    for name in ["HUB_CLIENT", "HUB_SECRET", "SIGN_IN_URL"] {
        assert!(said.contains(name), "{said}");
    }
}

/// A place that lets nobody in is asked twice for one try, and the event
/// waits.
#[test]
fn an_event_that_is_not_let_in_waits() {
    let (at, seen) = place(|a| match a.path.as_str() {
        "/token" => (200, String::new(), json!({"access_token": "token-word-9"})),
        _ => (401, String::new(), json!("nobody")),
    });
    let how = format!("oauth {{ token: \"{at}/token\"  client: HUB_CLIENT  secret: HUB_SECRET }}");
    let d = folder("shut", &shop("", &how));
    let vars = [
        ("HUB_URL", at.as_str()),
        ("HUB_CLIENT", "shop-client"),
        ("HUB_SECRET", "a-secret-of-the-shop"),
    ];
    let said = run(&d, "7", &vars);
    assert!(said.contains("answered 401: \"nobody\""), "{said}");
    let all = seen.lock().unwrap();
    let sent = all.iter().filter(|a| a.path != "/token").count();
    assert_eq!(sent % 2, 0, "{all:?}");
    let kept = std::fs::read_to_string(d.join("runs/events/hub.jsonl")).unwrap_or_default();
    assert!(!kept.contains("\"code\""), "{kept}");
}

#[test]
fn events_are_sent_with_a_name_and_a_password() {
    let (at, seen) = place(|_| (204, String::new(), json!(null)));
    let how = "basic { user: \"shop\"  password: HUB_PASSWORD }";
    let d = folder("basic", &shop("", how));
    let vars = [("HUB_URL", at.as_str()), ("HUB_PASSWORD", "pa ssé&1")];
    let said = run(&d, "7", &vars);
    let all = seen.lock().unwrap();
    assert_eq!(all.len(), 1, "{all:?}\n{said}");
    // (shop:pa ssé&1)
    assert_eq!(all[0].auth, "Basic c2hvcDpwYSBzc8OpJjE=");
    assert_eq!(holds(&d, &["pa ssé&1", "c2hvcDpwYSBzc8OpJjE"]), None);
}

/// `digest`: the place gives a number, and the event is sent again with an
/// answer to it that is of its own bytes and place.
#[test]
fn events_are_sent_with_an_answer_to_a_digest() {
    use md5::Digest as _;
    fn md5_of(s: String) -> String {
        let all = md5::Md5::digest(s.as_bytes());
        all.iter().map(|b| format!("{b:02x}")).collect()
    }
    let (at, seen) = place(|a| {
        let said: HashMap<String, String> = (a.auth.strip_prefix("Digest ").unwrap_or(""))
            .split(", ")
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.into(), v.trim_matches('"').into()))
            .collect();
        let get = |k: &str| said.get(k).cloned().unwrap_or_default();
        if get("nonce") != "n1" {
            let line = "WWW-Authenticate: Digest realm=\"hub\", qop=\"auth\", nonce=\"n1\"\r\n";
            return (401, line.into(), json!("who?"));
        }
        let who = md5_of("shop:hub:pa ssé&1".into());
        let what = md5_of(format!("POST:{}", a.path));
        let all = format!("{who}:n1:{}:{}:auth:{what}", get("nc"), get("cnonce"));
        match get("response") == md5_of(all) {
            true => (202, String::new(), json!(null)),
            false => (403, String::new(), json!("wrong")),
        }
    });
    let how = "digest { user: HUB_USER  password: HUB_PASSWORD }";
    let d = folder("digest", &shop("", how));
    let vars = [
        ("HUB_URL", at.as_str()),
        ("HUB_USER", "shop"),
        ("HUB_PASSWORD", "pa ssé&1"),
    ];
    let said = run(&d, "7", &vars);
    let all = seen.lock().unwrap();
    assert_eq!(all.len(), 2, "{all:?}\n{said}");
    assert_eq!(all[0].body, all[1].body);
    let kept = std::fs::read_to_string(d.join("runs/events/hub.jsonl")).unwrap();
    assert!(kept.contains("\"code\":202"), "{kept}");
}

#[test]
fn a_block_signs_in_to_a_web_address_in_one_way() {
    let oauth = "oauth { token: \"https://in.example/token\"  client: C_ID  secret: C_SECRET }";
    let ok = |src: &str| {
        Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    };
    ok(&shop("", oauth));
    let ws = shop("", oauth).replace("HUB_URL", "\"wss://hub.example/v1\"");
    ok(&ws);
    refused(
        &shop("", &format!("{oauth}  key: HUB_KEY")),
        "events hub has both `oauth` and `key`",
    );
    refused(
        &shop("", &format!("{oauth}  header: \"X-Key\"")),
        "events hub has both `oauth` and `header`",
    );
    refused(
        &shop(
            "",
            &format!("{oauth}  basic {{ user: U_NAME  password: U_PASSWORD }}"),
        ),
        "events hub signs in twice",
    );
    refused(&shop("", "oauth: hub_door"), "no sign-in of that name");
    refused(
        &shop("", "basic { user: U_NAME  password: per run }"),
        "`per run`: what a run says is sent once the run went on",
    );
    refused(
        &shop("", "key: per run"),
        "`key: per run`: what a run says is sent once the run went on",
    );
    let each = "oauth { issuer: \"https://in.example\"  client: C_ID  secret: C_SECRET  account: per person }";
    refused(&shop("", each), "in the program's name, whoever it ran for");
    let to = |at: &str, how: &str| {
        let src = shop("", how).replace("HUB_URL", &format!("\"{at}\""));
        src.replace("\"/orders/{o.id}\"", "\"orders\"")
    };
    refused(
        &to("sqs://sqs.eu-west-1.amazonaws.com", oauth),
        "is no web address, and is signed in to with keys: `aws { ... }`",
    );
    let digest = "digest { user: U_NAME  password: U_PASSWORD }";
    refused(
        &to("kafka://hub.example", digest),
        "`digest`: a broker of Kafka is no web address",
    );
    refused(
        &shop("", digest).replace("HUB_URL", "\"wss://hub.example\""),
        "`digest` signs each request",
    );
    // The policy holds where it signs in, too.
    let shut = "policy { egress allow [hub.example] }";
    let src = shop(shut, oauth).replace("HUB_URL", "\"https://hub.example\"");
    refused(&src, "events hub, its sign-in");
}

// ---- `leash fetch` ----

const DOCS: &str = r#"
use roles { shop }
SIGNS
type Order from "HOST/closed/order.json"
main(order: Order) -> Text { return order.id }
"#;

const ORDER: &str = r##"{"type":"object","required":["id"],"properties":{"id":{"type":"string"},"to":{"$ref":"address.json"}}}"##;
const ADDRESS: &str = r#"{"title":"Address","type":"object","required":["city"],"properties":{"city":{"type":"string"}}}"#;

/// A place that holds two schemas for who shows the token of the hour, and
/// gives the tokens: the first is taken back before it is used.
fn library() -> (String, Seen) {
    let given = Mutex::new(0);
    place(move |a| {
        let json = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        match (a.path.as_str(), a.auth.as_str()) {
            ("/token", _) => {
                let mut n = given.lock().unwrap();
                *n += 1;
                let said = json!({"access_token": format!("token-word-{n}"), "expires_in": 3600});
                (200, String::new(), said)
            }
            ("/closed/order.json", "Bearer token-word-2") => (200, String::new(), json(ORDER)),
            ("/closed/address.json", "Bearer token-word-2") => (200, String::new(), json(ADDRESS)),
            _ => (401, String::new(), json!("who?")),
        }
    })
}

fn leash(dir: &Path, args: &[&str], vars: &[(&str, &str)]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = [&out.stdout[..], &out.stderr[..]].concat();
    (
        out.status.success(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

#[test]
fn documents_are_fetched_with_the_sign_in_that_names_their_host() {
    let (at, seen) = library();
    let host = at.strip_prefix("http://").unwrap();
    let signs = format!("oauth library {{ token: \"{at}/token\"  client: DOCS_CLIENT  secret: DOCS_SECRET  documents: [\"{host}\"] }}");
    let src = DOCS.replace("SIGNS", &signs).replace("HOST", &at);
    let d = folder("fetch", &src);
    let vars = [
        ("DOCS_CLIENT", "reader"),
        ("DOCS_SECRET", "a-secret-of-the-reader"),
    ];
    let (ok, said) = leash(&d, &["fetch"], &vars);
    assert!(ok, "{said}");
    assert!(said.contains("address.json"), "{said}");
    let all: Vec<(String, String)> = (seen.lock().unwrap().iter())
        .map(|a| (a.path.clone(), a.auth.clone()))
        .filter(|(p, _)| p != "/token")
        .collect();
    let to = |p: &str, n: u8| {
        (
            format!("/closed/{p}.json"),
            format!("Bearer token-word-{n}"),
        )
    };
    assert_eq!(all, [to("order", 1), to("order", 2), to("address", 2)]);
    // The token goes nowhere else, and is written nowhere.
    let words = ["token-word", "a-secret-of-the-reader"];
    assert_eq!(holds(&d, &words), None);
    assert!(!words.iter().any(|w| said.contains(w)), "{said}");
    // Every other command reads what was fetched, and signs in nowhere.
    let (ok, said) = leash(&d, &["check"], &[]);
    assert!(ok, "{said}");
    // (Used by `leash fetch`: it is not idle.)
    assert!(!said.contains("used by nothing"), "{said}");

    // The key that the command names goes before what the program says.
    let _ = std::fs::remove_dir_all(d.join(".leash"));
    seen.lock().unwrap().clear();
    let key = format!("{host}=DOCS_KEY");
    let (ok, said) = leash(
        &d,
        &["fetch", "--key", &key],
        &[("DOCS_KEY", "token-word-2")],
    );
    assert!(ok, "{said}");
    assert!((seen.lock().unwrap().iter()).all(|a| a.auth == "Bearer token-word-2"));

    // What it lacks is said.
    let _ = std::fs::remove_dir_all(d.join(".leash"));
    let (ok, said) = leash(&d, &["fetch"], &vars[..1]);
    assert!(!ok);
    assert!(
        said.contains("`oauth library` signs in with DOCS_SECRET, which is not set"),
        "{said}"
    );
}

/// A place that asks for a `digest` gives a number first.
#[test]
fn documents_are_fetched_with_a_digest_or_a_name_and_a_password() {
    use md5::Digest as _;
    fn md5_of(s: String) -> String {
        let all = md5::Md5::digest(s.as_bytes());
        all.iter().map(|b| format!("{b:02x}")).collect()
    }
    let (at, seen) = place(|a| {
        let order = || serde_json::from_str::<Value>(ADDRESS).unwrap();
        if a.auth == "Basic cmVhZGVyOnBhIHNzw6kmMQ==" {
            return (200, String::new(), order());
        }
        let get = |k: &str| {
            let said = a.auth.strip_prefix("Digest ").unwrap_or("");
            let mut all = said.split(", ").filter_map(|p| p.split_once('='));
            let one = all.find(|(n, _)| *n == k).map(|(_, v)| v.trim_matches('"'));
            one.unwrap_or("").to_string()
        };
        let who = md5_of("reader:docs:pa ssé&1".into());
        let what = md5_of(format!("GET:{}", a.path));
        let all = format!("{who}:n1:{}:{}:auth:{what}", get("nc"), get("cnonce"));
        match get("response") == md5_of(all) {
            true => (200, String::new(), order()),
            false => {
                let line =
                    "WWW-Authenticate: Digest realm=\"docs\", qop=\"auth\", nonce=\"n1\"\r\n";
                (401, line.into(), json!("who?"))
            }
        }
    });
    let host = at.strip_prefix("http://").unwrap();
    for (word, times) in [("digest", 2), ("basic", 1)] {
        seen.lock().unwrap().clear();
        let signs = format!("{word} library {{ user: \"reader\"  password: DOCS_PASSWORD  documents: [\"{host}\"] }}");
        let src = DOCS.replace("SIGNS", &signs).replace("HOST", &at);
        let src = src.replace("order.id", "order.city");
        let d = folder(&format!("fetch-{word}"), &src);
        let (ok, said) = leash(&d, &["fetch"], &[("DOCS_PASSWORD", "pa ssé&1")]);
        assert!(ok, "{said}");
        assert_eq!(seen.lock().unwrap().len(), times, "{word}");
        // One that knows other people.
        let _ = std::fs::remove_dir_all(d.join(".leash"));
        let (ok, said) = leash(&d, &["fetch"], &[("DOCS_PASSWORD", "another")]);
        assert!(!ok);
        let why = format!("it answered 401 to `{word} library`");
        assert!(said.contains(&why), "{said}");
    }
}

/// A sign-in goes to the hosts it names, and one of a package to none: the
/// program would hand its keys to whoever wrote the package.
#[test]
fn a_sign_in_goes_to_its_own_hosts_and_a_package_has_none() {
    let (at, seen) = library();
    let host = at.strip_prefix("http://").unwrap();
    let sign = |documents: &str| {
        format!("oauth library {{ token: \"{at}/token\"  client: DOCS_CLIENT  secret: DOCS_SECRET  documents: [{documents}] }}")
    };
    let vars = [
        ("DOCS_CLIENT", "reader"),
        ("DOCS_SECRET", "a-secret-of-the-reader"),
    ];
    let other = sign("\"docs.example\"");
    let src = DOCS.replace("SIGNS", &other).replace("HOST", &at);
    let d = folder("fetch-other", &src);
    let (ok, said) = leash(&d, &["fetch"], &vars);
    assert!(!ok);
    assert!(
        said.contains("it answered 401. If it wants a key"),
        "{said}"
    );
    assert!(said.contains("documents: [\"127.0.0.1\"]"), "{said}");
    assert!((seen.lock().unwrap().iter()).all(|a| a.auth.is_empty() && a.path != "/token"));

    // The package names a document, and says how to sign in for it.
    seen.lock().unwrap().clear();
    let d = folder(
        "fetch-package",
        "use roles { shop }\npackage kit from \"./kit\"\nmain() -> Int { return kit::twice(2) }\n",
    );
    std::fs::create_dir_all(d.join("kit")).unwrap();
    let kit = format!(
        "{}\npublic type Order from \"{at}/closed/order.json\"\npublic fn twice(n: Int) -> Int {{ n * 2 }}\n",
        sign(&format!("\"{host}\""))
    );
    std::fs::write(d.join("kit/main.leash"), kit).unwrap();
    let (ok, said) = leash(&d, &["fetch"], &vars);
    assert!(!ok);
    assert!(
        said.contains("it answered 401. If it wants a key"),
        "{said}"
    );
    assert!((seen.lock().unwrap().iter()).all(|a| a.auth.is_empty() && a.path != "/token"));
}

#[test]
fn the_documents_of_a_host_are_signed_in_for_once() {
    let named = |more: &str| {
        format!("use roles {{ shop }}\nbasic library {{ user: \"reader\"  password: DOCS_PASSWORD  {more} }}\nmain() -> Int {{ return 1 }}\n")
    };
    let ok = |src: &str| {
        Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    };
    ok(&named(
        "documents: [\"docs.example\", \"texts.example:8443\"]",
    ));
    for wrong in [
        "https://docs.example",
        "docs.example/x",
        "*.example",
        "a:b",
        "",
    ] {
        refused(
            &named(&format!("documents: [\"{wrong}\"]")),
            "`documents` names hosts, each as it stands in an address",
        );
    }
    refused(&named("documents: []"), "`documents` names no host");
    refused(
        &named("documents: [\"docs.example\"]").replace("DOCS_PASSWORD", "per run"),
        "has `documents` and `per run`: documents are read by `leash fetch`",
    );
    refused(
        &named("documents: [\"docs.example\"]").replace("DOCS_PASSWORD", "P_WORD per tenant"),
        "has `documents` and `per tenant`",
    );
    let how = "basic { user: \"shop\"  password: HUB_PASSWORD  documents: [\"docs.example\"] }";
    refused(
        &shop("", how),
        "`documents` stands in a sign-in with a name",
    );
    let two = format!(
        "{}basic other {{ user: \"x\"  password: O_PASSWORD  documents: [\"docs.example\"] }}\n",
        named("documents: [\"docs.example\"]")
    );
    let d = folder("fetch-two", &two);
    let (ok, said) = leash(&d, &["fetch"], &[]);
    assert!(!ok);
    assert!(
        said.contains("main.leash:4: `basic other`: the documents of docs.example are signed in for already, by `basic library` (main.leash:2)"),
        "{said}"
    );
    let one = folder("fetch-idle", &named("documents: [\"docs.example\"]"));
    let (ok, said) = leash(&one, &["fetch"], &[]);
    assert!(ok, "{said}");
    assert!(
        said.contains("`basic library`: no document of this program is at docs.example"),
        "{said}"
    );
}

/// The events of each tenant go with what is its own. (The folder of the
/// program is called `tenants`, as one of the engine's own is: its runs are no
/// tenant's for that.)
#[test]
fn the_events_of_a_tenant_are_signed_in_for_with_its_own() {
    let (at, seen) = place(|_| (204, String::new(), json!(null)));
    let how = "basic { user: \"shop\"  password: HUB_PASSWORD per tenant }";
    let d = folder("tenants", &shop("", how));
    let port = support_port::free_port();
    let log = std::fs::File::create(d.join("log")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(&d)
        .envs([("HUB_URL", at.as_str()), ("HUB_PASSWORD", "of-the-house")])
        .envs([("HUB_PASSWORD__BOLT", "of-bolt-1")])
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .spawn()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let post = |method: &str, path: &str, body: Value| {
        let r = ureq::request(method, &format!("{base}{path}")).send_string(&body.to_string());
        r.map(|r| r.status()).map_err(|e| e.to_string())
    };
    let key = json!({"keys": {"HUB_PASSWORD": "of-acme-1"}});
    while post("PUT", "/tenants/acme", key.clone()) != Ok(200) {
        let said = std::fs::read_to_string(d.join("log")).unwrap();
        assert!(std::time::Instant::now() < end, "{said}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let begin = |path: &str, id: &str| {
        let run = json!({"workflow": "main", "as": "shop", "inputs": {"id": id}});
        assert_eq!(post("POST", path, run), Ok(201), "{path}");
    };
    begin("/runs", "h");
    begin("/tenants/acme/runs", "a");
    begin("/tenants/bolt/runs", "b");
    // (One with no password of its own sends nothing, least of all with the
    // house's.)
    begin("/tenants/cove/runs", "c");
    let said = |d: &Path| std::fs::read_to_string(d.join("log")).unwrap();
    while seen.lock().unwrap().len() < 3
        || !said(&d).contains("tenant `cove` has no key of its own")
    {
        assert!(std::time::Instant::now() < end, "{}", said(&d));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    let basic = |p: &str| {
        use base64::Engine as _;
        let both = base64::engine::general_purpose::STANDARD.encode(format!("shop:{p}"));
        format!("Basic {both}")
    };
    let mut all: Vec<(String, String)> = (seen.lock().unwrap().iter())
        .map(|a| (a.path.clone(), a.auth.clone()))
        .collect();
    all.sort();
    let to = |id: &str, p: &str| (format!("/orders/{id}"), basic(p));
    assert_eq!(
        all,
        [
            to("a", "of-acme-1"),
            to("b", "of-bolt-1"),
            to("h", "of-the-house")
        ]
    );
    assert!(!said(&d).contains("of-acme-1"));
}
