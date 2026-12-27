//! A workflow reached from outside, and a task handed to one: the endpoint
//! contract over HTTP and a socket, on a real server, and the `remote`
//! agent that speaks it from the other side.

mod support_port;

use leash::host::{Host, Msg, ToolSpec, TurnRequest};
use leash::{Engine, LiveHost, Outcome, Program};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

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

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-expose-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(&p);
    p.to_string_lossy().to_string()
}

/// What the other side exposes: a desk that prices things, with no model
/// behind it, so that a test needs none.
const DESK: &str = r#"
use roles { owner, visitor }

type Quote { item: Text, total: Int }

workflow quote(item: Text, count: Int = 1) -> Quote {
  expose "/quote" as visitor {
    describe: "Prices a number of items"
    open: yes
    limit: 4 per minute
    origins: ["https://app.example.com"]
    wait: 5s
  }
  access { run: [owner, visitor]  decide: [owner] }
  say "Pricing {count} x {item}"
  let total = count * 7
  ask visitor -> ok: Approval { label: "Is the total fine?"  show: total }
  ensure total > 0
  return Quote { item: item, total: total }
}

workflow answer(goal: Text, company: Text = "Nord", mood: Text = "calm") -> Text {
  expose "/desk/answer" as visitor { key: EXPOSE_TEST_KEY }
  access { decide: [owner] }
  let said = "{company} ({mood}) heard: {goal.len} letters"
  if mood == "broken" {
    fail "the desk of {company} is closed"
  }
  if mood == "asking" {
    ask visitor -> sure: Approval { label: "Are you sure?" }
  }
  ensure said.exists
  return said
}

type Said = "sent" | "not_yet"
type Report { word: Said }

workflow said() -> Text {
  expose "/said" as visitor { open: yes }
  access { decide: [owner] }
  ask visitor -> s: Report { label: "Sent?" }
  let out = "{s.word}"
  ensure out.exists
  return out
}

// A caller who asks another run something, and has its answer in one request.
type Ask { id: Text, n: Int }
type Sum { id: Text, total: Int }
signal asked: Ask
signal summed: Sum

workflow adds(a: Ask) -> Text {
  on signal asked as owner
  emit summed(Sum { id: a.id, total: a.n * 2 })
  return "ok"
}

workflow double(n: Int) -> Int {
  expose "/double" as visitor { open: yes }
  access { run: [visitor]  decide: [owner] }
  let id = uuid()
  emit asked(Ask { id: id, n: n })
  wait for signal summed where s.id == id timeout 20s -> s
  return s?.total ?? 0
}

workflow staff(word: Text = "x") -> Text {
  expose "/staff" as owner { key: EXPOSE_TEST_KEY }
  access { decide: [owner] }
  let out = "echo {word}"
  ensure out.exists
  return out
}
"#;

/// The server, on a port of its own, for as long as the tests run.
fn server() -> String {
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        std::env::set_var("EXPOSE_TEST_KEY", "s3cret");
        let port = support_port::free_port();
        let runs = scratch("runs");
        let program = accepted(DESK);
        std::thread::spawn(move || {
            leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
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

/// One request: its status, its headers and its body.
fn call(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, Value, String) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    let heads: String = resp
        .headers_names()
        .iter()
        .map(|h| format!("{h}: {}\n", resp.header(h).unwrap_or("")))
        .collect();
    let text = resp.into_string().unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::Null),
        heads,
    )
}

