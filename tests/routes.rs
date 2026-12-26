//! `route`: a workflow at a plain address of the web. What its path, its
//! query, a form or a body gives it, and how what it returns is sent.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::net::TcpStream;
use std::time::Duration;

const SITE: &str = r##"use roles { owner, visitor, till }

type Order { id: Text, items: List<Text>, paid: Bool }
type Size = "small" | "large"
type Bought { what: Text, count: Int, gift: Bool? }
type Payment { order: Text, cents: Int }

policy { egress allow ["pay.example.com"] }

fn page(title: Text, inside: Text) -> Text = "<!doctype html><title>{title.escape_html}</title>{inside}"

workflow interview(session_id: Text, lang: Text = "en") -> HttpReply {
  route get "/interview/{session_id}" as visitor { open: yes  reply: html  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  if session_id == "gone" {
    return HttpReply { status: 404  body: page("Gone", "<p>No such interview.</p>") }
  }
  let said = "# Hello {session_id}\n\nIn *{lang}*, <b>please</b>."
  return HttpReply { status: 200  body: page(session_id, "{said.to_html}<form method=post><input name=name></form>") }
}

workflow answered(session_id: Text, name: Text, age: Int = 0, likes: List<Size> = [], agreed: Bool = false) -> HttpReply {
  route post "/interview/{session_id}" as visitor { open: yes  reply: html  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  if name == "far" {
    return HttpReply { status: 303  body: ""  location: "https://evil.example/x" }
  }
  if name == "pay" {
    return HttpReply { status: 303  body: ""  location: "https://pay.example.com/x" }
  }
  if name == "odd" {
    return HttpReply { status: 42  body: "" }
  }
  return HttpReply { status: 303  body: "{name} {age} {likes.join("+")} {agreed}"  location: "/interview/{session_id}" }
}

workflow front() -> Text {
  route get "/" as visitor { open: yes  reply: html  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  return page("Front", "<p>Come in</p>")
}

workflow newest() -> Text {
  route get "/interview/new" as visitor { open: yes  reply: text  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  return "a new one"
}

workflow paid(shop: Text, payment: Json) -> Payment {
  route post "/shops/{shop}/payments" as till { key: ROUTES_TEST_KEY  body: payment }
  access { run: [till, owner]  decide: [owner] }
  let order = payment.at("order")?.text ?? ""
  ensure order != "" else "the payment names no order"
  return Payment { order: "{shop}/{order}", cents: payment.at("cents")?.int ?? 0 }
}

workflow total(size: Size, count: Int, note: Text?) -> Int {
  route get "/total" as visitor { open: yes  limit: 1000 per minute  origins: ["https://app.example.com"] }
  route put "/total/{count}" as visitor { open: yes  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  return count * (if size == "large" { 2 } else { 1 })
}

workflow bought(id: Text, order: Bought) -> Bought {
  route post "/orders/{id}" as visitor { open: yes  body: order  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  return order
}

workflow made(ok: Bool = true) -> HttpReply {
  route get "/made" as visitor { open: yes  reply: json  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  return HttpReply { status: 201  body: { ok: ok }.to_json }
}

workflow named(word: Text) -> HttpReply {
  route get "/named/{word}" as visitor { open: yes  reply: json  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  return HttpReply { status: 200  body: word }
}

workflow whose(browser: Text?, times: Int = 1, lang: Text) -> Text {
  route get "/whose" as visitor {
    open: yes  reply: text  limit: 1000 per minute
    headers: { browser: "X-Client", times: "X-Times", lang: "Accept-Language" }
  }
  route post "/whose" as visitor { open: yes  reply: text  limit: 1000 per minute  headers: { browser: "X-Browser" } }
  access { run: [visitor, owner]  decide: [owner] }
  return "{browser ?? "none"} {times} {lang}"
}

api stock { url: "https://pay.example.com"  tool left(id: Text) -> Text get "/left/{id}" "What is left." }

workflow taken(name: Text) -> Text {
  route get "/taken/{name}" as visitor { open: yes  reply: json  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  match name {
    "ana" => { fail Failure { kind: "other"  reason: "the name is taken", status: 409 } }
    "odd" => { fail Failure { kind: "other"  reason: "no status of a failure", status: 204 } }
    "words" => { fail "not today" }
    "stock" => { fail Failure { kind: "other"  reason: "no such thing in stock", status: 404, tool: "stock.left" } }
    _ => {}
  }
  return "{name} is free"
}

workflow slow(what: Text) -> Text {
  route post "/slow" as visitor { open: yes  body: what  wait: 0s  limit: 1000 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  wait 1s
  return what
}
"##;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn site() -> String {
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        std::env::set_var("ROUTES_TEST_KEY", "s3cret");
        let port = support_port::free_port();
        let runs = std::env::temp_dir().join(format!("leash-routes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&runs);
        std::fs::create_dir_all(&runs).unwrap();
        let program = accepted(SITE);
        std::thread::spawn(move || {
            leash::serve::serve(
                program,
                &runs.to_string_lossy(),
                &format!("127.0.0.1:{port}"),
            )
            .unwrap();
        });
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        format!("http://127.0.0.1:{port}")
    })
    .clone()
}

struct Said {
    code: u16,
    text: String,
    heads: ureq::Response,
}

impl Said {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
    fn head(&self, name: &str) -> &str {
        self.heads.header(name).unwrap_or("")
    }
}

fn ask(method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Said {
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let mut req = agent
        .request(method, &format!("{}{path}", site()))
        .timeout(Duration::from_secs(20));
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match body {
        Some(b) => req.send_string(b),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{path}: {e}"),
    };
    // The heads are kept beside the text: reading it takes the answer.
    let mut heads = String::from("HTTP/1.1 200 OK\r\n");
    for h in resp.headers_names() {
        heads.push_str(&format!("{h}: {}\r\n", resp.header(&h).unwrap_or("")));
    }
    heads.push_str("\r\n");
    let code = resp.status();
    Said {
        code,
        text: resp.into_string().unwrap_or_default(),
        heads: heads.parse().unwrap(),
    }
}

const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");

#[test]
fn a_page_is_given_and_its_form_taken() {
    let s = ask(
        "GET",
        "/interview/s%201%3Cb%3E?lang=fr&utm_source=x",
        &[],
        None,
    );
    assert_eq!(s.code, 200, "{}", s.text);
    assert_eq!(s.head("content-type"), "text/html; charset=utf-8");
    assert!(s
        .head("content-security-policy")
        .contains("default-src 'none'"));
    assert!(!s.head("content-security-policy").contains("script"));
    assert_eq!(s.head("x-content-type-options"), "nosniff");
    assert!(
        s.text
            .contains("<title>s 1&lt;b&gt;</title><h1>Hello s 1&lt;b&gt;</h1>"),
        "{}",
        s.text
    );
    assert!(
        s.text
            .contains("<p>In <em>fr</em>, &lt;b&gt;please&lt;/b&gt;.</p>"),
        "{}",
        s.text
    );
    // Its own form, as a browser sends it.
    let from = site();
    let s = ask(
        "POST",
        "/interview/s-1",
        &[FORM, ("origin", &from), ("sec-fetch-site", "same-origin")],
        Some("name=Ann+Lee%21&age=41&likes=small&likes=large&agreed=on&send=Send"),
    );
    assert_eq!(s.code, 303, "{}", s.text);
    assert_eq!(s.head("location"), "/interview/s-1");
    assert_eq!(s.text, "Ann Lee! 41 small+large true");
    // A field left empty keeps the input's own value; JSON is taken too.
    let s = ask("POST", "/interview/s-1", &[FORM], Some("name=Ann&age="));
    assert_eq!(s.text, "Ann 0  false");
    let s = ask(
        "POST",
        "/interview/s-1",
        &[],
        Some(r#"{"name": "Bo", "age": 7, "likes": ["small"]}"#),
    );
    assert_eq!(s.text, "Bo 7 small false");
}

#[test]
fn a_word_goes_before_an_input_and_the_program_says_the_status() {
    let s = ask("GET", "/interview/new", &[], None);
    assert_eq!((s.code, s.text.as_str()), (200, "a new one"));
    assert_eq!(s.head("content-type"), "text/plain; charset=utf-8");
    let s = ask("GET", "/interview/gone", &[], None);
    assert_eq!(s.code, 404);
    assert!(s.text.contains("No such interview."));
    // One that is not a status, and one that would send people elsewhere.
    for name in ["odd", "far"] {
        let s = ask(
            "POST",
            "/interview/s-1",
            &[FORM],
            Some(&format!("name={name}")),
        );
        assert_eq!(s.code, 500, "{name}: {}", s.text);
        assert_eq!(s.head("location"), "");
    }
    let s = ask("POST", "/interview/s-1", &[FORM], Some("name=pay"));
    assert_eq!(
        (s.code, s.head("location")),
        (303, "https://pay.example.com/x")
    );
}

#[test]
fn the_front_page_is_the_programs_to_give() {
    for at in ["/", ""] {
        let said = ask("GET", at, &[], None);
        assert_eq!(said.code, 200, "{}", said.text);
        assert!(said.text.contains("<p>Come in</p>"), "{}", said.text);
    }
    // And nothing else of the server is behind it.
    assert_eq!(ask("GET", "/nowhere", &[], None).code, 404);
    assert_eq!(ask("GET", "/health", &[], None).code, 200);
}

#[test]
fn a_whole_body_is_one_input() {
    let pay = r#"{"order": "A-1", "cents": 1250, "more": [1]}"#;
    let s = ask("POST", "/shops/north/payments", &[], Some(pay));
    assert_eq!(s.code, 401);
    assert_eq!(s.head("www-authenticate"), "Bearer");
    let key = ("authorization", "Bearer s3cret");
    let s = ask("POST", "/shops/north/payments", &[key], Some(pay));
    assert_eq!(s.code, 200, "{}", s.text);
    assert_eq!(s.json(), json!({"order": "north/A-1", "cents": 1250}));
    // The program's own words of a check that failed, and no other.
    let s = ask("POST", "/shops/north/payments", &[key], Some("{}"));
    assert_eq!(s.code, 500);
    assert_eq!(s.json(), json!({"error": "the payment names no order"}));
    let s = ask("POST", "/shops/north/payments", &[key], Some("not json"));
    assert_eq!(
        (s.code, s.json()),
        (400, json!({"error": "the body is not JSON"}))
    );
    // Sent twice under one key, it is begun once.
    let once = ("idempotency-key", "k-1");
    let a = ask("POST", "/shops/north/payments", &[key, once], Some(pay));
    let b = ask("POST", "/shops/north/payments", &[key, once], Some(pay));
    assert_eq!((a.code, b.code, a.text == b.text), (200, 200, true));
    let c = ask(
        "POST",
        "/shops/north/payments",
        &[key, once],
        Some(r#"{"order": "B"}"#),
    );
    assert_eq!(c.code, 409);
}

#[test]
fn a_body_is_read_as_the_type_of_its_input() {
    let body = r#"{"what": "oak", "count": 2, "seen": {"by": "nobody"}}"#;
    let s = ask("POST", "/orders/7", &[], Some(body));
    assert_eq!(
        (s.code, s.json()["count"].clone()),
        (200, json!(2)),
        "{}",
        s.text
    );
    assert_eq!(s.json()["seen"], Value::Null);
    let s = ask(
        "POST",
        "/orders/7",
        &[FORM],
        Some("what=oak+table&count=2&gift=on&send=1"),
    );
    assert_eq!(
        s.json(),
        json!({"what": "oak table", "count": 2, "gift": true}),
        "{}",
        s.text
    );
    let s = ask("POST", "/orders/7", &[], Some(r#"{"what": "oak"}"#));
    assert_eq!(s.code, 400);
    assert!(s.text.contains("count"), "{}", s.text);
}

#[test]
fn what_a_query_gives_is_read_as_its_type() {
    let s = ask("GET", "/total?size=large&count=4", &[], None);
    assert_eq!((s.code, s.json()), (200, json!(8)));
    assert_eq!(s.head("content-type"), "application/json");
    for (query, why) in [
        (
            "size=large&count=four",
            "`count`: `four` is not a whole number",
        ),
        ("size=huge&count=4", "input `size`"),
        ("size=large", "input `count` is missing"),
    ] {
        let s = ask("GET", &format!("/total?{query}"), &[], None);
        assert_eq!(s.code, 400, "{}", s.text);
        assert!(
            s.json()["error"].as_str().unwrap().contains(why),
            "{}",
            s.text
        );
    }
    let s = ask("PUT", "/total/3", &[], Some(r#"{"size": "small"}"#));
    assert_eq!(s.json(), json!(3));
    let s = ask(
        "PUT",
        "/total/3",
        &[],
        Some(r#"{"size": "small", "count": 9}"#),
    );
    assert_eq!(s.code, 400, "{}", s.text);
    // Asked another way, it says which are its own; a place nobody has is
    // the server's to refuse.
    let s = ask("POST", "/total", &[], Some("{}"));
    assert_eq!((s.code, s.head("allow")), (405, "GET"));
    assert_eq!(ask("GET", "/total/3/4", &[], None).code, 404);
}

#[test]
fn a_page_of_another_site_is_not_let_in() {
    let s = ask(
        "POST",
        "/interview/s-1",
        &[
            FORM,
            ("origin", "https://evil.example"),
            ("sec-fetch-site", "cross-site"),
        ],
        Some("name=Eve"),
    );
    assert_eq!(s.code, 403, "{}", s.text);
    let app = ("origin", "https://app.example.com");
    let s = ask("GET", "/total?size=large&count=4", &[app], None);
    assert_eq!(
        (s.code, s.head("access-control-allow-origin")),
        (200, "https://app.example.com")
    );
    let s = ask(
        "OPTIONS",
        "/total",
        &[app, ("access-control-request-method", "GET")],
        None,
    );
    assert_eq!(
        (s.code, s.head("access-control-allow-methods")),
        (204, "GET")
    );
}

#[test]
fn one_that_does_not_wait_is_told_it_was_taken() {
    let s = ask(
        "POST",
        "/slow",
        &[("content-type", "text/plain")],
        Some("a long text"),
    );
    assert_eq!((s.code, s.json()), (202, json!({"state": "accepted"})));
}

/// An input read from a header is read from nowhere else.
#[test]
fn a_header_is_an_input_where_the_route_says_so() {
    let lang = ("accept-language", "fr");
    let of = |method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>| {
        let s = ask(method, path, headers, body);
        (s.code, s.text)
    };
    let all = [("x-client", "curl/8 (x)"), ("x-times", "3"), lang];
    assert_eq!(
        of("GET", "/whose", &all, None),
        (200, "curl/8 (x) 3 fr".into())
    );
    // Not said, it is none, its default, or a 400.
    assert_eq!(
        of("GET", "/whose", &[lang], None),
        (200, "none 1 fr".into())
    );
    let (code, text) = of("GET", "/whose", &[], None);
    assert_eq!(code, 400);
    assert!(
        text.contains("the header `Accept-Language` is missing"),
        "{text}"
    );
    let (code, text) = of("GET", "/whose", &[lang, ("X-Times", "many")], None);
    assert_eq!(code, 400);
    assert!(
        text.contains("the header `X-Times`: `many` is not a whole number"),
        "{text}"
    );
    // Said in the query or the body, it is passed over.
    let s = of("GET", "/whose?browser=mine&times=9", &[lang], None);
    assert_eq!(s, (200, "none 1 fr".into()));
    let body = Some(r#"{"browser": "mine", "lang": "de", "times": 2}"#);
    assert_eq!(of("POST", "/whose", &[], body), (200, "none 2 de".into()));
    let mine = [("x-browser", "theirs")];
    assert_eq!(
        of("POST", "/whose", &mine, body),
        (200, "theirs 2 de".into())
    );
}

/// A failure the program made says its status; one of a service it called, or
/// a status that is none of a failure, is a 500.
#[test]
fn a_failure_of_the_programs_own_answers_with_its_status() {
    for (name, code, words) in [
        ("ana", 409, "the name is taken"),
        ("odd", 500, "no status of a failure"),
        ("words", 500, "not today"),
        ("stock", 500, "no such thing in stock"),
        ("bo", 200, "bo is free"),
    ] {
        let said = ask("GET", &format!("/taken/{name}"), &[], None);
        assert_eq!(said.code, code, "{name}: {}", said.text);
        assert!(said.text.contains(words), "{name}: {}", said.text);
    }
}

#[test]
fn what_the_compiler_refuses_of_a_route() {
    let with = |inputs: &str, out: &str, route: &str| {
        let value = if out == "Int" { "1" } else { "\"a\"" };
        format!(
            "use roles {{ owner, visitor }}\ntype Order {{ id: Text }}\nworkflow shown({inputs}) -> {out} {{\n  {route}\n  access {{ run: [visitor, owner]  decide: [owner] }}\n  if 1 == 1 {{ fail \"no\" }}\n  let out: {out} = {value}\n  return out\n}}\nworkflow other(id: Text) -> Text {{\n  route get \"/orders/{{id}}\" as visitor {{ open: yes }}\n  expose \"/desk\" as visitor {{ open: yes }}\n  access {{ run: [visitor, owner]  decide: [owner] }}\n  return id\n}}\n"
        )
    };
    for (inputs, out, route, why) in [
        (
            "id: Text",
            "Text",
            r#"route "/x/{id}" as visitor { open: yes }"#,
            "a route says how it is asked",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" { open: yes }"#,
            "a route says who its callers act as",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as visitor"#,
            "a route says who may call it",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as visitor { a2a: yes }"#,
            "not `a2a`",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x" as visitor { open: yes  headers: { no: "User-Agent" } }"#,
            "names no input of `shown`",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as visitor { open: yes  headers: { id: "User-Agent" } }"#,
            "is given already",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x" as visitor { open: yes  headers: { id: "Authorization" } }"#,
            "holds a key, and an input is on the record of the run",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x" as visitor { open: yes  headers: { id: "User Agent" } }"#,
            "is no name of a header",
        ),
        (
            "id: Order",
            "Text",
            r#"route get "/x" as visitor { open: yes  headers: { id: "User-Agent" } }"#,
            "is one line of text",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x" as visitor { open: yes  headers: { id: User } }"#,
            "its name in quotes",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as visitor { reply: xml }"#,
            "`reply` is `json`, `html` or `text`",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{no}" as visitor { open: yes }"#,
            "`{no}` is no input of `shown` (it takes `id`)",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/{id}" as visitor { open: yes }"#,
            "a path begins with a word",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/a-{id}" as visitor { open: yes }"#,
            "`a-{id}` is both",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/runs/{id}" as visitor { open: yes }"#,
            "`/runs` is the server's own",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/desk/{id}" as visitor { open: yes }"#,
            "`other` is exposed at \"/desk\"",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as ghost { open: yes }"#,
            "role `ghost` is not declared",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as visitor { limit: 3 per minute }"#,
            "say who may call it",
        ),
        (
            "n: Text",
            "Text",
            r#"route get "/orders/{n}" as visitor { open: yes }"#,
            "one method and one path, one workflow",
        ),
        (
            "order: Order",
            "Text",
            r#"route get "/x/{order}" as visitor { open: yes }"#,
            "a part of a path is one word",
        ),
        (
            "order: Order",
            "Text",
            r#"route get "/x" as visitor { open: yes }"#,
            "make it a `route post`",
        ),
        (
            "order: Order",
            "Text",
            r#"route get "/x" as visitor { open: yes  body: order }"#,
            "a `get` has no body",
        ),
        (
            "order: Order",
            "Text",
            r#"route post "/x" as visitor { open: yes  body: ordre }"#,
            "`body: ordre` names no input",
        ),
        (
            "f: File",
            "Text",
            r#"route get "/x" as visitor { open: yes }"#,
            "make it a `route post`",
        ),
        (
            "id: Text",
            "Int",
            r#"route get "/x/{id}" as visitor { open: yes  reply: html }"#,
            "returns a `Text`, or a `HttpReply`",
        ),
        (
            "id: Text",
            "Text",
            r#"route get "/x/{id}" as visitor { open: yes  wait: 1h }"#,
            "`wait` is at most 10m",
        ),
    ] {
        let src = with(inputs, out, route);
        match Program::parse(&src) {
            Ok(_) => panic!("accepted: {route}"),
            Err(errs) => assert!(
                errs.iter().any(|e| e.contains(why)),
                "{route}: not for `{why}`:\n{}",
                errs.join("\n")
            ),
        }
    }
    accepted(&with(
        "id: Text",
        "Text",
        r#"route post "/orders/{id}" as visitor { open: yes }"#,
    ));
}

/// A workflow that writes its JSON itself has it sent as it is, not as a text
/// that holds it. A text that is no JSON is made one.
#[test]
fn json_a_workflow_wrote_is_sent_as_it_is() {
    let s = ask("GET", "/made", &[], None);
    assert_eq!((s.code, s.json()), (201, json!({"ok": true})), "{}", s.text);
    assert_eq!(s.head("content-type"), "application/json");
    let s = ask("GET", "/named/tea", &[], None);
    assert_eq!((s.code, s.json()), (200, json!("tea")), "{}", s.text);
}

/// `curl -d '{...}'` calls what it sends a form.
#[test]
fn json_sent_under_the_name_of_a_form_is_read_as_json() {
    let order = r#"{"what": "tea", "count": 2, "gift": true}"#;
    let s = ask("POST", "/orders/o-9", &[FORM], Some(order));
    assert_eq!(
        (s.code, s.json()),
        (200, json!({"what": "tea", "count": 2, "gift": true})),
        "{}",
        s.text
    );
    let s = ask("POST", "/orders/o-9", &[FORM], Some("what=tea&count=2"));
    assert_eq!(s.json()["count"], 2, "{}", s.text);
}

/// A service adds fields to what it sends when it likes: one the workflow has
/// no input for is passed over, in JSON as in a form.
#[test]
fn a_field_there_is_no_input_for_is_passed_over() {
    let json = ("content-type", "application/json");
    let body = r#"{"name": "Ana", "age": 4, "utm": {"a": 1}}"#;
    let s = ask("POST", "/interview/s-9", &[json], Some(body));
    assert_eq!(
        (s.code, s.text.as_str()),
        (303, "Ana 4  false"),
        "{}",
        s.text
    );
    // One it has, of the wrong type, is still refused.
    let s = ask(
        "POST",
        "/interview/s-9",
        &[json],
        Some(r#"{"name": "Ana", "age": "four"}"#),
    );
    assert_eq!(s.code, 400, "{}", s.text);
}
