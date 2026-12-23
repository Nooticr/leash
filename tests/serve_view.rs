//! `leash serve --view yes`: the page to look at runs. It gives a browser no
//! way in that the server's own rules do not: off unless asked for, the token
//! asked for all the same, and a page of any other address still refused.
//!
//! What the page does once open is played in a real browser by
//! `tests/view_page.js` (`the_page_in_a_browser`, below).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const PROGRAM: &str = r#"
use roles { owner, clerk }

workflow main(who: Text = "x") -> Text {
  access { run: [owner, clerk]  watch: [owner, clerk]  decide: [owner] }
  ask owner -> ok: Approval { label: "Go on?"  show: who }
  return who
}

workflow hello(who: Text = "x") -> Text {
  access { run: [owner, clerk]  watch: [owner]  decide: [owner] }
  return "hello {who}"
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

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-view-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (path, text) in files {
        let p = d.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

/// The command as a person gives it: the settings are the process's, so each
/// server of these tests is one of its own.
fn leash(program: &PathBuf, port: u16, more: &[&str], token: Option<&str>) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.arg("serve")
        .arg(program)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(program.join("runs"))
        .args(more)
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_TOKEN_PREVIOUS")
        .env_remove("LEASH_OPEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(t) = token {
        c.env("LEASH_TOKEN", t);
    }
    c
}

fn serve(program: &PathBuf, more: &[&str], token: Option<&str>) -> Served {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = leash(program, port, more, token).spawn().unwrap();
    let served = Served { child, port };
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return served;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the server never listened on {port}");
}

impl Served {
    /// One call, its headers written as given: a browser's `Host` and
    /// `Origin` are what is tried here. Its status, its headers, its body.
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

    fn get(&self, path: &str) -> Answer {
        self.call("GET", path, &[], "")
    }

    /// Begins a run as a page at `origin` would, the browser having sent it
    /// to `host`.
    fn begin(&self, host: &str, origin: &str, site: Option<&str>) -> u16 {
        let mut headers = vec![("host", host), ("origin", origin)];
        if let Some(s) = site {
            headers.push(("sec-fetch-site", s));
        }
        let body = r#"{"workflow": "hello", "as": "owner"}"#;
        self.call("POST", "/runs", &headers, body).status
    }
}

struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

#[test]
fn there_is_no_page_unless_it_is_asked_for() {
    let p = folder("off", &[("main.leash", PROGRAM)]);
    let s = serve(&p, &[], None);
    let r = s.get("/view");
    assert_eq!(r.status, 404, "{}", r.body);
    assert!(r.body.contains("--view yes"), "{}", r.body);
    assert_eq!(s.get("/view/view.js").status, 404);
    // And a page in a browser is refused, its own address or not.
    let here = format!("127.0.0.1:{}", s.port);
    let own = format!("http://{here}");
    assert_eq!(s.begin(&here, &own, Some("same-origin")), 401);
}

#[test]
fn the_page_may_run_its_own_script_and_be_framed_by_no_one() {
    let p = folder("on", &[("main.leash", PROGRAM)]);
    let s = serve(&p, &["--view", "yes"], None);
    let r = s.get("/view");
    assert_eq!(r.status, 200);
    assert!(r.body.contains("data-server=\"program\""), "{}", r.body);
    for (path, kind) in [
        ("/view", "text/html"),
        ("/view/view.css", "text/css"),
        ("/view/view.js", "text/javascript"),
    ] {
        let r = s.get(path);
        assert_eq!(r.status, 200, "{path}");
        assert!(
            r.head.contains(&format!("content-type: {kind}")),
            "{}",
            r.head
        );
        for held in [
            "default-src 'none'; script-src 'self'; style-src 'self';",
            "frame-ancestors 'none'",
            "require-trusted-types-for 'script'",
            "x-content-type-options: nosniff",
            "referrer-policy: no-referrer",
            "cache-control: no-store",
        ] {
            assert!(r.head.contains(held), "{path}: no {held} in {}", r.head);
        }
    }
    // Its files are found from `/view`: with a stroke more they would not be.
    let r = s.get("/view/");
    assert_eq!(r.status, 308);
    assert!(r.head.contains("location: ../view"), "{}", r.head);
    assert_eq!(s.get("/view/other.js").status, 404);
}

/// What a run holds is set as text and never as markup, so nothing in the
/// page's script may be able to make markup of a text.
#[test]
fn the_page_never_makes_markup_of_a_text() {
    let js = include_str!("../src/page/view.js");
    for way in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "createContextualFragment",
        "document.write",
        "DOMParser",
        "srcdoc",
        "eval(",
        "new Function",
    ] {
        assert!(!js.contains(way), "the page's script uses `{way}`");
    }
    let html = include_str!("../src/page/index.html");
    assert!(!html.contains("<script>") && !html.contains(" onload"));
    assert!(
        !html.contains("http"),
        "the page asks for nothing elsewhere"
    );
}