#[test]
fn what_the_compiler_refuses_of_an_endpoint() {
    let with = |expose: &str| {
        format!(
            r#"
use roles {{ owner, visitor }}
workflow quote(item: Text) -> Text {{
  {expose}
  access {{ decide: [owner] }}
  let out = "x {{item}}"
  ensure out.exists
  return out
}}"#
        )
    };
    accepted(&with(r#"expose "/quote" as visitor { open: yes }"#));
    accepted(&with(
        r#"expose "/sales/quote-2" as visitor { key: QUOTE_KEY  limit: 10 per hour  origins: any  wait: 2m  describe: "x" }"#,
    ));
    for (expose, why) in [
        (r#"expose "/quote" as visitor"#, "an endpoint says who may call it"),
        (r#"expose "/quote" { open: yes }"#, "an endpoint says who its callers act as"),
        (r#"expose "/quote" as visitor { }"#, "say who may call it: `key: NAME_OF_A_VARIABLE`"),
        (
            r#"expose "/quote" as visitor { open: yes key: K }"#,
            "it has a `key` and is `open`: one or the other",
        ),
        (
            r#"expose "/quote" as visitor { key: s3cret }"#,
            "`key` is the NAME of a variable on the server",
        ),
        (r#"expose "quote" as visitor { open: yes }"#, "a path begins with `/`"),
        (r#"expose "/Quote" as visitor { open: yes }"#, "small letters, digits"),
        (r#"expose "/runs" as visitor { open: yes }"#, "`/runs` is the server's own"),
        (
            r#"expose "/quote/runs" as visitor { open: yes }"#,
            "a path does not end with `runs`",
        ),
        (
            r#"expose "/quote" as stranger { open: yes }"#,
            "role `stranger` is not declared",
        ),
        (
            r#"expose "/quote" as visitor { open: yes limit: 0 per minute }"#,
            "`limit` is at least 1 request",
        ),
        (
            r#"expose "/quote" as visitor { open: yes limit: 5 per week }"#,
            "not per `week`",
        ),
        (
            r#"expose "/quote" as visitor { open: yes origins: ["app.example.com"] }"#,
            "an origin is where a page comes from",
        ),
        (
            r#"expose "/quote" as visitor { open: yes wait: 1h }"#,
            "`wait` is between 1s and 10m",
        ),
        (
            r#"expose "/quote" as visitor { open: yes colour: "red" }"#,
            "an endpoint takes `describe`, `key`, `signed_in`, `claims`, `introspect`, `open`, `limit`, `origins`, `wait`, `streams`, `a2a`, `ag_ui`, `mcp`, `page` and `files`, not `colour`",
        ),
        (
            r#"expose "/quote" as visitor { open: yes }
  expose "/quote" as owner { open: yes }"#,
            "`quote` is already exposed there",
        ),
        (
            r#"expose "/quote" as visitor { open: yes }
  expose "/quote/deep" as owner { open: yes }"#,
            "are one inside the other",
        ),
    ] {
        refused(&with(expose), why);
    }
    // Whoever calls acts as a role that may run the workflow.
    refused(
        &with(r#"expose "/quote" as visitor { open: yes }"#).replace(
            "access { decide: [owner] }",
            "access { run: [owner] decide: [owner] }",
        ),
        "`visitor` may not run `quote`",
    );
    // A door opens on a workflow of the file.
    refused(
        r#"
use roles { owner }
main() {
  access { decide: [owner] }
  workflow inner -> x: Text {
    expose "/inner" as owner { open: yes }
    let x = "x"
    ensure x.exists
  }
  ensure x.exists
  return x
}"#,
        "`expose` and `route` go in a workflow of the file",
    );
    // A stranger gives values, not the program's workers.
    let staffed = |param: &str| {
        format!(
            r#"
agent plain {{ provider: http url: "http://agent.invalid" on fail {{ notify owner "x" abort }} }}
use roles {{ owner }}
workflow work(text: Text, {param}) -> Text {{
  expose "/work" as owner {{ open: yes }}
  agent: who
  task read -> note: Text {{ goal: "Read {{text}}" ensure note.exists }}
  ensure note.exists
  return note
}}"#
        )
    };
    refused(
        &staffed("who: Agent"),
        "a caller from outside does not choose who works, so the input has a default",
    );
    let p = accepted(&staffed("who: Agent = plain"));
    let wf = p.file.workflow("work").unwrap();
    let card = leash::endpoint::card(&p.file, wf, &wf.body.exposes[0], &p.plan);
    assert_eq!(card["contract"], "leash.endpoint/1");
    assert_eq!(card["input"]["required"], json!(["text"]));
    assert!(card["input"]["properties"]["who"].is_null());
    // The same, for the tools that read an OpenAPI document.
    let doc = leash::endpoint::openapi(&p.file, wf, &wf.body.exposes[0], &p.plan);
    assert_eq!(doc["openapi"], "3.1.0");
    assert_eq!(
        doc["paths"]["/work"]["post"]["requestBody"]["content"]["application/json"]["schema"]
            ["properties"]["inputs"]["$ref"],
        "#/components/schemas/Inputs"
    );
    assert!(doc["paths"]["/work/runs/{id}/answers"]["post"].is_object());
    assert_eq!(
        doc["components"]["schemas"]["Run"]["properties"]["result"],
        json!({"type": "string"})
    );
    // A context is the application's to give, and a stranger is not it.
    refused(
        &with(r#"expose "/quote" as visitor { open: yes }"#)
            .replace("use roles", "use context { tenant }\nuse roles"),
        "a run begun from outside is given no context",
    );
}

#[test]
fn an_endpoint_answers_over_http() {
    let base = server();
    // Who looks for the endpoints is shown those that would let them in.
    let (code, index, _) = call("GET", &format!("{base}/.well-known/leash.json"), &[], None);
    assert_eq!(code, 200);
    assert_eq!(index["contract"], "leash.endpoint/1");
    let paths = |v: &Value| -> Vec<String> {
        v["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["path"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(paths(&index), ["/quote", "/said", "/double"]);
    let bearer = [("authorization", "Bearer s3cret")];
    let (_, index, _) = call(
        "GET",
        &format!("{base}/.well-known/leash.json"),
        &bearer,
        None,
    );
    assert_eq!(
        paths(&index),
        ["/quote", "/desk/answer", "/said", "/double", "/staff"]
    );
    // The card says what it takes and answers.
    let (code, card, _) = call("GET", &format!("{base}/quote"), &[], None);
    assert_eq!(code, 200);
    assert_eq!(card["name"], "quote");
    assert_eq!(card["auth"], "none");
    assert_eq!(card["input"]["required"], json!(["item"]));
    assert_eq!(
        card["output"]["properties"]["total"],
        json!({"type": "integer"})
    );
    assert_eq!(card["limit"], json!({"requests": 4, "per": "minute"}));
    // A run is begun, and the caller kept until it moves.
    let (code, run, heads) = call(
        "POST",
        &format!("{base}/quote?wait=5"),
        &[("idempotency-key", "http-1")],
        Some(json!({"inputs": {"item": "lamp", "count": 3}})),
    );
    assert_eq!(code, 201, "{run}");
    let id = run["id"].as_str().unwrap().to_string();
    assert!(
        heads
            .to_lowercase()
            .contains(&format!("location: /quote/runs/{id}")),
        "{heads}"
    );
    assert_eq!(run["state"], "waiting");
    assert_eq!(run["said"], json!(["Pricing 3 x lamp"]));
    assert_eq!(run["asks"][0]["message"], "Is the total fine?");
    assert_eq!(run["asks"][0]["context"]["show"], 21);
    // Asked again under the same key, it is the same run; with other
    // inputs, a mistake.
    let (code, again, _) = call(
        "POST",
        &format!("{base}/quote"),
        &[("idempotency-key", "http-1")],
        Some(json!({"inputs": {"item": "lamp", "count": 3}})),
    );
    assert_eq!((code, again["id"].as_str()), (200, Some(id.as_str())));
    let (code, other, _) = call(
        "POST",
        &format!("{base}/quote"),
        &[("idempotency-key", "http-1")],
        Some(json!({"inputs": {"item": "lamp", "count": 4}})),
    );
    assert_eq!(code, 409, "{other}");
    // What a caller sends is held to what the workflow takes.
    for (body, why) in [
        (json!({"inputs": {"count": 2}}), "input `item` is missing"),
        (
            json!({"inputs": {"item": "x", "count": "two"}}),
            "input `count`",
        ),
        (
            json!({"inputs": {"item": "x", "nope": 1}}),
            "has no input `nope`",
        ),
        (json!({"inputs": [1]}), "`inputs` is an object"),
        // Sent bare, as another service would take them: told where they go.
        (
            json!({"item": "x"}),
            "a workflow's inputs are sent under `inputs`",
        ),
    ] {
        let (code, v, _) = call("POST", &format!("{base}/quote"), &[], Some(body));
        assert_eq!(code, 400, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    // The caller answers what was asked of it, and the run goes on.
    let (code, v, _) = call(
        "POST",
        &format!("{base}/quote/runs/{id}/answers"),
        &[],
        Some(json!({"ask": run["asks"][0]["ask"], "answer": "approve"})),
    );
    assert_eq!(code, 200, "{v}");
    let (code, done, _) = call("GET", &format!("{base}/quote/runs/{id}?wait=5"), &[], None);
    assert_eq!(code, 200);
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["result"], json!({"item": "lamp", "total": 21}));
    // The same as it happened, for a reader of events; and from where a
    // reader who lost the line had got to.
    let events = |after: Option<&str>| -> String {
        let mut req = ureq::get(&format!("{base}/quote/runs/{id}/events"));
        if let Some(n) = after {
            req = req.set("last-event-id", n);
        }
        req.call().unwrap().into_string().unwrap()
    };
    let all = events(None);
    let kinds: Vec<&str> = all
        .lines()
        .filter_map(|l| l.strip_prefix("event: "))
        .collect();
    assert_eq!(kinds, ["said", "ask", "answered", "done"], "{all}");
    assert!(all.contains(r#"data: {"type":"done","result":{"item":"lamp","total":21}}"#));
    let last_ask = all
        .lines()
        .filter_map(|l| l.strip_prefix("id: "))
        .nth(2)
        .unwrap();
    let rest = events(Some(last_ask));
    assert!(
        !rest.contains("event: said") && rest.contains("event: done"),
        "{rest}"
    );
    // A run is its endpoint's: another does not show it, and no id is guessed.
    for url in [
        format!("{base}/staff/runs/{id}"),
        format!(
            "{base}/quote/runs/{}",
            id.replace(|c: char| c.is_ascii_digit(), "0")
        ),
        format!("{base}/quote/runs/..%2f..%2fboard"),
    ] {
        let (code, _, _) = call("GET", &url, &bearer, None);
        assert_eq!(code, 404, "{url}");
    }
    // An endpoint with a key takes its token and no other.
    let (code, _, heads) = call("GET", &format!("{base}/staff"), &[], None);
    assert_eq!(code, 401);
    assert!(
        heads.to_lowercase().contains("www-authenticate: bearer"),
        "{heads}"
    );
    let wrong = [("authorization", "Bearer s3cres")];
    let (code, _, _) = call("POST", &format!("{base}/staff"), &wrong, Some(json!({})));
    assert_eq!(code, 401);
    let (code, v, _) = call(
        "POST",
        &format!("{base}/staff?wait=5"),
        &bearer,
        Some(json!({"inputs": {"word": "hi"}})),
    );
    assert_eq!((code, &v["result"]), (201, &json!("echo hi")), "{v}");
    // The same wait, asked as RFC 7240 writes it.
    let (code, v, _) = call(
        "POST",
        &format!("{base}/staff"),
        &[bearer[0], ("prefer", "wait=5")],
        Some(json!({"inputs": {"word": "again"}})),
    );
    assert_eq!((code, &v["state"]), (201, &json!("done")), "{v}");
    // A page of an allowed origin may call; another may not.
    let (code, _, heads) = call(
        "OPTIONS",
        &format!("{base}/quote"),
        &[("origin", "https://app.example.com")],
        None,
    );
    assert_eq!(code, 204);
    assert!(
        heads
            .to_lowercase()
            .contains("access-control-allow-origin: https://app.example.com"),
        "{heads}"
    );
    let (code, _, _) = call(
        "OPTIONS",
        &format!("{base}/quote"),
        &[("origin", "https://evil.example.com")],
        None,
    );
    assert_eq!(code, 403);
    // Nor by sending what a browser does not ask about first.
    let (code, _, _) = call(
        "POST",
        &format!("{base}/quote"),
        &[
            ("origin", "https://evil.example.com"),
            ("content-type", "text/plain"),
        ],
        Some(json!({"inputs": {"item": "x"}})),
    );
    assert_eq!(code, 403);
    let (code, _, _) = call("DELETE", &format!("{base}/quote"), &[], None);
    assert_eq!(code, 405);
    // With no token of its own, the server keeps its own routes to the
    // programs of its machine: not to what a proxy passes on, a page in a
    // browser sends, or a name that only resolves to here.
    let (code, _, _) = call("GET", &format!("{base}/workflows"), &[], None);
    assert_eq!(code, 200);
    for header in [
        ("x-forwarded-for", "203.0.113.9"),
        ("origin", "https://evil.example.com"),
        ("host", "evil.example.com"),
    ] {
        let (code, v, _) = call("GET", &format!("{base}/workflows"), &[header], None);
        assert_eq!(code, 401, "{header:?}: {v}");
    }
    // The server's own routes are not an endpoint's.
    let (code, _, _) = call("GET", &format!("{base}/quote/workflows"), &[], None);
    assert_eq!(code, 404);
    // One caller begins so many runs in a time and no more: two were
    // begun above, the key asked again counted for nothing.
    let mut codes = vec![];
    let mut retry = String::new();
    for _ in 0..4 {
        let (code, _, heads) = call(
            "POST",
            &format!("{base}/quote"),
            &[],
            Some(json!({"inputs": {"item": "x"}})),
        );
        codes.push(code);
        retry = heads.to_lowercase();
    }
    assert_eq!(codes, [201, 201, 201, 429]);
    assert!(retry.contains("retry-after: "), "{retry}");
}

// ---- a socket, spoken by hand: what a browser would send ----

#[derive(Debug)]
struct Socket(TcpStream);

impl Socket {
    fn open(base: &str, path: &str, headers: &str) -> Result<Socket, String> {
        let addr = base.trim_start_matches("http://");
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{headers}\r\n"
        )
        .unwrap();
        let mut head = vec![];
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut byte).unwrap() == 0 {
                break;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).to_string();
        if !head.starts_with("HTTP/1.1 101") {
            return Err(head.lines().next().unwrap_or("").to_string());
        }
        assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
        Ok(Socket(s))
    }

    fn send(&mut self, v: Value) {
        let data = v.to_string().into_bytes();
        let mask = [3u8, 5, 7, 11];
        let mut frame = vec![0x81];
        if data.len() < 126 {
            frame.push(0x80 | data.len() as u8);
        } else {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(data.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.0.write_all(&frame).unwrap();
    }

    fn recv(&mut self) -> Value {
        loop {
            let mut head = [0u8; 2];
            self.0.read_exact(&mut head).unwrap();
            let len = match head[1] & 0x7f {
                126 => {
                    let mut n = [0u8; 2];
                    self.0.read_exact(&mut n).unwrap();
                    u16::from_be_bytes(n) as usize
                }
                127 => {
                    let mut n = [0u8; 8];
                    self.0.read_exact(&mut n).unwrap();
                    u64::from_be_bytes(n) as usize
                }
                n => n as usize,
            };
            let mut payload = vec![0u8; len];
            self.0.read_exact(&mut payload).unwrap();
            match head[0] & 0x0f {
                0x1 => return serde_json::from_slice(&payload).unwrap(),
                0x8 => return json!({"closed": u16::from_be_bytes([payload[0], payload[1]])}),
                _ => {}
            }
        }
    }
}

#[test]
fn an_endpoint_answers_over_a_socket() {
    let base = server();
    // A page says where it comes from, and is held to it.
    assert!(Socket::open(
        &base,
        "/quote/socket",
        "Origin: https://evil.example.com\r\n"
    )
    .unwrap_err()
    .contains("403"));
    assert!(Socket::open(&base, "/quote", "").is_err());
    // Where the endpoint has a key, the first message says the token.
    let mut s = Socket::open(&base, "/staff/socket", "").unwrap();
    s.send(json!({"type": "start", "inputs": {}}));
    assert!(s.recv()["message"].as_str().unwrap().contains("first send"));
    s.send(json!({"type": "auth", "token": "nope"}));
    assert_eq!(s.recv()["message"], "wrong token");
    assert_eq!(s.recv()["closed"], 1008);
    let mut s = Socket::open(&base, "/staff/socket", "").unwrap();
    s.send(json!({"type": "auth", "token": "s3cret"}));
    assert_eq!(s.recv()["type"], "ready");
    s.send(json!({"type": "ping"}));
    assert_eq!(s.recv()["type"], "pong");
    // A run is begun and followed on the same line.
    s.send(json!({"type": "start", "inputs": {"word": "socket"}, "key": "ws-1"}));
    let started = s.recv();
    assert_eq!(
        (&started["type"], &started["new"]),
        (&json!("started"), &json!(true))
    );
    let done = s.recv();
    assert_eq!(done["type"], "done");
    assert_eq!(done["result"], "echo socket");
    assert_eq!(done["run"], started["run"]);
    // Under the same key, the same run.
    s.send(json!({"type": "start", "inputs": {"word": "socket"}, "key": "ws-1"}));
    let again = s.recv();
    assert_eq!(
        (&again["run"], &again["new"]),
        (&started["run"], &json!(false))
    );
    assert_eq!(s.recv()["type"], "done");
    s.send(json!({"type": "dance"}));
    assert!(s.recv()["message"]
        .as_str()
        .unwrap()
        .contains("is not a message of this socket"));
    s.send(json!({"type": "watch", "run": "e00000000-nothing"}));
    assert_eq!(s.recv()["message"], "no such run");
    // A question is asked and answered on the line. With the header a
    // client that is no browser can send, no first message is needed.
    let mut s = Socket::open(
        &base,
        "/desk/answer/socket",
        "Authorization: Bearer s3cret\r\n",
    )
    .unwrap();
    s.send(json!({"type": "start", "inputs": {"goal": "hello", "mood": "asking"}}));
    let run = s.recv()["run"].clone();
    let ask = s.recv();
    assert_eq!(
        (&ask["type"], &ask["message"]),
        (&json!("ask"), &json!("Are you sure?"))
    );
    s.send(json!({"type": "answer", "run": run, "ask": ask["ask"], "answer": "approve"}));
    assert_eq!(s.recv()["type"], "answered");
    let done = s.recv();
    assert_eq!(done["type"], "done", "{done}");
    assert_eq!(done["result"], "Nord (asking) heard: 5 letters");
}

// ---- a task handed to an endpoint: the `remote` agent ----

fn caller(base: &str, agent: &str, by: &str, ensure: &str) -> String {
    format!(
        r#"
agent desk(company: Text, mood: Text = "calm") {{
  provider: remote
  url:      "{base}/desk/answer"
  key:      EXPOSE_TEST_KEY
  timeout:  20s
  on fail {{ retry 1  notify owner "the desk of {{company}} gave nothing"  abort }}
}}
{agent}
use roles {{ owner }}
main(topic: Text = "lamps") {{
  access {{ decide: [owner] }}
  task ask_desk -> heard: Text {{
    by: {by}
    goal: "What do you know of {{topic}}?"
    ensure {ensure}
  }}
  ensure heard.exists
  return heard
}}"#
    )
}

fn told(journal: &str) -> Vec<String> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["kind"] == "notify.sent")
        .map(|e| e["data"]["message"].as_str().unwrap_or("").to_string())
        .collect()
}

fn reasons(journal: &str) -> String {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["kind"] == "task.attempt_failed" || e["kind"] == "task.failed")
        .map(|e| e["data"].to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_task_is_handed_to_a_remote_agent() {
    let base = server();
    let play = |src: &str, name: &str| {
        let p = accepted(src);
        let journal = scratch(name);
        let out = Engine::live(&p)
            .journal(&journal)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome;
        (out, journal)
    };
    // The agent's inputs are the workflow's; the task is its `goal`. What
    // comes back is the task's result, and is checked here.
    let (out, journal) = play(
        &caller(
            &base,
            "",
            "desk(\"Sud\")",
            "heard.contains(\"Sud (calm) heard\")",
        ),
        "remote.jsonl",
    );
    assert!(
        matches!(&out, Outcome::Done(v) if v.as_str().is_some_and(|s| s.starts_with("Sud (calm) heard: "))),
        "{out:?}\n{}",
        reasons(&journal)
    );
    // A result the task's own check refuses is a failed attempt: tried
    // again as the agent's `on fail` says, then heard by its people.
    let (out, journal) = play(
        &caller(&base, "", "desk(\"Sud\")", "heard == \"something else\""),
        "remote-refused.jsonl",
    );
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(told(&journal), ["the desk of Sud gave nothing"]);
    // A run that fails on the other side fails the attempt with its reason.
    let (out, journal) = play(
        &caller(&base, "", "desk(\"Sud\", \"broken\")", "heard.exists"),
        "remote-broken.jsonl",
    );
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(
        reasons(&journal).contains("the desk of Sud is closed"),
        "{}",
        reasons(&journal)
    );
    // One that asks its caller is asking a task that says nobody who
    // answers.
    let (out, journal) = play(
        &caller(&base, "", "desk(\"Sud\", \"asking\")", "heard.exists"),
        "remote-asking.jsonl",
    );
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(
        reasons(&journal).contains("asks its caller"),
        "{}",
        reasons(&journal)
    );
    // An agent that is not let in, one given what the workflow does not
    // take, and an address that is no endpoint, each say so.
    let stranger = r#"agent stranger { provider: remote url: "BASE/desk/answer" on fail { notify owner "x" abort } }"#;
    let odd = r#"agent odd(colour: Text) { provider: remote url: "BASE/desk/answer" key: EXPOSE_TEST_KEY on fail { notify owner "x" abort } }"#;
    let lost = r#"agent lost { provider: remote url: "BASE/workflows" on fail { notify owner "x" abort } }"#;
    for (agent, by, why) in [
        (stranger, "stranger", "does not let it in (HTTP 401)"),
        (odd, "odd(\"red\")", "it is given `colour`, which"),
        (lost, "lost", "is not a workflow a Leash server exposes"),
    ] {
        let (out, journal) = play(
            &caller(&base, &agent.replace("BASE", &base), by, "heard.exists"),
            "remote-odd.jsonl",
        );
        assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
        assert!(
            reasons(&journal).contains(why),
            "{why}:\n{}",
            reasons(&journal)
        );
    }
    // A remote agent is an agent: chosen as a value like any other.
    let (out, _) = play(
        &caller(&base, "", "who", "heard.exists").replace(
            "  task ask_desk",
            "  let who = desk(\"Est\")\n  task ask_desk",
        ),
        "remote-value.jsonl",
    );
    assert!(
        matches!(&out, Outcome::Done(v) if v.as_str().is_some_and(|s| s.starts_with("Est (calm)"))),
        "{out:?}"
    );
}

/// What the run on the other side asks is put to a workflow of this program:
/// here to a person, while nothing of this program runs. The answer goes to
/// the run that asked.
#[test]
fn what_a_remote_run_asks_is_answered() {
    let base = server();
    let asked = |reply: &str| {
        caller(&base, "", "desk(\"Sud\", \"asking\")", "heard.exists").replace(
            "    ensure heard.exists\n",
            "    questions: reply(about: topic)\n    ensure heard.exists\n",
        ) + reply
    };
    let play = |p: &Program, journal: &str| {
        Engine::live(p)
            .journal(journal)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    let p = accepted(&asked(
        r#"
type Sure = "approve" | "reject"
workflow reply(question: Text, choices: List<Text>, about: Text) -> Text {
  ensure choices == ["approve", "reject"]
  ask owner -> said: Sure { label: "They ask" show: [question, about] }
  return "{said}"
}"#,
    ));
    let journal = scratch("remote-answered.jsonl");
    let out = play(&p, &journal);
    assert!(matches!(&out, Outcome::Waiting), "{out:?}");
    let text = std::fs::read_to_string(&journal).unwrap();
    let ask = (text.lines())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|e| e["kind"] == "ask.waiting")
        .unwrap();
    let ask = ask["data"]["id"].as_str().unwrap_or("").to_string();
    assert!(text.contains("Are you sure?"), "{text}");
    leash::answer(&journal, &ask, "provide", Some(json!("approve")), "owner").unwrap();
    let out = play(&p, &journal);
    assert!(
        matches!(&out, Outcome::Done(v) if v.as_str().is_some_and(|s| s.starts_with("Sud (asking) heard: "))),
        "{out:?}\n{}",
        reasons(&journal)
    );
    // One run there for the task, however often this side looked.
    let turns = |j: &str| {
        let text = std::fs::read_to_string(j).unwrap();
        let of = |l: &&str| l.contains("\"kind\":\"agent.turn\"") && !l.contains("\"replayed\"");
        text.lines().filter(of).count()
    };
    assert_eq!(turns(&journal), 2);
    // An answer that is none it takes: said, and the run there is stopped.
    let p = accepted(&asked(
        r#"
workflow reply(question: Text, about: Text) -> Text { return "perhaps" }"#,
    ));
    let journal = scratch("remote-perhaps.jsonl");
    let out = play(&p, &journal);
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    let why = reasons(&journal);
    assert!(
        why.contains("Are you sure?") && why.contains("was answered \\\"perhaps\\\""),
        "{why}"
    );
}

#[test]
fn a_turn_asked_twice_begins_one_run() {
    let base = server();
    let p = accepted(&caller(&base, "", "desk(\"Sud\")", "heard.exists"));
    let mut host = LiveHost::new(&p.file);
    let mut agent = p.file.agent("desk").unwrap().clone();
    agent.url = Some(format!("{base}/desk/answer"));
    let tools = [ToolSpec {
        name: "submit".into(),
        description: String::new(),
        schema: json!({"type": "object", "properties": {"heard": {"type": "string"}}, "required": ["heard"]}),
    }];
    let messages = [Msg::User("What do you know?".into())];
    let given = json!({"company": "Sud", "mood": "calm"});
    let mut turn = |key: &str| {
        (&mut host as &mut dyn Host)
            .turn(&TurnRequest {
                conversation: None,
                agent: &agent,
                path: "main/ask_desk",
                task: "ask_desk",
                attempt: 1,
                turn: 0,
                system: "",
                goal: "What do you know?",
                reads: &[],
                wants: &leash::ast::Type::Text,
                asked: None,
                messages: &messages,
                tools: &tools,
                inputs: &Value::Null,
                scope: &Value::Null,
                stuck: 0,
                given: &given,
                key,
                halt: &Default::default(),
                begun: None,
                media: &[],
                same: Default::default(),
            })
            .unwrap()
    };
    // A process that died while it waited asks again under the same name
    // and finds the run it had begun; another attempt is another run.
    let (first, again, other) = (
        turn("run-1:1.1:0:0"),
        turn("run-1:1.1:0:0"),
        turn("run-1:1.1:1:0"),
    );
    assert_eq!(first.raw["run"], again.raw["run"]);
    assert_ne!(first.raw["run"], other.raw["run"]);
    assert_eq!(first.calls[0].name, "submit");
    assert_eq!(first.calls[0].args["heard"], "Sud (calm) heard: 17 letters");
}

#[test]
fn what_the_compiler_refuses_of_a_remote_agent() {
    let with = |agent: &str, task: &str| {
        format!(
            r#"
agent desk {{ {agent} on fail {{ notify owner "x" abort }} }}
tools web {{ use: [fetch] }}
use roles {{ owner }}
main() {{
  agent: desk
  task ask_desk -> heard: Text {{ goal: "Say" {task} ensure heard.exists }}
  ensure heard.exists
  return heard
}}"#
        )
    };
    accepted(&with(
        r#"provider: remote url: "https://desk.example.com/answer" key: DESK_KEY timeout: 5m"#,
        "",
    ));
    accepted(&with("provider: remote url: DESK_URL", ""));
    refused(
        &with("provider: remote", ""),
        "agent `desk` is `remote`: it needs the `url` of the endpoint",
    );
    for setting in [
        r#"model: "big""#,
        r#"system: "Be kind""#,
        "thinking: high",
        "max_tokens: 100",
    ] {
        refused(
            &with(
                &format!(r#"provider: remote url: "https://desk.example.com/answer" {setting}"#),
                "",
            ),
            "is said by the workflow on the other side",
        );
    }
    refused(
        &with(
            r#"provider: remote url: "https://desk.example.com/answer" timeout: 2d"#,
            "",
        ),
        "`timeout` is between 1s and 24h",
    );
    refused(
        &with(
            r#"provider: remote url: "https://desk.example.com/answer""#,
            "tools: [fetch]",
        ),
        "a remote agent, which works with its own tools: `tools: [fetch]` cannot be handed over",
    );
    refused(
        &with("provider: telepathy", ""),
        "unknown provider `telepathy` (anthropic, openai, local, http or remote)",
    );
}

/// A caller's answer says which asking it answers (`n`, as `asks` lists it), as the owner's
/// does: an answer of another asking is refused, and so is one of the wrong shape.
#[test]
fn an_exposed_answer_names_its_asking() {
    let base = server();
    let (code, run, _) = call("POST", &format!("{base}/said?wait=5"), &[], Some(json!({})));
    assert_eq!(code, 201, "{run}");
    let id = run["id"].as_str().unwrap().to_string();
    assert_eq!(run["asks"][0]["n"], 0, "{run}");
    let q = run["asks"][0]["ask"].as_str().unwrap().to_string();
    let answer = |n: u64, v: &str| {
        call(
            "POST",
            &format!("{base}/said/runs/{id}/answers"),
            &[],
            Some(json!({"ask": q, "n": n, "answer": "provide", "value": {"word": v}})),
        )
    };
    // An asking that is not open is refused, and nothing is recorded.
    let (code, v, _) = answer(1, "sent");
    assert_eq!(code, 409, "{v}");
    // No report as the program has it: whoever gave it is told so, and the
    // question stands as it stood.
    let (code, v, _) = answer(0, "maybe");
    assert_eq!(code, 400, "{v}");
    let why = v["error"].as_str().unwrap_or("");
    assert!(
        why.starts_with("the question wants Report: Report.word: expected a Said"),
        "{v}"
    );
    let (_, still, _) = call("GET", &format!("{base}/said/runs/{id}"), &[], None);
    assert_eq!(still["asks"][0]["n"], 0, "{still}");
    let (code, v, _) = answer(0, "sent");
    assert_eq!(code, 200, "{v}");
    // Said twice, it is the same answer; another is late.
    let (code, v, _) = answer(0, "sent");
    assert_eq!((code, v["again"].clone()), (200, json!(true)), "{v}");
    let (_, done, _) = call("GET", &format!("{base}/said/runs/{id}?wait=5"), &[], None);
    assert_eq!(done["result"], "sent", "{done}");
}

/// A caller asks to be kept until the run is over or asks it something: a
/// run that waits for another run is neither, and goes on while it waits.
#[test]
fn a_caller_is_kept_while_the_run_waits_for_another() {
    let (code, run, _) = call(
        "POST",
        &format!("{}/double?wait=20", server()),
        &[],
        Some(json!({"inputs": {"n": 21}})),
    );
    assert_eq!((code, &run["state"]), (201, &json!("done")), "{run}");
    assert_eq!(run["result"], 42, "{run}");
}
