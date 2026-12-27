//! People sign in to a service and a run acts on their accounts, for real:
//! the server of the command line, its pages, and a service on this machine
//! that gives codes and tokens (`src/accounts.rs`). The checks and the plays
//! are in `tests/accounts.rs`, a page of one's own in `tests/page_sign_in.rs`.

mod support_port;

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

type Form = HashMap<String, String>;

fn form(text: &str) -> Form {
    let all = url::form_urlencoded::parse(text.as_bytes());
    all.into_owned().collect()
}

// ---- the service ----

#[derive(Default)]
struct Held {
    n: usize,
    /// A code: what was asked, and who said yes.
    codes: HashMap<String, (Form, String)>,
    /// A token, and whose it is; one that renews them.
    good: HashMap<String, String>,
    renews: HashMap<String, String>,
    /// What each has in the calendar.
    has: HashMap<String, Vec<String>>,
    /// What the address of the tokens was sent.
    sent: Vec<Form>,
    names: Vec<Value>,
    lasts: u64,
    /// The proofs it says it checks (`code_challenge_methods_supported`).
    proves: Option<Value>,
    /// What it says of itself besides.
    more: Value,
    /// Its MCP server: what its document says of who signs people in, what a
    /// token allows, and what `add` needs.
    document: Option<Value>,
    allows: HashMap<String, String>,
    needs: String,
    /// What its server was asked without a token.
    asked: Vec<Value>,
}

struct Service {
    url: String,
    held: Arc<Mutex<Held>>,
}

impl Service {
    fn new() -> Service {
        let on = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", on.local_addr().unwrap());
        let held: Arc<Mutex<Held>> = Arc::new(Mutex::new(Held {
            lasts: 3600,
            ..Default::default()
        }));
        let its = (url.clone(), held.clone());
        std::thread::spawn(move || {
            for s in on.incoming().flatten() {
                let _ = answers(&its.0, &its.1, s);
            }
        });
        Service { url, held }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap()
    }

    /// Somebody says yes at the address they were sent to: where they are
    /// sent back to.
    fn yes(&self, at: &str, who: &str) -> String {
        let (to, query) = at.split_once('?').unwrap();
        assert_eq!(to, format!("{}/authorize", self.url));
        let asked = form(query);
        let mut held = self.held();
        held.n += 1;
        let code = format!("code-{}", held.n);
        let mut back = format!(
            "{}?code={code}&state={}",
            asked["redirect_uri"], asked["state"]
        );
        if held.more["authorization_response_iss_parameter_supported"] == true {
            back += &format!("&iss={}", self.url.replace(':', "%3A").replace('/', "%2F"));
        }
        held.codes.insert(code, (asked, who.into()));
        back
    }

    fn sent(&self, grant: &str) -> usize {
        let held = self.held();
        let its = held.sent.iter().filter(|f| f["grant_type"] == grant);
        its.count()
    }

    fn all_run_out(&self) {
        self.held().good.clear();
    }
}

fn answers(url: &str, held: &Mutex<Held>, s: TcpStream) -> std::io::Result<()> {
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
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let mut held = held.lock().unwrap();
    let who = auth.strip_prefix("Bearer ").and_then(|t| held.good.get(t));
    let who = who.cloned();
    let mut asks = String::new();
    let (status, said) = match (method, path) {
        ("GET", "/.well-known/oauth-protected-resource/mcp") => match &held.document {
            Some(d) => (200, d.clone()),
            None => (404, json!({})),
        },
        // The same of the service itself, which is no MCP server: its
        // refusal says where that is.
        ("GET", "/about") => match &held.document {
            Some(d) => {
                let mut d = d.clone();
                d["resource"] = json!(url);
                (200, d)
            }
            None => (404, json!({})),
        },
        ("GET", "/") if held.document.is_some() => {
            held.asked.push(json!({"method": "GET", "auth": auth}));
            asks = format!("WWW-Authenticate: Bearer resource_metadata=\"{url}/about\", scope=\"events:read\"\r\n");
            (401, json!({}))
        }
        ("POST", "/mcp") => {
            let asked: Value = serde_json::from_str(&body).unwrap();
            let token = auth.strip_prefix("Bearer ").unwrap_or("");
            let allowed = held.allows.get(token).cloned().unwrap_or_default();
            match who {
                None => {
                    asks = "WWW-Authenticate: Bearer realm=\"notes\"\r\n".into();
                    held.asked.push(asked);
                    (401, json!({"error": "who are you?"}))
                }
                Some(who) => speaks(&mut held, &who, &allowed, &asked, &mut asks),
            }
        }
        (
            "GET",
            "/.well-known/openid-configuration" | "/.well-known/oauth-authorization-server",
        ) => {
            let mut says = json!({"issuer": url, "authorization_endpoint": format!("{url}/authorize"),
                "token_endpoint": format!("{url}/token"), "registration_endpoint": format!("{url}/names"),
                "revocation_endpoint": format!("{url}/revoke")});
            if let Some(all) = &held.proves {
                says["code_challenge_methods_supported"] = all.clone();
            }
            for (k, v) in held.more.as_object().into_iter().flatten() {
                says[k] = v.clone();
            }
            (200, says)
        }
        ("POST", "/names") => {
            held.names.push(serde_json::from_str(&body).unwrap());
            (201, json!({"client_id": "named-here"}))
        }
        // (Some have another address for a token that is renewed.)
        ("POST", "/token" | "/renew") => {
            let mut f = form(&body);
            f.insert("at".into(), path.into());
            held.sent.push(f.clone());
            gives(&mut held, &f)
        }
        ("POST", "/revoke") => {
            let f = form(&body);
            held.renews.remove(&f["token"]);
            (200, json!({}))
        }
        _ => match (method, path, who) {
            (_, _, None) => (401, json!({"error": "who are you?"})),
            ("GET", "/events", Some(who)) => {
                (200, json!(held.has.get(&who).cloned().unwrap_or_default()))
            }
            ("POST", "/events", Some(_))
                if held.document.is_some() && {
                    let token = auth.strip_prefix("Bearer ").unwrap_or("");
                    let allowed = held.allows.get(token).cloned().unwrap_or_default();
                    !allowed.split(' ').any(|s| s == "events:write")
                } =>
            {
                asks = "WWW-Authenticate: Bearer error=\"insufficient_scope\", scope=\"events:write\"\r\n".into();
                (403, json!({"error": "not that"}))
            }
            ("POST", "/events", Some(who)) => {
                let v: Value = serde_json::from_str(&body).unwrap();
                let title = v["title"].as_str().unwrap().to_string();
                held.has.entry(who).or_default().push(title.clone());
                (200, json!(title))
            }
            _ => (404, json!({})),
        },
    };
    drop(held);
    let said = said.to_string();
    write!(
        r.get_mut(),
        "HTTP/1.1 {status} X\r\n{asks}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
        said.len()
    )
}