#[test]
fn with_no_token_only_the_page_of_this_address_may_call() {
    let p = folder("origin", &[("main.leash", PROGRAM)]);
    let s = serve(&p, &["--view", "yes"], None);
    let here = format!("127.0.0.1:{}", s.port);
    let local = format!("localhost:{}", s.port);
    let own = format!("http://{here}");
    assert_eq!(s.begin(&here, &own, Some("same-origin")), 201);
    assert_eq!(s.begin(&here, &own, None), 201, "a browser that says less");
    assert_eq!(
        s.begin(&local, &format!("http://{local}"), Some("same-origin")),
        201
    );
    // Another program's page on this machine, a page of the internet, a page
    // in a sandbox, and a page whose browser says it is of another site.
    for (origin, site) in [
        ("http://127.0.0.1:3000", Some("same-site")),
        ("http://127.0.0.1", None),
        ("https://evil.example", Some("cross-site")),
        ("https://evil.example", None),
        ("null", None),
        ("", None),
        (own.as_str(), Some("cross-site")),
        (own.as_str(), Some("same-site")),
    ] {
        assert_eq!(s.begin(&here, origin, site), 401, "{origin} {site:?}");
    }
    // A site that points a name of its own at this machine: the browser takes
    // its page and this server for one address.
    let named = format!("evil.example:{}", s.port);
    assert_eq!(
        s.begin(&named, &format!("http://{named}"), Some("same-origin")),
        401
    );
    let r = s.call("GET", "/runs?as=owner", &[("host", &named)], "");
    assert_eq!(r.status, 401);
}

/// Beyond this machine and open to all, a name is still not enough: it may be
/// anybody's, pointed here.
#[test]
fn an_open_server_takes_its_page_by_address_and_not_by_name() {
    let p = folder("open", &[("main.leash", PROGRAM)]);
    let s = serve(
        &p,
        &["--view", "yes", "--host", "0.0.0.0", "--open", "yes"],
        None,
    );
    let at = format!("10.1.2.3:{}", s.port);
    assert_eq!(s.begin(&at, &format!("http://{at}"), None), 201);
    let named = format!("evil.example:{}", s.port);
    assert_eq!(
        s.begin(&named, &format!("http://{named}"), Some("same-origin")),
        401
    );
}

#[test]
fn a_token_is_asked_of_the_page_as_of_anyone() {
    let p = folder("token", &[("main.leash", PROGRAM)]);
    let s = serve(&p, &["--view", "yes"], Some("s3cret"));
    let r = s.get("/view");
    assert_eq!(r.status, 200);
    assert!(!r.body.contains("s3cret"));
    let here = format!("127.0.0.1:{}", s.port);
    let own = format!("http://{here}");
    assert_eq!(s.begin(&here, &own, Some("same-origin")), 401);
    assert_eq!(s.get("/runs?as=owner").status, 401);
    let r = s.call(
        "GET",
        "/workflows",
        &[("authorization", "Bearer s3cret"), ("origin", &own)],
        "",
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["roles"], serde_json::json!(["owner", "clerk"]));
}

