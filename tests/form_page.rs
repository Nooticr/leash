//! `expose "/order" as client { page: yes }`: a page for people at the path of
//! an exposed workflow. What the server sends, to whom, and what the form is
//! drawn from. The page itself is tried by `tests/form_page.js`
//! (`the_form_in_a_browser`, below).

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const SHOP: &str = r#"
use roles { owner, client }

type Size = "small" | "large"
type Address { street: Text  city: Text  floor: Int? }
type Line {
  /// Where it is sold
  page: Url
  count: Int
}

workflow order(
  /// What you would like
  what: Text,
  size: Size = "small",      /// how much of it
  days: Int = -1,
  lines: List<Line> = [],
  limit: Money?,
) -> Text {
  label: "Order something"
  expose "/shop/order" as client { describe: "Takes an order"  open: yes  page: yes }
  expose "/shop/member" as client { key: MEMBER_KEY  page: yes }
  expose "/shop/plain" as client { open: yes }
  access { run: [owner, client]  decide: [owner, client] }
  ask client -> to: Address { label: "Where to?" }
  ask client -> how: Size { label: "How big a box?" }
  return "{what} to {to.city}, {how}"
}
"#;

struct Served {
    child: Child,
    port: u16,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

fn serve(name: &str, public: Option<&str>) -> Served {
    let dir: PathBuf = std::env::temp_dir()
        .join(format!("leash-form-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), SHOP).unwrap();
    let port = support_port::free_port();
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.arg("serve")
        .arg(&dir)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(dir.join("runs"))
        .env("MEMBER_KEY", "a-members-key")
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_PUBLIC_URL")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(url) = public {
        c.env("LEASH_PUBLIC_URL", url);
    }
    let served = Served {
        child: c.spawn().unwrap(),
        port,
    };
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return served;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the server never listened on {port}");
}

impl Served {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nconnection: close\r\n");
        if !headers.iter().any(|(k, _)| *k == "host") {
            head.push_str(&format!("host: 127.0.0.1:{}\r\n", self.port));
        }
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!("content-length: {}\r\n\r\n{body}", body.len()));
        s.write_all(head.as_bytes()).unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        Answer {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head: head.to_ascii_lowercase(),
            body: body.to_string(),
        }
    }
    fn post(&self, path: &str, headers: &[(&str, &str)]) -> Answer {
        let body = json!({"inputs": {"what": "a lamp", "limit": null}}).to_string();
        self.call("POST", path, headers, &body)
    }
}

const BROWSER: (&str, &str) = (
    "accept",
    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
);

/// One address: a person's browser is given the page, a program the card.
#[test]
fn a_browser_is_given_the_page_and_a_program_the_card() {
    let s = serve("one-address", None);
    let page = s.call("GET", "/shop/order", &[BROWSER], "");
    assert_eq!(page.status, 200);
    assert!(
        page.head.contains("content-type: text/html"),
        "{}",
        page.head
    );
    assert!(page.head.contains("vary: accept"), "{}", page.head);
    assert!(page.head.contains("default-src 'none'"), "{}", page.head);
    assert!(
        page.head.contains("frame-ancestors 'none'"),
        "{}",
        page.head
    );
    // It says nothing of the program, and finds its parts from beside it.
    assert!(!page.body.contains("Order something"), "{}", page.body);
    assert!(page.body.contains("src=\"order/page.js\""), "{}", page.body);
    for (part, kind) in [("page.js", "text/javascript"), ("page.css", "text/css")] {
        let r = s.call("GET", &format!("/shop/order/{part}"), &[], "");
        assert_eq!(r.status, 200, "{part}");
        assert!(
            r.head.contains(&format!("content-type: {kind}")),
            "{}",
            r.head
        );
    }
    let r = s.call("GET", "/shop/order/", &[BROWSER], "");
    assert_eq!(r.status, 308);
    assert!(r.head.contains("location: ../order"), "{}", r.head);
    // Programs, and whoever does not say what they read.
    for accept in ["*/*", "application/json"] {
        let r = s.call("GET", "/shop/order", &[("accept", accept)], "");
        assert_eq!(r.json()["calls"]["page"]["path"], "/shop/order", "{accept}");
    }
    assert_eq!(
        s.call("GET", "/shop/order", &[], "").json()["name"],
        "shop_order"
    );
    // The page of one with a key is given before the key is; its card is not.
    assert_eq!(s.call("GET", "/shop/member", &[BROWSER], "").status, 200);
    assert_eq!(s.call("GET", "/shop/member", &[], "").status, 401);
    // One that does not say it has no page.
    let r = s.call("GET", "/shop/plain", &[BROWSER], "");
    assert!(r.head.contains("application/json"), "{}", r.head);
    assert!(r.json()["calls"]["page"].is_null());
    assert_eq!(s.call("GET", "/shop/plain/page.js", &[], "").status, 404);
}