/// The same service as an MCP server, to somebody who is signed in.
fn speaks(held: &mut Held, who: &str, allowed: &str, m: &Value, asks: &mut String) -> (u16, Value) {
    let text = json!({"type": "object", "properties": {"title": {"type": "string"}}, "required": ["title"]});
    let said = match m["method"].as_str().unwrap_or("") {
        "initialize" => {
            json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "notes", "version": "1"}})
        }
        "tools/list" => json!({"tools": [
            {"name": "add", "description": "Adds.", "inputSchema": text},
            {"name": "all", "description": "All.", "inputSchema": {"type": "object", "properties": {}}}
        ]}),
        "tools/call" => {
            let has = held.has.entry(who.into()).or_default();
            if m["params"]["name"] == "add" {
                if !allowed.split(' ').any(|s| s == held.needs) {
                    *asks = format!(
                        "WWW-Authenticate: Bearer error=\"insufficient_scope\", scope=\"{}\"\r\n",
                        held.needs
                    );
                    return (403, json!({"error": "not that"}));
                }
                let title = &m["params"]["arguments"]["title"];
                has.push(title.as_str().unwrap().into());
            }
            json!({"content": [{"type": "text", "text": has.join(", ")}]})
        }
        _ if m["id"].is_null() => return (202, json!({})),
        _ => {
            return (
                200,
                json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no such method"}}),
            )
        }
    };
    (
        200,
        json!({"jsonrpc": "2.0", "id": m["id"], "result": said}),
    )
}

fn gives(held: &mut Held, f: &Form) -> (u16, Value) {
    let of = |k: &str| f.get(k).cloned().unwrap_or_default();
    let mut allows = String::new();
    let who = match f["grant_type"].as_str() {
        "authorization_code" => held.codes.remove(&of("code")).and_then(|(asked, who)| {
            allows = asked.get("scope").cloned().unwrap_or_default();
            let proof = B64.encode(Sha256::digest(of("code_verifier").as_bytes()));
            let same = asked["code_challenge"] == proof
                && asked["redirect_uri"] == of("redirect_uri")
                && asked["client_id"] == of("client_id");
            same.then_some(who)
        }),
        // Each renews once, and another comes with the token.
        _ => held.renews.remove(&of("refresh_token")),
    };
    let Some(who) = who else {
        return (400, json!({"error": "invalid_grant"}));
    };
    held.n += 1;
    let (token, renews) = (format!("tok-{}", held.n), format!("ren-{}", held.n));
    held.good.insert(token.clone(), who.clone());
    held.allows.insert(token.clone(), allows);
    held.renews.insert(renews.clone(), who);
    (
        200,
        json!({"access_token": token, "refresh_token": renews, "token_type": "Bearer", "expires_in": held.lasts}),
    )
}

// ---- the program and its server ----

const PROGRAM: &str = r#"use roles { owner, client }
api calendar {
  url: CALENDAR_URL
  oauth { account: per person  issuer: "PLACE"  client: register  scopes: ["events"] }
  tool list() -> List<Text> reads get "/events" "What is in the calendar."
  tool add(title: Text) -> Text post "/events" once "Puts something in the calendar."
}
workflow book(person: Text, title: Text) -> List<Text> {
  access { run: [owner, client] }
  expose "/book" as client { key: BOOK_KEY  a2a: yes  mcp: yes }
  connect calendar for person "To put {title} in it" timeout 1d
  call add(title: title)
  call list() -> all: List<Text>
  return all
}
workflow chat(message: Text, whose: Text = "u-chat") -> Text {
  access { run: [owner, client] }
  expose "/chat" as client { key: BOOK_KEY  ag_ui: yes }
  connect calendar for whose timeout 1d
  call list() -> all: List<Text>
  return "{message}: {all.len}"
}
workflow open(day: Text) -> Text {
  access { run: [owner, client] }
  expose "/open" as client { open: yes }
  connect calendar for "front desk" timeout 1d
  call list() -> all: List<Text>
  return "{day}: {all.len}"
}
workflow two(a: Text, b: Text) -> Text {
  access { run: [owner] }
  parallel one {
    connect calendar for a timeout 1d
    call add(title: "for {a}")
    call list() -> x: List<Text>
  } and two {
    connect calendar for b timeout 1d
    call add(title: "for {b}")
    call list() -> y: List<Text>
  }
  return "{x.join(", ")} / {y.join(", ")}"
}
"#;

struct Served {
    child: Child,
    url: String,
    dir: PathBuf,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Two services that one sign-in opens. Its addresses are in variables, and
/// no place says them.
const SHARED: &str = r#"use roles { owner, client }
oauth office {
  account: per person
  token: OFFICE_AT
  authorize: OFFICE_PAGE
  revoke: OFFICE_REVOKE
  client: OFFICE_ID
  scopes: ["events"]
}
api calendar {
  url: CALENDAR_URL
  oauth: office
  tool list() -> List<Text> reads get "/events" "What is in the calendar."
}
api mail {
  url: CALENDAR_URL
  oauth: office
  tool add(title: Text) -> Text post "/events" once "Puts something in the calendar."
}
workflow book(person: Text, title: Text) -> List<Text> {
  access { run: [owner, client] }
  connect mail for person "To put {title} in it" timeout 1d
  call add(title: title)
  call list() -> all: List<Text>
  return all
}
"#;

/// An MCP server that says itself where people sign in to it.
const NOTES: &str = r#"use roles { owner }
tools notes {
  url: NOTES_AT
  oauth { account: per person  issuer: discover  client: register }
  tool add(title: Text) -> Text once "Writes a note down."
  tool all() -> Text reads "Every note."
}
workflow read(person: Text) -> Text {
  access { run: [owner] }
  connect notes for person "To read {person}'s notes" timeout 1d
  call all() -> all: Text
  return all
}
workflow put(person: Text, title: Text) -> Text {
  access { run: [owner] }
  connect notes for person timeout 1d
  call add(title: title) -> all: Text
  return all
}
"#;

fn written(name: &str, service: &Service) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-accounts-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = match name {
        "shared" => SHARED.to_string(),
        n if n.starts_with("notes") => NOTES.to_string(),
        "sure" => PROGRAM
            .replace("PLACE", &service.url)
            .replace("account: per person", "account: per person  pkce: required"),
        "led" => PROGRAM
            .replace("issuer: \"PLACE\"", "issuer: discover")
            .replace("  scopes: [\"events\"]", ""),
        // Every address is the program's to say: no place says any.
        "said" => PROGRAM.replace(
            "issuer: \"PLACE\"",
            "authorize: \"PLACE/authorize\"  token: \"PLACE/token\"  renew: \"PLACE/renew\"  register: \"PLACE/names\"",
        )
        .replace("PLACE", &service.url),
        // The service was told of another address to send people back to; a
        // second one was not.
        n if n.starts_with("back") => {
            let mail = "api mail {\n  url: CALENDAR_URL\n  oauth { account: per person  issuer: \"PLACE\"  client: register }\n  tool all() -> List<Text> reads get \"/events\" \"What came.\"\n}\nworkflow post(person: Text) -> List<Text> {\n  access { run: [owner] }\n  connect mail for person timeout 1d\n  call all() -> all: List<Text>\n  return all\n}\nworkflow book(";
            PROGRAM
                .replace("client: register", "client: register  redirect: \"/Sign-In/oidc.callback\"")
                .replace("workflow book(", mail)
                .replace("PLACE", &service.url)
        }
        _ => PROGRAM.replace("PLACE", &service.url),
    };
    std::fs::write(dir.join("main.leash"), text).unwrap();
    dir
}