/// A server with a door to the outside and no token keeps its own routes to
/// its machine: the page of that machine is let in, what a proxy passes on is
/// not.
#[test]
fn a_program_with_a_door_lets_in_the_page_of_its_own_machine() {
    let with_door = PROGRAM.replace(
        "workflow hello(who: Text = \"x\") -> Text {",
        "workflow hello(who: Text = \"x\") -> Text {\n  expose \"/hello\" as clerk { open: yes }",
    );
    let p = folder("door", &[("main.leash", &with_door)]);
    let check = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("check")
        .arg(&p)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stdout)
    );
    let s = serve(&p, &["--view", "yes"], None);
    let here = format!("127.0.0.1:{}", s.port);
    let own = format!("http://{here}");
    assert_eq!(s.begin(&here, &own, Some("same-origin")), 201);
    assert_eq!(s.begin(&here, "https://evil.example", None), 401);
    let passed_on = [
        ("host", here.as_str()),
        ("origin", own.as_str()),
        ("x-forwarded-for", "9.9.9.9"),
    ];
    let body = r#"{"workflow": "hello", "as": "owner"}"#;
    assert_eq!(s.call("POST", "/runs", &passed_on, body).status, 401);
}

#[test]
fn a_door_where_the_page_would_be_is_said_at_the_start() {
    let with_door = PROGRAM.replace(
        "workflow hello(who: Text = \"x\") -> Text {",
        "workflow hello(who: Text = \"x\") -> Text {\n  expose \"/view\" as clerk { open: yes }",
    );
    let p = folder("taken", &[("main.leash", &with_door)]);
    let out = leash(&p, 1, &["--view", "yes"], None)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success());
    assert!(
        said.contains("workflow `hello` is exposed at \"/view\""),
        "{said}"
    );
}

#[test]
fn a_workspace_has_one_page_for_its_members() {
    let p = folder(
        "ws",
        &[
            (
                "workspace.leash",
                "workspace shop { members: [\"desk\", \"store\"] }\n",
            ),
            ("desk/main.leash", PROGRAM),
            ("store/main.leash", PROGRAM),
        ],
    );
    let s = serve(&p, &["--view", "yes"], None);
    let r = s.get("/view");
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(r.body.contains("data-server=\"workspace\""), "{}", r.body);
    assert_eq!(s.get("/view/view.js").status, 200);
    let r = s.get("/members/desk/workflows");
    assert_eq!(r.json()["roles"], serde_json::json!(["owner", "clerk"]));
    let here = format!("127.0.0.1:{}", s.port);
    let from_page = [
        ("host", here.as_str()),
        ("origin", &format!("http://{here}")),
        ("sec-fetch-site", "same-origin"),
    ];
    let body = r#"{"workflow": "hello", "as": "owner"}"#;
    let r = s.call("POST", "/members/desk/runs", &from_page, body);
    assert_eq!(r.status, 201, "{}", r.body);
}

/// `?last=N`: the runs written to last, in the order they have without it,
/// and of the state asked for.
#[test]
fn the_last_runs_are_asked_for_by_how_many() {
    let p = folder("last", &[("main.leash", PROGRAM)]);
    let s = serve(&p, &[], None);
    let mut ids = vec![];
    for name in ["main", "hello", "main", "hello", "hello"] {
        let body = format!(r#"{{"workflow": "{name}", "as": "owner"}}"#);
        let r = s.call("POST", "/runs", &[], &body);
        ids.push(r.json()["id"].as_str().unwrap().to_string());
        std::thread::sleep(Duration::from_millis(400));
    }
    let list = |query: &str| -> Vec<String> {
        let r = s.get(&format!("/runs?as=owner{query}"));
        assert_eq!(r.status, 200, "{}", r.body);
        r.json()["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(list(""), ids);
    assert_eq!(list("&last=2"), ids[3..]);
    assert_eq!(list("&last=1&state=waiting"), ids[2..3]);
    assert_eq!(
        list("&last=9&state=waiting"),
        [&ids[0..1], &ids[2..3]].concat()
    );
    // An answer is the last thing written, whenever its run began.
    let r = s.call(
        "POST",
        &format!("/runs/{}/answers", ids[0]),
        &[],
        r#"{"ask": "1.1", "answer": "approve", "as": "owner"}"#,
    );
    assert_eq!(r.status, 200, "{}", r.body);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(list("&last=1"), ids[0..1]);
    for bad in ["0", "x", "-1", ""] {
        assert_eq!(
            s.get(&format!("/runs?as=owner&last={bad}")).status,
            400,
            "{bad}"
        );
    }
}

/// The page itself, in a browser: `node tests/view_page.js <leash>`.
#[test]
#[ignore = "needs Node and Playwright with a Chromium"]
fn the_page_in_a_browser() {
    let out = Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/view_page.js"))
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