/// What the form is drawn from: the words the program has for each input, and
/// what it is when nothing is said. Any caller reads them.
#[test]
fn the_card_says_what_an_input_is_for_and_what_it_starts_as() {
    let s = serve("card", None);
    let card = s.call("GET", "/shop/order", &[], "").json();
    assert_eq!(card["title"], "Order something");
    assert_eq!(card["describe"], "Takes an order");
    let of = &card["input"]["properties"];
    assert_eq!(of["what"]["description"], "What you would like");
    assert!(of["what"]["default"].is_null());
    assert_eq!(of["size"]["description"], "how much of it");
    assert_eq!(of["size"]["default"], "small");
    assert_eq!(of["days"]["default"], -1);
    assert_eq!(of["lines"]["default"], json!([]));
    // Beside what is said of every address.
    assert_eq!(
        of["lines"]["items"]["properties"]["page"]["description"],
        "Where it is sold (an http(s) URL)"
    );
    assert_eq!(card["input"]["required"], json!(["what", "limit"]));

    // A question says the form of its answer.
    let run = s.post("/shop/order", &[]).json();
    let id = run["id"].as_str().unwrap().to_string();
    let asks = |n: usize| {
        for _ in 0..200 {
            let v = s
                .call("GET", &format!("/shop/order/runs/{id}"), &[], "")
                .json();
            if v["asks"][0]["ask"]
                .as_str()
                .is_some_and(|a| a.ends_with(&n.to_string()))
            {
                return v["asks"][0].clone();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("it never asked question {n}");
    };
    let q = asks(1);
    assert_eq!(q["schema"]["properties"]["city"]["type"], "string", "{q}");
    assert_eq!(q["schema"]["required"], json!(["street", "city"]));
    let body = json!({"ask": q["ask"], "n": q["n"], "answer": "provide", "value": {"street": "1 Main Street", "city": "Lyon"}});
    let r = s.call(
        "POST",
        &format!("/shop/order/runs/{id}/answers"),
        &[],
        &body.to_string(),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(asks(2)["schema"]["enum"], json!(["small", "large"]));
}

/// Its own page may call it, and no other.
#[test]
fn only_its_own_page_may_call_it() {
    let s = serve("origins", Some("https://shop.example.com/"));
    let here = format!("http://127.0.0.1:{}", s.port);
    let named = format!("http://localhost:{}", s.port);
    let local = format!("localhost:{}", s.port);
    let same = ("sec-fetch-site", "same-origin");
    // From the address in figures, `localhost`, and the one it is said to be at.
    assert_eq!(
        s.post("/shop/order", &[("origin", &here), same]).status,
        201
    );
    let r = s.post("/shop/order", &[("host", &local), ("origin", &named), same]);
    assert_eq!(r.status, 201, "{}", r.body);
    let r = s.post(
        "/shop/order",
        &[
            ("host", "10.0.0.7:7700"),
            ("origin", "https://shop.example.com"),
            same,
        ],
    );
    assert_eq!(r.status, 201, "{}", r.body);
    // Another site's page; its own path without a page; and a site that points
    // its own name at this machine, which "comes from the same address".
    for (path, headers) in [
        (
            "/shop/order",
            vec![
                ("origin", "https://evil.example"),
                ("sec-fetch-site", "cross-site"),
            ],
        ),
        (
            "/shop/order",
            vec![("origin", here.as_str()), ("sec-fetch-site", "cross-site")],
        ),
        ("/shop/plain", vec![("origin", here.as_str()), same]),
        (
            "/shop/order",
            vec![
                ("host", "evil.example"),
                ("origin", "http://evil.example"),
                same,
            ],
        ),
    ] {
        let r = s.post(path, &headers);
        assert_eq!(r.status, 403, "{path} {headers:?}: {}", r.body);
    }
    // Whoever runs the server at a name it was not told of reads what to do.
    let r = s.post(
        "/shop/order",
        &[
            ("host", "tea.example.org"),
            ("origin", "https://tea.example.org"),
            same,
        ],
    );
    assert!(
        r.body.contains("LEASH_PUBLIC_URL=https://tea.example.org"),
        "{}",
        r.body
    );
    // Where a key is asked for, a page at another name has none to give.
    let mine = [
        ("host", "tea.example.org"),
        ("origin", "https://tea.example.org"),
        same,
    ];
    assert_eq!(s.post("/shop/member", &mine).status, 401);
    let with = [
        mine[0],
        mine[1],
        mine[2],
        ("authorization", "Bearer a-members-key"),
    ];
    assert_eq!(s.post("/shop/member", &with).status, 201);
}

#[test]
fn a_page_is_yes_or_no() {
    let refused = |page: &str| {
        let src = format!(
            "use roles {{ owner, client }}\nworkflow a() -> Text {{\n  expose \"/a\" as client {{ open: yes  {page} }}\n  access {{ run: [owner, client] }}\n  return \"x\"\n}}\n"
        );
        Program::parse(&src).err().map(|e| e.join("\n"))
    };
    assert_eq!(refused("page: yes"), None);
    assert_eq!(refused("page: no"), None);
    let why = refused("page: \"/form\"").unwrap();
    assert!(why.contains("`page` is `yes`, `no` or `chat`"), "{why}");
}

#[test]
fn a_page_to_talk_on_is_told_what_was_said_before() {
    let talk = |inputs: &str| {
        format!(
            "use roles {{ owner, client }}\ntype Side = \"user\" | \"assistant\"\ntype Line {{ role: Side  text: Text }}\ntype Turn {{ user: Text  assistant: Text }}\nworkflow a({inputs}) -> Text {{\n  expose \"/a\" as client {{ open: yes  page: chat }}\n  access {{ run: [owner, client] }}\n  return \"x\"\n}}\n"
        )
    };
    let hears = |inputs: &str| {
        let p = Program::parse(&talk(inputs)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let (w, e) = leash::endpoint::all(&p.file).remove(0);
        leash::endpoint::card(&p.file, w, e, "plan")["chat"].clone()
    };
    assert_eq!(
        hears("style: Text = \"\", asked: Text, thread: Text"),
        json!({"message": "asked", "thread": "thread", "talk": null})
    );
    assert_eq!(
        hears("said: Text = \"\", before: List<Turn> = []"),
        json!({"message": "said", "thread": null, "talk": {"name": "before", "by_role": false}})
    );
    assert_eq!(
        hears("said: Text, before: List<Line> = []")["talk"]["by_role"],
        true
    );
    // What the page says before anything is said.
    let opens = |of: &str| {
        let src =
            talk("said: Text, thread: Text").replace("page: chat", &format!("page: chat {of}"));
        Program::parse(&src).map(|p| {
            let (w, e) = leash::endpoint::all(&p.file).remove(0);
            leash::endpoint::card(&p.file, w, e, "plan")["chat"].clone()
        })
    };
    assert_eq!(
        opens(r#"{ hello: "Hello."  try: ["One?", "Two?"]  placeholder: "Ask" }"#).unwrap(),
        json!({"message": "said", "thread": "thread", "talk": null, "hello": "Hello.",
            "try": ["One?", "Two?"], "placeholder": "Ask"})
    );
    for (of, why) in [
        ("{ title: \"x\" }", "Its title is the workflow's `label`"),
        ("{ hello: \" \" }", "`hello` is empty"),
        ("{ try: [] }", "`try` is empty"),
    ] {
        let said = opens(of).err().unwrap().join("\n");
        assert!(said.contains(why), "{said}");
    }
    let refused = |inputs: &str| Program::parse(&talk(inputs)).err().unwrap().join("\n");
    let why = refused("asked: Text");
    assert!(
        why.contains("tells it what was said before: `thread: Text`"),
        "{why}"
    );
    let why = refused("n: Int, thread: Text");
    assert!(why.contains("takes what the person says"), "{why}");
}

/// The page itself, in a browser: `node tests/form_page.js <leash>`.
#[test]
#[ignore = "needs Node and Playwright with a Chromium"]
fn the_form_in_a_browser() {
    let out = Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/form_page.js"))
        .arg(env!("CARGO_BIN_EXE_leash"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