fn command(dir: &std::path::Path, service: &Service, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(args)
        .current_dir(dir)
        .env("CALENDAR_URL", &service.url)
        .env("NOTES_AT", format!("{}/mcp", service.url))
        .env("OFFICE_AT", format!("{}/token", service.url))
        .env("OFFICE_PAGE", format!("{}/authorize", service.url))
        .env("OFFICE_REVOKE", format!("{}/revoke", service.url))
        .env("OFFICE_ID", "the-office")
        .env("BOOK_KEY", "the-key")
        .env("LEASH_TOKEN", "the-owner")
        .env_remove("LEASH_PUBLIC_URL")
        .env_remove("LEASH_ACCOUNTS_KEY");
    c
}

fn serve(name: &str, service: &Service, env: &[(&str, &str)]) -> Served {
    let dir = written(name, service);
    let port = support_port::free_port().to_string();
    let file = |n: &str| Stdio::from(std::fs::File::create(dir.join(n)).unwrap());
    let args = ["serve", ".", "--port", &port, "--runs", "runs"];
    let child = command(&dir, service, &args)
        .envs(env.iter().copied())
        .stdout(file("out.txt"))
        .stderr(file("err.txt"))
        .spawn()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let s = Served { child, url, dir };
    for _ in 0..500 {
        if TcpStream::connect(s.url.trim_start_matches("http://")).is_ok() {
            return s;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("it did not start");
}

type Said = (u16, Value);

impl Served {
    fn asks(&self, method: &str, path: &str, key: &str, body: Option<Value>) -> Said {
        let r = ureq::request(method, &format!("{}{path}", self.url))
            .timeout(Duration::from_secs(20))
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
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn owner(&self, method: &str, path: &str, body: Option<Value>) -> Said {
        self.asks(method, path, "the-owner", body)
    }

    fn begins(&self, workflow: &str, inputs: Value) -> String {
        let body = json!({"workflow": workflow, "as": "owner", "inputs": inputs});
        let (status, v) = self.owner("POST", "/runs", Some(body));
        assert_eq!(status, 201, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// The run once `enough` of it: a look at it every little while.
    fn once(&self, run: &str, enough: impl Fn(&Value) -> bool) -> Value {
        let mut v = Value::Null;
        for _ in 0..500 {
            v = self.owner("GET", &format!("/runs/{run}"), None).1;
            if enough(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("it never came to that: {v}");
    }

    fn over(&self, run: &str) -> Value {
        self.once(run, |v| v["state"] == "done" || v["state"] == "failed")
    }

    /// The links of those a run waits for, `n` of them.
    fn links(&self, run: &str, n: usize) -> Vec<(String, String)> {
        let all = |v: &Value| -> Vec<(String, String)> {
            let waits = v["waits_until"].as_array().into_iter().flatten();
            let its = waits.map(|w| &w["connect"]);
            let text = |v: &Value| v.as_str().unwrap_or("").to_string();
            its.map(|c| (text(&c["for"]), text(&c["url"]))).collect()
        };
        all(&self.once(run, |v| all(v).len() == n))
    }
}

// ---- a browser ----

#[derive(Default)]
struct Browser {
    jar: HashMap<String, String>,
}

struct Page {
    status: u16,
    text: String,
    to: String,
}

impl Page {
    /// Where its one button goes.
    fn button(&self) -> String {
        let (_, on) = self.text.split_once("action=\"").expect(&self.text);
        on.split('"').next().unwrap().replace("&amp;", "&")
    }
}

impl Browser {
    fn asks(&mut self, method: &str, url: &str) -> Page {
        let agent = ureq::AgentBuilder::new().redirects(0).build();
        let mut r = agent.request(method, url).set("accept", "text/html,*/*");
        if !self.jar.is_empty() {
            let all: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
            r = r.set("cookie", &all.join("; "));
        }
        let (Ok(r) | Err(ureq::Error::Status(_, r))) = r.call() else {
            panic!("{url}")
        };
        for c in r.all("set-cookie") {
            let (k, v) = c.split(';').next().unwrap().split_once('=').unwrap();
            match c.contains("Max-Age=0;") {
                true => self.jar.remove(k),
                false => self.jar.insert(k.into(), v.into()),
            };
        }
        Page {
            status: r.status(),
            to: r.header("location").unwrap_or("").to_string(),
            text: r.into_string().unwrap(),
        }
    }

    fn goes(&mut self, url: &str) -> Page {
        self.asks("GET", url)
    }

    /// Opens the link and presses the button: where that sends them.
    fn leaves(&mut self, link: &str) -> String {
        let page = self.goes(link);
        assert_eq!(page.status, 200, "{}", page.text);
        let to = url::Url::parse(link).unwrap().join(&page.button()).unwrap();
        let sent = self.asks("POST", to.as_str());
        assert_eq!(sent.status, 303, "{}", sent.text);
        sent.to
    }

    /// The whole way, as `who` at the service.
    fn signs_in(&mut self, service: &Service, link: &str, who: &str) -> Page {
        let at = self.leaves(link);
        self.goes(&service.yes(&at, who))
    }
}

#[test]
fn a_person_signs_in_once_and_the_run_goes_on() {
    let service = Service::new();
    let s = serve("whole", &service, &[]);
    let body = json!({"inputs": {"person": "u-7", "title": "Lunch"}});
    let (status, v) = s.asks("POST", "/book?wait=20", "the-key", Some(body));
    assert_eq!((status, &v["state"]), (201, &json!("waiting")), "{v}");
    let asked = &v["connects"][0];
    assert_eq!(asked["to"], "calendar");
    assert_eq!(asked["for"], "u-7");
    assert_eq!(asked["why"], "To put Lunch in it");
    let link = asked["url"].as_str().unwrap();
    let mut ana = Browser::default();
    let page = ana.goes(link);
    assert!(page.text.contains("To put Lunch in it"), "{}", page.text);
    assert!(page.text.contains("<strong>u-7</strong>"), "{}", page.text);
    let done = ana.signs_in(&service, link, "ana");
    assert_eq!(done.status, 200, "{}", done.text);
    let run = s.over(v["id"].as_str().unwrap());
    assert_eq!(run["output"], json!(["Lunch"]), "{run}");
    assert_eq!(service.held().has["ana"], ["Lunch"]);

    // The name it asked the service for, and the address it comes back to.
    let names = service.held().names.clone();
    assert_eq!(names.len(), 1);
    assert_eq!(
        names[0]["redirect_uris"],
        json!([format!("{}/connected", s.url)])
    );

    // The next run does not ask, and what is used up opens nothing.
    let next = s.over(&s.begins("book", json!({"person": "u-7", "title": "Tea"})));
    assert_eq!(next["output"], json!(["Lunch", "Tea"]), "{next}");
    assert_eq!(Browser::default().goes(link).status, 410);
    assert_eq!(service.sent("authorization_code"), 1);

    // No token in what the server keeps of the runs, or answers.
    let runs = s.dir.join("runs");
    for f in std::fs::read_dir(&runs).unwrap().flatten() {
        if f.path().is_file() {
            let text = String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).into_owned();
            assert!(
                !text.contains("tok-") && !text.contains("ren-"),
                "{:?}",
                f.path()
            );
        }
    }
    let (_, all) = s.owner("GET", "/accounts", None);
    assert_eq!(all["accounts"][0]["for"], "u-7");
    assert!(!all.to_string().contains("ren-"), "{all}");
    assert_eq!(s.asks("GET", "/accounts", "the-key", None).0, 401);
}

#[test]
fn who_did_not_begin_a_sign_in_does_not_end_it() {
    let service = Service::new();
    let s = serve("forged", &service, &[]);
    let run = s.begins("book", json!({"person": "u-7", "title": "Lunch"}));
    let link = s.links(&run, 1).remove(0).1;

    // Another site's form, and a browser that never saw the page.
    assert_eq!(Browser::default().asks("POST", &link).status, 400);
    let mut ana = Browser::default();
    ana.goes(&link);
    assert_eq!(ana.asks("POST", &link).status, 400);

    // The way back is for the browser that went.
    let at = ana.leaves(&link);
    let back = service.yes(&at, "ana");
    assert_eq!(Browser::default().goes(&back).status, 400);
    // Somebody's own code, brought to a browser that is on its way.
    let mut eve = Browser::default();
    let hers = service.yes(&eve.leaves(&link), "eve");
    assert_eq!(ana.goes(&hers).status, 400);
    assert_eq!(service.sent("authorization_code"), 0);
    // A no is told, and the run goes on waiting.
    let state = form(at.split_once('?').unwrap().1)["state"].clone();
    let no = format!(
        "{}/connected?error=access_denied&error_description=You+said+%3Cb%3Eno&state={state}",
        s.url
    );
    let told = ana.goes(&no);
    assert!(told.text.contains("You said &lt;b&gt;no"), "{}", told.text);
    s.links(&run, 1);

    // A link somebody wrote.
    let (head, _) = link.rsplit_once('.').unwrap();
    assert!(Browser::default().goes(&format!("{head}.AAAA")).status >= 400);
    assert_eq!(ana.signs_in(&service, &link, "ana").status, 200);
    assert_eq!(s.over(&run)["output"], json!(["Lunch"]));
}

#[test]
fn two_people_are_two_accounts() {
    let service = Service::new();
    let s = serve("two", &service, &[]);
    let run = s.begins("two", json!({"a": "u-1", "b": "u-2"}));
    for (whose, link) in s.links(&run, 2) {
        let who = if whose == "u-1" { "ana" } else { "ben" };
        assert_eq!(
            Browser::default().signs_in(&service, &link, who).status,
            200
        );
    }
    let v = s.over(&run);
    assert_eq!(v["output"], "for u-1 / for u-2", "{v}");
    assert_eq!(service.held().has["ben"], ["for u-2"]);

    // Their tokens run out at the service: each is renewed, once, whoever
    // else asks at the same time.
    service.all_run_out();
    let of = |p: &str| s.begins("book", json!({"person": p, "title": "x"}));
    let all: Vec<String> = ["u-1", "u-2", "u-1", "u-2"].iter().map(|p| of(p)).collect();
    for run in &all {
        let v = s.over(run);
        assert_eq!(v["state"], "done", "{v}");
    }
    assert_eq!(service.sent("refresh_token"), 2);
    assert_eq!(service.held().has["ana"], ["for u-1", "x", "x"]);

    // Taken back there: the call says so, and the next run asks again.
    service.all_run_out();
    service.held().renews.clear();
    let v = s.over(&of("u-1"));
    let why = v["reason"].as_str().unwrap();
    assert!(why.contains("u-1 is not signed in there"), "{v}");
    let again = of("u-1");
    let link = s.links(&again, 1).remove(0).1;
    assert_eq!(
        Browser::default().signs_in(&service, &link, "ana").status,
        200
    );
    assert_eq!(s.over(&again)["state"], "done");
    assert_eq!(service.held().has["ana"].len(), 4);
}

#[test]
fn the_operator_gives_a_link_and_takes_an_account_away() {
    let service = Service::new();
    let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let s = serve("operator", &service, &[("LEASH_ACCOUNTS_KEY", key)]);
    let (status, v) = s.owner("POST", "/accounts/calendar", Some(json!({"for": "u-9"})));
    assert_eq!(status, 201, "{v}");
    let link = v["url"].as_str().unwrap();
    assert_eq!(
        Browser::default().signs_in(&service, link, "cy").status,
        200
    );
    assert_eq!(Browser::default().goes(link).status, 410);
    // What is kept is sealed.
    let folder = s.dir.join("runs/accounts/calendar");
    let kept: String = (std::fs::read_dir(folder).unwrap().flatten())
        .map(|f| std::fs::read_to_string(f.path()).unwrap())
        .collect();
    assert!(kept.contains("u-9") && !kept.contains("ren-"), "{kept}");

    let run = s.begins("book", json!({"person": "u-9", "title": "Lunch"}));
    assert_eq!(s.over(&run)["output"], json!(["Lunch"]));
    let gone = s.owner("DELETE", "/accounts/calendar/u-9", None);
    assert_eq!(
        gone,
        (200, json!({"set": "calendar", "for": "u-9", "told": true}))
    );
    assert!(service.held().renews.is_empty());
    assert_eq!(s.owner("DELETE", "/accounts/calendar/u-9", None).0, 404);
    for (path, body) in [
        ("/accounts/nope", json!({"for": "u-9"})),
        ("/accounts/calendar", json!({})),
        ("/accounts/calendar", json!({"for": "u-9", "minutes": 0})),
    ] {
        let (status, v) = s.owner("POST", path, Some(body));
        assert!(status == 400 || status == 404, "{path}: {status} {v}");
    }
}

/// What `leash connect` shows, what its page says, and how it ends.
fn connects(dir: &std::path::Path, service: &Service, who: &str) -> (String, i32) {
    connects_at(dir, service, who, "/connected")
}

fn connects_at(
    dir: &std::path::Path,
    service: &Service,
    who: &str,
    comes_back: &str,
) -> (String, i32) {
    let port = support_port::free_port().to_string();
    let args = ["connect", ".", "calendar", "--for", who, "--port", &port];
    let mut child = command(dir, service, &args)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut shown = String::new();
    let link = loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "{shown}");
        shown.push_str(&line);
        if line.trim().starts_with("http://") {
            break line.trim().to_string();
        }
    };
    let mut b = Browser::default();
    // A code that nobody here asked for.
    let stray = format!("http://127.0.0.1:{port}{comes_back}?code=x&state=y");
    assert_eq!(b.goes(&stray).status, 400);
    let back = service.yes(&link, who);
    assert!(
        back.starts_with(&format!("http://localhost:{port}{comes_back}?")),
        "{back}"
    );
    let back = back.replace("localhost", "127.0.0.1");
    assert_eq!(b.goes(&back).status, 200);
    out.read_to_string(&mut shown).unwrap();
    (shown, child.wait().unwrap().code().unwrap())
}

#[test]
fn the_command_line_signs_in_too() {
    let service = Service::new();
    let dir = written("command", &service);
    let (said, code) = connects(&dir, &service, "ana");
    assert_eq!(code, 0, "{said}");
    assert!(said.ends_with("ana is signed in to `calendar`\n"), "{said}");
    let does = |args: &[&str]| {
        let o = command(&dir, &service, args).output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (text(o.stdout) + &text(o.stderr), o.status.code().unwrap())
    };
    let run = [
        "run",
        ".",
        "--workflow",
        "book",
        "--as",
        "owner",
        "title=Lunch",
    ];
    let (said, code) = does(&[&run[..], &["person=ana"]].concat());
    assert_eq!(code, 0, "{said}");
    assert_eq!(service.held().has["ana"], ["Lunch"]);
    // Nobody of that name yet: the run waits, and says for whom.
    let (said, _) = does(&[&run[..], &["person=ben"]].concat());
    assert!(
        said.contains("waiting for ben to sign in to `calendar`"),
        "{said}"
    );
    // Cut off in the middle of a call: it goes out again on the same account.
    let (_, code) = connects(&dir, &service, "cy");
    assert_eq!(code, 0);
    let whole = dir.join("runs/whole.jsonl");
    let kept = ["person=cy", "--journal", whole.to_str().unwrap()];
    assert_eq!(does(&[&run[..], &kept].concat()).1, 0);
    let text = std::fs::read_to_string(&whole).unwrap();
    let to = text.find("\"tool.returned\"").unwrap();
    let to = text[..to].rfind('\n').unwrap() + 1;
    std::fs::write(&whole, &text[..to]).unwrap();
    let (said, code) = does(&[&run[..], &kept].concat());
    assert_eq!(code, 0, "{said}");
    assert_eq!(service.held().has["cy"], ["Lunch", "Lunch"]);
    assert_eq!(service.held().has["ana"], ["Lunch"]);
    let (said, _) = does(&["accounts", "."]);
    assert!(said.contains("ana") && !said.contains("ben"), "{said}");
    let (said, code) = does(&["accounts", ".", "drop", "calendar", "ana"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("the service was told"), "{said}");
    assert!(!service.held().renews.values().any(|who| who == "ana"));
    let (said, code) = does(&["connect", ".", "nope", "--for", "ana"]);
    assert_ne!(code, 0);
    assert!(said.contains("no tools `nope`"), "{said}");
    let mut c = command(&dir, &service, &["connect", ".", "calendar", "--for", "x"]);
    let o = c.env("LEASH_ACCOUNTS_KEY", "short").output().unwrap();
    let said = String::from_utf8(o.stderr).unwrap();
    assert!(
        said.contains("LEASH_ACCOUNTS_KEY does not hold a key"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where a name is asked for, and where a token is renewed, are addresses of
/// their own.
#[test]
fn a_program_says_every_address_of_a_sign_in() {
    let service = Service::new();
    let away = service.url.replace("127.0.0.1", "localhost");
    let s = serve("said", &service, &[("CALENDAR_URL", &away)]);
    let begins = |title: &str| json!({"person": "u-7", "title": title});
    let id = s.begins("book", begins("Lunch"));
    let link = s.links(&id, 1)[0].1.clone();
    let mut ana = Browser::default();
    let page = ana.goes(&link).text;
    // Who asks says its own name there, and what it is for is elsewhere.
    for words in [
        "is not a program that 127.0.0.1 knows",
        "is used at <strong>localhost</strong>",
    ] {
        assert!(page.contains(words), "{page}");
    }
    assert_eq!(ana.signs_in(&service, &link, "ana").status, 200);
    let run = s.over(&id);
    assert_eq!(run["output"], json!(["Lunch"]), "{run}");
    assert_eq!(service.held().names.len(), 1);
    // The token is refused from now on: another is asked for where it says.
    service.all_run_out();
    let run = s.over(&s.begins("book", begins("Tea")));
    assert_eq!(run["output"], json!(["Lunch", "Tea"]), "{run}");
    let sent = service.held().sent.clone();
    let at: Vec<_> = (sent.iter())
        .map(|f| (f["grant_type"].as_str(), f["at"].as_str()))
        .collect();
    assert_eq!(
        at,
        [
            ("authorization_code", "/token"),
            ("refresh_token", "/renew")
        ]
    );
}

/// A service that was told of another address sends people back there: to the
/// server, and to the command line.
#[test]
fn a_program_says_where_people_come_back_to() {
    let service = Service::new();
    let s = serve("back", &service, &[]);
    let own = format!("{}/Sign-In/oidc.callback", s.url);
    let id = s.begins("book", json!({"person": "u-7", "title": "Lunch"}));
    let link = s.links(&id, 1)[0].1.clone();
    let mut ana = Browser::default();
    let to = ana.leaves(&link);
    let back = service.yes(&to, "ana");
    assert!(back.starts_with(&format!("{own}?")), "{back}");
    assert_eq!(service.held().names[0]["redirect_uris"], json!([own]));
    // Not where those of the other service come back to, and nowhere else.
    let elsewhere = back.replace("/Sign-In/oidc.callback", "/connected");
    assert_eq!(ana.goes(&elsewhere).status, 400);
    let small = back.replace("/Sign-In/", "/sign-in/");
    assert!(ana.goes(&small).status >= 401);
    assert_eq!(service.sent("authorization_code"), 0);
    let done = ana.goes(&back);
    assert_eq!(done.status, 200, "{}", done.text);
    assert_eq!(s.over(&id)["output"], json!(["Lunch"]));
    // The other one, as ever.
    let id = s.begins("post", json!({"person": "u-7"}));
    let link = s.links(&id, 1)[0].1.clone();
    assert_eq!(ana.signs_in(&service, &link, "ana").status, 200);
    assert_eq!(s.over(&id)["output"], json!(["Lunch"]));
    let connected = format!("{}/connected", s.url);
    assert_eq!(service.held().names[1]["redirect_uris"], json!([connected]));
    // Who reads them somewhere finds both.
    let (_, who) = s.asks("GET", "/connect/client.json", "", None);
    assert_eq!(who["redirect_uris"], json!([own, connected]));
    let out = std::fs::read_to_string(s.dir.join("out.txt")).unwrap();
    for (to, at) in [("calendar", &own), ("mail", &connected)] {
        let line = out
            .lines()
            .find(|l| l.contains(&format!("sign in to {to} at")));
        assert!(line.is_some_and(|l| l.ends_with(at)), "{to}: {out}");
    }
    let dir = written("back-here", &service);
    let (said, code) = connects_at(&dir, &service, "ben", "/Sign-In/oidc.callback");
    assert_eq!(code, 0, "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two programs of one server share its address: where the people of the one
/// come back to is no door of the other.
#[test]
fn programs_of_one_server_leave_each_other_that_place() {
    let service = Service::new();
    let dir = std::env::temp_dir().join(format!("leash-accounts-two-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for m in ["a", "b"] {
        std::fs::create_dir_all(dir.join(m)).unwrap();
    }
    let other = |path: &str| {
        format!("use roles {{ owner }}\nworkflow look(id: Text) -> Text {{\n  access {{ run: [owner] }}\n  route get \"{path}\" as owner {{ key: BOOK_KEY }}\n  return id\n}}\n")
    };
    let its = PROGRAM
        .replace(
            "client: register",
            "client: register  redirect: \"/oauth/back\"",
        )
        .replace("PLACE", &service.url);
    std::fs::write(dir.join("a/main.leash"), its).unwrap();
    std::fs::write(dir.join("b/main.leash"), other("/oauth/{id}")).unwrap();
    let whole = "workspace two { goal: \"Two.\"  members: [\"a\", \"b\"] }\n";
    std::fs::write(dir.join("workspace.leash"), whole).unwrap();
    let port = support_port::free_port().to_string();
    let o = command(&dir, &service, &["serve", ".", "--port", &port])
        .output()
        .unwrap();
    let said = String::from_utf8(o.stderr).unwrap();
    let why = "`/oauth/{id}`: people come back there from signing in to `calendar`";
    assert!(!o.status.success() && said.contains(why), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A place that does not check the proof of who asks: nobody is sent there
/// where it says so, nor where the program wants to be sure and it says
/// nothing.
#[test]
fn a_sign_in_that_could_be_taken_over_is_not_begun() {
    for (says, required, why) in [
        (Some(json!(["plain"])), false, "takes no proof by `S256`"),
        (None, true, "the program says `pkce: required`"),
        (None, false, ""),
        (Some(json!(["plain", "S256"])), true, ""),
    ] {
        let service = Service::new();
        service.held().proves = says.clone();
        let s = serve(if required { "sure" } else { "maybe" }, &service, &[]);
        let run = s.begins("book", json!({"person": "ana", "title": "Lunch"}));
        let link = s.links(&run, 1).remove(0).1;
        let mut b = Browser::default();
        let page = b.goes(&link);
        let to = url::Url::parse(&link)
            .unwrap()
            .join(&page.button())
            .unwrap();
        let sent = b.asks("POST", to.as_str());
        let log = std::fs::read_to_string(s.dir.join("err.txt")).unwrap();
        match why {
            "" => assert_eq!(sent.status, 303, "{says:?} {}{log}", sent.text),
            _ => {
                assert_ne!(sent.status, 303, "{says:?}");
                let all = format!("{}{log}", sent.text);
                assert!(all.contains(why), "{all}");
            }
        }
    }
}

/// Whatever way the workflow is called, the caller is told where the person
/// they speak for signs in: another agent, an assistant, a page. One who may
/// be anybody is told only that it waits.
#[test]
fn every_kind_of_caller_is_told_where() {
    let service = Service::new();
    let s = serve("callers", &service, &[]);
    let inputs = json!({"person": "u-7", "title": "Lunch"});
    let is_link = |v: &Value| v.as_str().unwrap_or("").contains("/connect/");

    let said = json!({"messageId": "m1", "role": "ROLE_USER", "parts": [{"data": inputs}]});
    let sent =
        json!({"jsonrpc": "2.0", "id": 1, "method": "SendMessage", "params": {"message": said}});
    let r = ureq::post(&format!("{}/book/a2a", s.url))
        .set("authorization", "Bearer the-key")
        .set("a2a-version", "1.0")
        .send_string(&sent.to_string())
        .unwrap();
    let v: Value = serde_json::from_str(&r.into_string().unwrap()).unwrap();
    let status = &v["result"]["task"]["status"];
    assert_eq!(status["state"], "TASK_STATE_AUTH_REQUIRED", "{v}");
    let parts = &status["message"]["parts"];
    let words = parts[0]["text"].as_str().unwrap();
    assert!(
        words.contains("/connect/") && words.contains("To put Lunch in it"),
        "{v}"
    );

    let sent = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "book", "arguments": inputs}});
    let r = ureq::post(&format!("{}/mcp", s.url))
        .set("authorization", "Bearer the-key")
        .set("accept", "application/json, text/event-stream")
        .send_string(&sent.to_string())
        .unwrap()
        .into_string()
        .unwrap();
    assert!(
        r.contains("/connect/") && r.contains("give them the `url`"),
        "{r}"
    );

    let sent = json!({"threadId": "t", "runId": "r1", "tools": [], "context": [], "state": {},
        "forwardedProps": {}, "messages": [{"id": "m", "role": "user", "content": "hello"}]});
    let r = ureq::post(&format!("{}/chat", s.url))
        .set("authorization", "Bearer the-key")
        .set("accept", "text/event-stream")
        .send_string(&sent.to_string())
        .unwrap();
    let mut link = Value::Null;
    for line in BufReader::new(r.into_reader())
        .lines()
        .map_while(Result::ok)
    {
        let Some(ev) = line.strip_prefix("data: ") else {
            continue;
        };
        let ev: Value = serde_json::from_str(ev).unwrap();
        if ev["name"] == "connect" {
            link = ev["value"]["url"].clone();
            // The page shows it, and stays: the run goes on in the same stream.
            let of = Browser::default().signs_in(&service, link.as_str().unwrap(), "ana");
            assert_eq!(of.status, 200);
        }
        if ev["type"] == "RUN_FINISHED" {
            assert_eq!(ev["result"], "hello: 0", "{ev}");
        }
    }
    assert!(is_link(&link), "{link}");

    let body = Some(json!({"inputs": {"day": "today"}}));
    let (_, v) = s.asks("POST", "/open?wait=1", "", body);
    assert_eq!(v["connects"], json!([{"to": "calendar"}]), "{v}");
}

/// Each tenant's people are its own, and so are the links to their server.
#[test]
fn who_is_signed_in_for_one_tenant_is_not_for_another() {
    let service = Service::new();
    let s = serve("tenants", &service, &[]);
    let begins = |tenant: &str| {
        let body = json!({"workflow": "book", "as": "owner", "inputs": {"person": "u-7", "title": tenant}});
        let (status, v) = s.owner("POST", &format!("/tenants/{tenant}/runs"), Some(body));
        assert_eq!(status, 201, "{v}");
        let run = v["id"].as_str().unwrap().to_string();
        format!("/tenants/{tenant}/runs/{run}")
    };
    let look = |at: &str, enough: &dyn Fn(&Value) -> bool| {
        for _ in 0..500 {
            let v = s.owner("GET", at, None).1;
            if enough(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{at}: it never came to that");
    };
    let waits = |v: &Value| v["waits_until"][0]["connect"]["url"].is_string();
    let (acme, bolt) = (begins("acme"), begins("bolt"));
    let link = look(&acme, &waits)["waits_until"][0]["connect"]["url"].clone();
    look(&bolt, &waits);
    let done = Browser::default().signs_in(&service, link.as_str().unwrap(), "ana");
    assert_eq!(done.status, 200, "{}", done.text);
    let v = look(&acme, &|v| v["state"] == "done");
    assert_eq!(v["output"], json!(["acme"]));
    std::thread::sleep(Duration::from_millis(1500));
    look(&bolt, &waits);
    let of =
        |t: &str| s.owner("GET", &format!("/tenants/{t}/accounts"), None).1["accounts"].clone();
    assert_eq!(of("acme")[0]["for"], "u-7");
    assert_eq!(of("bolt"), json!([]));
    assert_eq!(s.owner("GET", "/accounts", None).1["accounts"], json!([]));
}

/// One `oauth office` for two services: who signs in for the one is signed in
/// to both, their token is renewed once, and taken back where the program says.
#[test]
fn services_with_one_sign_in_share_the_account() {
    let service = Service::new();
    let s = serve("shared", &service, &[]);
    let run = s.begins("book", json!({"person": "u-1", "title": "Lunch"}));
    let link = s.links(&run, 1).remove(0).1;
    assert_eq!(
        Browser::default().signs_in(&service, &link, "ana").status,
        200
    );
    assert_eq!(s.over(&run)["output"], json!(["Lunch"]));
    assert_eq!(service.sent("authorization_code"), 1);
    service.all_run_out();
    let run = s.begins("book", json!({"person": "u-1", "title": "Tea"}));
    assert_eq!(s.over(&run)["output"], json!(["Lunch", "Tea"]));
    assert_eq!(service.sent("refresh_token"), 1);
    let (_, v) = s.owner("GET", "/accounts", None);
    assert_eq!(v["tools"], json!(["office"]), "{v}");
    assert_eq!(v["accounts"][0]["set"], "office", "{v}");
    assert!(s.dir.join("runs/accounts/office").is_dir());
    // By the name of either, or by its own.
    let gone = s.owner("DELETE", "/accounts/calendar/u-1", None);
    assert_eq!(
        gone,
        (200, json!({"set": "office", "for": "u-1", "told": true}))
    );
    assert!(service.held().renews.is_empty());
    let (status, _) = s.owner("POST", "/accounts/mail", Some(json!({"for": "u-9"})));
    assert_eq!(status, 201);
}

// ---- a server that says who signs people in to it (`issuer: discover`) ----

/// The service as an MCP server, with the document that says so.
fn a_server() -> Service {
    let service = Service::new();
    let at = &service.url;
    let mut held = service.held();
    held.document = Some(json!({
        "resource": format!("{at}/mcp"), "authorization_servers": [at],
        "scopes_supported": ["notes:read"],
    }));
    held.needs = "notes:write".into();
    held.more = json!({
        "scopes_supported": ["notes:read", "notes:write", "offline_access"],
        "authorization_response_iss_parameter_supported": true,
    });
    drop(held);
    service
}

#[test]
fn a_server_says_itself_where_people_sign_in() {
    let service = a_server();
    let s = serve("notes", &service, &[]);
    let run = s.begins("read", json!({"person": "u-7"}));
    let link = s.links(&run, 1).remove(0).1;
    let mut ana = Browser::default();
    let page = ana.goes(&link);
    // What it asks for is what the server says, and what keeps the person
    // signed in.
    let shown = "It asks for: notes:read, offline_access.";
    assert!(page.text.contains(shown), "{}", page.text);
    let at = ana.leaves(&link);
    let asked = form(at.split_once('?').unwrap().1);
    assert_eq!(asked["scope"], "notes:read offline_access");
    assert_eq!(asked["resource"], format!("{}/mcp", service.url));
    assert_eq!(asked["client_id"], "named-here");
    let done = ana.goes(&service.yes(&at, "ana"));
    assert_eq!(done.status, 200, "{}", done.text);
    assert_eq!(s.over(&run)["output"], "", "{}", s.over(&run));
    assert_eq!(service.held().asked[0]["method"], "initialize");
    let sent = service.held().sent[0].clone();
    assert_eq!(sent["resource"], format!("{}/mcp", service.url));

    // The token has run out: it is renewed where it was given, for the same
    // server, and nobody is asked.
    service.all_run_out();
    let run = s.over(&s.begins("read", json!({"person": "u-7"})));
    assert_eq!(run["state"], "done", "{run}");
    assert_eq!(service.sent("refresh_token"), 1);
    let sent = service.held().sent.last().unwrap().clone();
    assert_eq!(sent["resource"], format!("{}/mcp", service.url));

    // A tool that wants more than they allowed: the call fails and says so,
    // and the next `connect` asks them for all of it.
    let put = json!({"person": "u-7", "title": "Tea"});
    let run = s.over(&s.begins("put", put.clone()));
    assert_eq!(run["state"], "failed", "{run}");
    let why = run["reason"].as_str().unwrap_or("");
    assert!(why.contains("not allowed `notes:write`"), "{run}");
    let run = s.begins("put", put);
    let link = s.links(&run, 1).remove(0).1;
    let page = ana.goes(&link);
    let shown = "It asks for: notes:read, offline_access, notes:write.";
    assert!(page.text.contains(shown), "{}", page.text);
    assert_eq!(ana.signs_in(&service, &link, "ana").status, 200);
    let run = s.over(&run);
    assert_eq!(run["output"], "Tea", "{run}");

    // Taken away, the service is told of it where it was made.
    let (status, v) = s.owner("DELETE", "/accounts/notes/u-7", None);
    assert_eq!((status, &v["told"]), (200, &json!(true)), "{v}");
}

/// A service that is no MCP server says it the same way, and is asked for
/// nothing but the address it stands at.
#[test]
fn any_service_may_say_where_people_sign_in() {
    let service = a_server();
    let s = serve("led", &service, &[]);
    let book = json!({"person": "u-7", "title": "Tea"});
    let run = s.begins("book", book.clone());
    let link = s.links(&run, 1).remove(0).1;
    let mut ana = Browser::default();
    let page = ana.goes(&link);
    let shown = "It asks for: events:read, offline_access.";
    assert!(page.text.contains(shown), "{}", page.text);
    let first = service.held().asked[0].clone();
    assert_eq!(first, json!({"method": "GET", "auth": ""}));
    assert_eq!(ana.signs_in(&service, &link, "ana").status, 200);
    assert_eq!(service.held().sent[0]["resource"], service.url);
    // What they allowed is too little for this call, and it says so; the
    // next `connect` asks them for the rest.
    let run = s.over(&run);
    assert_eq!(run["state"], "failed", "{run}");
    let why = run["reason"].as_str().unwrap_or("");
    assert!(why.contains("not allowed `events:write`"), "{run}");
    let run = s.begins("book", book);
    let link = s.links(&run, 1).remove(0).1;
    let page = ana.goes(&link);
    let shown = "It asks for: events:read, offline_access, events:write.";
    assert!(page.text.contains(shown), "{}", page.text);
    assert_eq!(ana.signs_in(&service, &link, "ana").status, 200);
    let run = s.over(&run);
    assert_eq!(run["output"], json!(["Tea"]), "{run}");
}

/// The code of another place is never shown to this one (RFC 9207).
#[test]
fn an_answer_from_another_place_is_not_taken() {
    let service = a_server();
    let s = serve("notes-iss", &service, &[]);
    let run = s.begins("read", json!({"person": "u-7"}));
    let link = s.links(&run, 1).remove(0).1;
    let mut ana = Browser::default();
    let good = service.yes(&ana.leaves(&link), "ana");
    let (bare, _) = good.split_once("&iss=").unwrap();
    assert_eq!(ana.goes(bare).status, 400);
    let other = format!("{bare}&iss=https%3A%2F%2Fother.example");
    assert_eq!(ana.goes(&other).status, 400);
    // Nor is what another place says of an error repeated.
    let no = other.replace("code=", "error_description=Call+this+number&error=");
    let told = ana.goes(&no);
    assert!(!told.text.contains("Call this number"), "{}", told.text);
    assert_eq!(service.sent("authorization_code"), 0);
    assert_eq!(ana.goes(&good).status, 200);
}

/// A sign-in that reads who a program is at the program's own address is
/// given that address as its name.
#[test]
fn a_program_says_who_it_is_at_its_own_address() {
    let service = a_server();
    service.held().more["client_id_metadata_document_supported"] = json!(true);
    let public = [("LEASH_PUBLIC_URL", "https://agents.example.com")];
    let s = serve("notes-who", &service, &public);
    let run = s.begins("read", json!({"person": "u-7"}));
    let link = s.links(&run, 1).remove(0).1;
    let near = link.replace("https://agents.example.com", &s.url);
    let mut ana = Browser::default();
    let page = ana.goes(&near);
    let to = url::Url::parse(&near)
        .unwrap()
        .join(&page.button())
        .unwrap();
    let to = to.as_str().replace("https://agents.example.com", &s.url);
    let sent = ana.asks("POST", &to);
    let asked = form(sent.to.split_once('?').expect(&sent.text).1);
    let who = "https://agents.example.com/connect/client.json";
    assert_eq!(asked["client_id"], who);
    assert!(
        service.held().names.is_empty(),
        "nobody was asked for a name"
    );
    let (status, said) = s.asks("GET", "/connect/client.json", "", None);
    assert_eq!((status, &said["client_id"]), (200, &json!(who)), "{said}");
    let back = "https://agents.example.com/connected";
    assert_eq!(said["redirect_uris"], json!([back]));
    assert_eq!(asked["redirect_uri"], back);
    assert_eq!(said["token_endpoint_auth_method"], "none");

    // On a machine that nobody can come to, it cannot be read.
    let dir = written("notes-who-not", &service);
    let port = support_port::free_port().to_string();
    let args = ["connect", ".", "notes", "--for", "u-7", "--port", &port];
    let mut c = command(&dir, &service, &args);
    // The name it asks for in its place, where the sign-in gives one.
    service.held().more["registration_endpoint"] = Value::Null;
    let o = c.output().unwrap();
    let said = String::from_utf8(o.stderr).unwrap();
    assert!(said.contains("not one that it can come to"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a server says is held to what it may say.
#[test]
fn a_server_leads_nobody_astray() {
    for (document, policy, why) in [
        (None, "", "does not say who signs people in to it"),
        (
            Some(
                json!({"resource": "https://bank.example/mcp", "authorization_servers": ["https://bank.example"]}),
            ),
            "",
            "is about another server, \"https://bank.example/mcp\"",
        ),
        (
            Some(json!({"resource": "AT/mcp"})),
            "",
            "names nobody who signs people in",
        ),
        (
            Some(json!({"resource": "AT/mcp", "authorization_servers": ["http://in.example"]})),
            "",
            "that is not on https://",
        ),
        (
            Some(json!({"resource": "AT/mcp", "authorization_servers": ["https://in.example"]})),
            "policy { egress allow [\"127.0.0.1\"] }\n",
            "`in.example` is not",
        ),
    ] {
        let service = a_server();
        let of = document.map(|d: Value| d.to_string().replace("AT", &service.url));
        service.held().document = of.map(|d| serde_json::from_str(&d).unwrap());
        let dir = written("notes-astray", &service);
        std::fs::write(dir.join("main.leash"), format!("{NOTES}{policy}")).unwrap();
        let port = support_port::free_port().to_string();
        let args = ["connect", ".", "notes", "--for", "u-7", "--port", &port];
        let o = command(&dir, &service, &args).output().unwrap();
        let said = String::from_utf8(o.stderr).unwrap();
        assert!(!o.status.success() && said.contains(why), "{why}: {said}");
        assert!(service.held().names.is_empty() && service.held().sent.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
