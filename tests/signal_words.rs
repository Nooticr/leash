//! What a signal says beside its value: its own id, what it is about, where
//! it is from, when, until when, and whatever else. And the same between
//! programs, as CloudEvents: heard at a `webhook ... from cloudevents`, and
//! sent by an `events` block.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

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

/// Each test of the program, by its name, with what fails in it.
fn played(src: &str) -> Vec<(String, String)> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    assert!(!p.file.tests.is_empty());
    let run = |t: &leash::ast::TestDecl| leash::testing::run_test(&p.file, &p.plan, t);
    let of = |t: &leash::ast::TestDecl| (t.name.clone(), run(t).failures.join("\n"));
    p.file.tests.iter().map(of).collect()
}

/// Every test of the program passes.
fn passes(src: &str) {
    for (name, why) in played(src) {
        assert!(why.is_empty(), "{name}: {why}");
    }
}

/// An input of the name `received` is what is read by it, and a program that
/// only listens for signals has read nothing a stranger wrote.
#[test]
fn listening_alone_holds_a_program_to_nothing_more() {
    let src = r#"
use roles { owner }
type Order { id: Text, to: Text }
signal placed: Order
tools desk { url: "http://127.0.0.1:1/mcp" use: [look, send] }
workflow ship(received: Order) -> Text {
  on signal placed as owner
  call send(to: received.to) -> r: Text
  return r
}
main() -> Text { return "x" }
"#;
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let one = src.replace("received: Order", "o: Order");
    let of = |said: &str| one.replace("received.to", said);
    Program::parse(&of("received.first?.id ?? \"\""))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    refused(&of("received.first?.subject ?? \"\""), "untrusted");
    refused(&of("received(o)?.source ?? \"\""), "untrusted");
}

/// The failures of its first test.
fn fails(src: &str) -> String {
    played(src)[0].1.clone()
}

fn folder(name: &str, main: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-signal-words-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), main).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str], vars: &[(&str, &str)]) -> (i32, String) {
    let out = Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let said = text(&out.stdout) + &text(&out.stderr);
    (out.status.code().unwrap_or(-1), said)
}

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

fn serve(dir: &Path, vars: &[(&str, &str)]) -> Served {
    serve_at(dir, support_port::free_port(), vars)
}

fn serve_at(dir: &Path, port: u16, vars: &[(&str, &str)]) -> Served {
    let child = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let served = Served { child, port };
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    served
}

/// One request, and its answer: status, head and body.
fn call(
    port: u16,
    method: &str,
    at: &str,
    heads: &[(&str, &str)],
    body: &str,
) -> (u16, String, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut head = format!(
        "{method} {at} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nconnection: close\r\ncontent-length: {}\r\n",
        body.len()
    );
    for (k, v) in heads {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    s.write_all(format!("{head}\r\n{body}").as_bytes()).unwrap();
    let mut got = String::new();
    s.read_to_string(&mut got).unwrap();
    let (head, body) = got.split_once("\r\n\r\n").unwrap();
    let code = head.split(' ').nth(1).unwrap().parse().unwrap();
    let body = serde_json::from_str(body).unwrap_or(Value::String(body.to_string()));
    (code, head.to_ascii_lowercase(), body)
}

/// What each run of the folder that has ended gave, once there are `n`.
fn results(dir: &Path, n: usize) -> Vec<String> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let mut out: Vec<String> = vec![];
        for e in std::fs::read_dir(dir.join("runs"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let done = text
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .find(|e| e["kind"] == "run.done");
            out.extend(done.map(|e| e["data"]["output"].as_str().unwrap_or("").to_string()));
        }
        out.sort();
        if out.len() >= n || Instant::now() > until {
            return out;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

const SHOP: &str = r#"
use roles { owner, robot }

type Order { id: Text  total: Int }

signal order_placed: Order kept 1h
signal paid: Order
"#;

const SHIP: &str = r#"
workflow ship(o: Order) -> Text {
  on signal order_placed as robot
  skip o when (received(o).source ?? "") == "https://test.example"
  access { run: [owner, robot] }
  let r = received(o)
  if r == none { return "by hand" }
  return "{o.id} is {r.id}, about {r.subject ?? "-"}, from {r.source ?? "-"}, of {r.attributes.get("region") ?? "-"}"
}
"#;

#[test]
fn a_run_reads_what_came_with_the_signal_that_began_it() {
    passes(&format!(
        r#"{SHOP}{SHIP}
test "all that is said" {{
  run ship from signal order_placed(Order {{ id: "A7", total: 5 }}) {{
    id: "ev-1"
    subject: "orders/A7"
    source: "https://shop.example"
    attributes: Map {{ "region": "eu" }}
  }}
  expect result == "A7 is ev-1, about orders/A7, from https://shop.example, of eu"
}}

test "nothing is said" {{
  run ship from signal order_placed(Order {{ id: "A7", total: 5 }})
  expect result == "A7 is order_placed-test-1, about -, from -, of -"
}}
"#
    ));
    let said = fails(&format!(
        r#"{SHOP}{SHIP}
test "skipped" {{
  run ship from signal order_placed(Order {{ id: "A7", total: 5 }}) {{ source: "https://test.example" }}
  expect done
}}
"#
    ));
    assert!(said.contains("`ship` skips it"), "{said}");
    let said = fails(&format!(
        r#"{SHOP}{SHIP}
test "too late" {{
  run ship from signal order_placed(Order {{ id: "A7", total: 5 }}) {{ expires: "2020-01-01T00:00:00Z" }}
  expect done
}}
"#
    ));
    assert!(said.contains("past the moment it `expires`"), "{said}");
}

#[test]
fn a_wait_chooses_by_who_said_it_and_never_hears_what_has_expired() {
    passes(&format!(
        r#"{SHOP}
workflow follow(id: Text) -> Text {{
  access {{ run: [owner] }}
  wait for signal paid where p.id == id && (received(p).source ?? "") == "https://bank.example" timeout 2d -> p
  if p == none {{ return "never paid" }}
  let r = received(p)
  return "{{p.total}} by {{r.id}} on {{r.time}}"
}}

test "the bank says so" {{
  run follow(id: "A7") as owner
  signal paid(Order {{ id: "A7", total: 1 }}) {{ source: "https://evil.example" }}
  signal paid(Order {{ id: "A7", total: 5 }}) {{
    id: "pay-1"  source: "https://bank.example"  time: "2027-01-04T09:00:00Z"
  }}
  expect result == "5 by pay-1 on 2027-01-04T09:00:00Z"
}}

test "too late" {{
  run follow(id: "A7") as owner
  signal paid(Order {{ id: "A7", total: 5 }}) {{ source: "https://bank.example"  expires: "2020-01-01T00:00:00Z" }}
  later 3d
  expect result == "never paid"
}}
"#
    ));
}

/// The value may be none: what came with it is read once it is known to be
/// there.
#[test]
fn what_cannot_be_read_or_said_is_refused_before_the_run() {
    let wf = |body: &str| {
        format!("{SHOP}\nworkflow w(id: Text) -> Text {{\n  access {{ run: [owner] }}\n{body}\n  return id\n}}\n")
    };
    refused(
        &wf("  wait for signal paid timeout 1h -> p\n  say received(p).id"),
        "may be none",
    );
    refused(&wf("  say received(id)?.id ?? \"\""), "received(id)");
    refused(
        &wf("  emit paid(Order { id: id, total: 1 }) { about: \"x\" }"),
        "`about`",
    );
    refused(
        &wf("  emit paid(Order { id: id, total: 1 }) { subject: [id] }"),
        "`subject` of `emit paid`",
    );
    refused(
        &wf("  emit paid(Order { id: id, total: 1 }) { attributes: Map { \"a\": 1 } }"),
        "`attributes` of `emit paid`",
    );
    // An engine's own name for it is never shown.
    let why = Program::parse(&wf(
        "  wait for signal paid where received(p).source == \"x\" timeout 1h -> p",
    ))
    .err()
    .unwrap()
    .join("\n");
    assert!(!why.contains("_received"), "{why}");
}

/// Two runs that say the same event say it once.
#[test]
fn an_id_of_ones_own_is_one_event_whoever_says_it() {
    let dir = folder(
        "once",
        &format!(
            r#"{SHOP}{SHIP}
workflow sell(id: Text) -> Text {{
  access {{ run: [owner] }}
  emit order_placed(Order {{ id: id, total: 3 }}) {{ id: id }}
  return "sold {{id}}"
}}
"#
        ),
    );
    let sell = |n: &str, id: &str| {
        let journal = format!("runs/{n}.jsonl");
        let input = format!("{{\"id\": \"{id}\"}}");
        let args = [
            "run",
            ".",
            "--workflow",
            "sell",
            "--as",
            "owner",
            "--input",
            &input,
            "--journal",
            &journal,
        ];
        let (code, said) = leash(&dir, &args, &[]);
        assert_eq!(code, 0, "{said}");
        std::fs::read_to_string(dir.join(journal)).unwrap()
    };
    let first = sell("one", "A7");
    assert!(!first.contains("\"duplicate\""), "{first}");
    let again = sell("two", "A7");
    assert!(again.contains("\"duplicate\":true"), "{again}");
    sell("three", "A8");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        results(&dir, 5),
        [
            "A7 is A7, about -, from -, of -",
            "A8 is A8, about -, from -, of -",
            "sold A7",
            "sold A7",
            "sold A8"
        ]
    );
}

const EVENTS: &str = r#"
webhook "/events" from cloudevents key SW_KEY as robot {
  on "com.shop.order" o: Order where (received(o).source ?? "") != "https://other.example" emit order_placed(o)
  on "com.shop.renamed" o: Order emit order_placed(o) { subject: "renamed" }
}
"#;

fn event(id: &str, more: Value) -> Value {
    let mut e = json!({
        "specversion": "1.0", "id": id, "source": "https://shop.example", "type": "com.shop.order",
        "data": {"id": format!("O{id}"), "total": 3},
    });
    for (k, v) in more.as_object().into_iter().flatten() {
        e[k] = v.clone();
    }
    e
}

#[test]
fn cloudevents_are_heard_in_each_of_their_three_forms_once() {
    let dir = folder("heard", &format!("{SHOP}{EVENTS}{SHIP}"));
    let on = serve(&dir, &[("SW_KEY", "k1")]);
    let whole = (
        "content-type",
        "application/cloudevents+json; charset=utf-8",
    );
    let key = ("authorization", "Bearer k1");
    let post =
        |at: &str, heads: &[(&str, &str)], body: &str| call(on.port, "POST", at, heads, body);

    // Whoever does not show the key is told nothing and begins nothing.
    let one = event("1", json!({"subject": "orders/1", "region": "eu"})).to_string();
    for heads in [vec![whole], vec![whole, ("authorization", "Bearer k2")]] {
        assert_eq!(post("/events", &heads, &one).0, 401);
    }
    assert_eq!(post("/events?access_token=k2", &[whole], &one).0, 401);

    let (code, _, said) = post("/events", &[whole, key], &one);
    assert_eq!((code, &said["duplicate"]), (200, &json!(false)), "{said}");
    // The same by its headers, with the key in the address: it is known.
    let heads = [
        ("content-type", "application/json"),
        ("ce-specversion", "1.0"),
        ("ce-id", "1"),
        ("ce-source", "https://shop.example"),
        ("ce-type", "com.shop.order"),
    ];
    let (code, _, said) = post(
        "/events?access_token=k1",
        &heads,
        r#"{"id": "O1", "total": 3}"#,
    );
    assert_eq!((code, &said["duplicate"]), (200, &json!(true)), "{said}");
    // The same id from another source is another event.
    let many = json!([
        event("1", json!({"source": "https://second.example"})),
        event("2", json!({"source": "https://other.example"})),
        event("3", json!({"type": "com.shop.renamed", "subject": "old"})),
        event("4", json!({"expirytime": "2020-01-01T00:00:00Z"})),
    ]);
    let several = ("content-type", "application/cloudevents-batch+json");
    let (code, _, said) = post("/events", &[several, key], &many.to_string());
    assert_eq!(code, 200, "{said}");
    let all = said["events"].as_array().unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(all[1]["heard"], false);
    assert_eq!(all[3]["expired"], true);
    // What is no event is the sender's to mend.
    let (code, _, said) = post("/events", &[whole, key], r#"{"id": "1"}"#);
    assert_eq!(code, 400);
    assert!(
        said["error"].as_str().unwrap().contains("specversion"),
        "{said}"
    );

    assert_eq!(
        results(&dir, 3),
        [
            "O1 is 1, about -, from https://second.example, of -",
            "O1 is 1, about orders/1, from https://shop.example, of eu",
            "O3 is 3, about renamed, from https://shop.example, of -",
        ]
    );

    // Asked first whether it may be sent to at all.
    let asks = [
        ("webhook-request-origin", "events.example"),
        ("webhook-request-rate", "120"),
    ];
    let (code, head, _) = call(on.port, "OPTIONS", "/events", &asks, "");
    assert_eq!(code, 200);
    assert!(
        head.contains("webhook-allowed-origin: events.example"),
        "{head}"
    );
    assert!(head.contains("webhook-allowed-rate: *"), "{head}");
}

#[test]
fn an_event_is_played_in_a_test_by_its_type_or_whole() {
    passes(&format!(
        r#"{SHOP}{EVENTS}{SHIP}
test "by its type" {{
  run ship from webhook "/events" "com.shop.renamed" {{ id: "A1", total: 3 }}
  expect result.contains("about renamed, from test")
}}

test "whole" {{
  run ship from webhook "/events" {{
    specversion: "1.0", id: "e-1", source: "https://shop.example", type: "com.shop.order",
    subject: "orders/7", region: "eu", data: {{ id: "A1", total: 3 }}
  }}
  expect result == "A1 is e-1, about orders/7, from https://shop.example, of eu"
}}
"#
    ));
}

/// What a stranger wrote in an event's subject is a stranger's text.
#[test]
fn what_comes_with_an_event_does_not_reach_what_acts() {
    let with = |of: &str| {
        format!(
            r#"{SHOP}
webhook "/events" from cloudevents key SW_KEY as robot {{
  on "com.shop.order" o: Order emit order_placed(o)
}}
api shop {{
  url: "https://shop.example"
  tool refund(id: Text) acts post "/refunds" "Gives the money back."
}}
workflow w(o: Order) -> Text {{
  on signal order_placed as robot
  let r = received(o)
  if r != none {{ call refund(id: {of}) }}
  return "done"
}}
"#
        )
    };
    refused(&with("r.subject ?? \"\""), "subject");
    refused(&with("r.attributes.get(\"x\") ?? \"\""), "outside");
    // The name of the signal is the program's own.
    Program::parse(&with("r.signal")).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

/// Somebody else's service: takes what it is sent, and answers with what it
/// is told to.
struct Taker {
    port: u16,
    got: Arc<Mutex<Vec<(String, String)>>>,
}

fn taker(answers: &'static [u16]) -> Taker {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<(String, String)>>> = Default::default();
    let keep = got.clone();
    std::thread::spawn(move || {
        for (n, s) in l.incoming().enumerate() {
            let mut s = s.unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut bytes = vec![];
            let mut buf = [0u8; 4096];
            let (head, body) = loop {
                let k = s.read(&mut buf).unwrap_or(0);
                bytes.extend_from_slice(&buf[..k]);
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let whole = text.split_once("\r\n\r\n").and_then(|(h, b)| {
                    let h = h.to_ascii_lowercase();
                    let long = h
                        .split("content-length: ")
                        .nth(1)?
                        .lines()
                        .next()?
                        .parse()
                        .ok()?;
                    (b.len() >= long).then(|| (h, b.to_string()))
                });
                if let Some(w) = whole {
                    break w;
                }
                if k == 0 {
                    break (String::new(), String::new());
                }
            };
            let code = answers.get(n).or(answers.last()).copied().unwrap_or(204);
            keep.lock().unwrap().push((head, body));
            let _ = s.write_all(
                format!("HTTP/1.1 {code} X\r\ncontent-length: 4\r\nconnection: close\r\n\r\nwhat")
                    .as_bytes(),
            );
        }
    });
    Taker { port, got }
}

impl Taker {
    fn got(&self, n: usize) -> Vec<(String, String)> {
        let until = Instant::now() + Duration::from_secs(30);
        while self.got.lock().unwrap().len() < n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.got.lock().unwrap().clone()
    }
}

fn seller(more: &str) -> String {
    format!(
        r#"{SHOP}
events shop {{
  url: SW_URL
  key: SW_KEY
  source: "https://shop.example"
  send order_placed as "com.shop.order"
  {more}
}}
workflow sell(id: Text) -> Text {{
  access {{ run: [owner] }}
  emit order_placed(Order {{ id: id, total: 3 }}) {{ id: id  subject: "orders/{{id}}" }}
  emit paid(Order {{ id: id, total: 3 }})
  return "sold"
}}
"#
    )
}

fn sell(dir: &Path, id: &str, vars: &[(&str, &str)]) -> (i32, String) {
    let journal = format!("runs/{id}.jsonl");
    let input = format!("{{\"id\": \"{id}\"}}");
    let args = [
        "run",
        ".",
        "--as",
        "owner",
        "--input",
        &input,
        "--journal",
        &journal,
    ];
    leash(dir, &args, vars)
}

#[test]
fn what_a_run_says_is_sent_once_as_a_cloudevent() {
    let there = taker(&[204]);
    let url = format!("http://127.0.0.1:{}/in", there.port);
    let vars = [
        ("SW_URL", url.as_str()),
        ("SW_KEY", "k1"),
        ("NO_PROXY", "127.0.0.1"),
    ];
    let dir = folder("sent", &seller(""));
    let (code, said) = sell(&dir, "A1", &vars);
    assert_eq!(code, 0, "{said}");
    // Played again from its journal, it says nothing again.
    assert_eq!(sell(&dir, "A1", &vars).0, 0);
    let got = there.got(1);
    assert_eq!(got.len(), 1, "`paid` is not one it sends, and A1 goes once");
    let (head, body) = &got[0];
    assert!(head.starts_with("post /in "), "{head}");
    assert!(head.contains("authorization: bearer k1"), "{head}");
    assert!(
        head.contains("content-type: application/cloudevents+json"),
        "{head}"
    );
    let e: Value = serde_json::from_str(body).unwrap();
    assert_eq!(e["specversion"], "1.0");
    assert_eq!(e["id"], "order_placed/A1");
    assert_eq!(e["type"], "com.shop.order");
    assert_eq!(e["source"], "https://shop.example");
    assert_eq!(e["subject"], "orders/A1");
    assert_eq!(e["data"], json!({"id": "A1", "total": 3}));

    // By its headers, and the key under a name of the service's own.
    let dir = folder(
        "sent-heads",
        &seller("form: headers\n  header: \"X-Bus-Key\""),
    );
    assert_eq!(sell(&dir, "A 2", &vars).0, 0);
    let (head, body) = there.got(2)[1].clone();
    assert!(head.contains("ce-id: order_placed/a%202"), "{head}");
    assert!(head.contains("ce-type: com.shop.order"), "{head}");
    assert!(head.contains("x-bus-key: k1"), "{head}");
    assert!(!head.contains("authorization"), "{head}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"id": "A 2", "total": 3})
    );
}

/// The other side is down, then says no to the key, then takes it: the event
/// waits all that while. One it cannot read is left, and the next one goes.
#[test]
fn an_event_waits_until_it_is_taken_and_one_that_cannot_be_read_is_left() {
    let dir = folder("waits", &seller(""));
    let nobody = format!("http://127.0.0.1:{}/in", support_port::free_port());
    let vars = [
        ("SW_URL", nobody.as_str()),
        ("SW_KEY", "k1"),
        ("NO_PROXY", "127.0.0.1"),
    ];
    let (code, said) = sell(&dir, "B1", &vars);
    assert_eq!(code, 0, "the run is done all the same: {said}");
    assert!(said.contains("not sent"), "{said}");
    assert_eq!(sell(&dir, "B2", &vars).0, 0);
    assert_eq!(sell(&dir, "B3", &vars).0, 0);

    let there = taker(&[401, 503, 204, 422, 204]);
    let url = format!("http://127.0.0.1:{}/in", there.port);
    let vars = [
        ("SW_URL", url.as_str()),
        ("SW_KEY", "k1"),
        ("NO_PROXY", "127.0.0.1"),
    ];
    let _on = serve(&dir, &vars);
    let ids: Vec<String> = there
        .got(5)
        .iter()
        .map(|(_, b)| {
            serde_json::from_str::<Value>(b).unwrap()["data"]["id"]
                .as_str()
                .unwrap()
                .into()
        })
        .collect();
    assert_eq!(ids, ["B1", "B1", "B1", "B2", "B3"]);
    std::thread::sleep(Duration::from_millis(300));
    let kept = std::fs::read_to_string(dir.join("runs/events/shop.jsonl")).unwrap();
    assert!(
        kept.contains("\"refused\":") && kept.contains("422"),
        "{kept}"
    );
}

/// A server sends what a run says as it is said, and not at its next look,
/// five seconds later.
#[test]
fn a_server_sends_an_event_at_once() {
    let dir = folder("at-once", &seller(""));
    let there = taker(&[204]);
    let url = format!("http://127.0.0.1:{}/in", there.port);
    let vars = [
        ("SW_URL", url.as_str()),
        ("SW_KEY", "k1"),
        ("NO_PROXY", "127.0.0.1"),
        ("LEASH_TOKEN", "k"),
    ];
    let server = serve(&dir, &vars);
    let heads = [
        ("authorization", "Bearer k"),
        ("content-type", "application/json"),
    ];
    let began = Instant::now();
    for n in 1..=4 {
        let body = json!({"workflow": "sell", "as": "owner", "inputs": {"id": format!("Q{n}")}});
        let (code, _, said) = call(server.port, "POST", "/runs", &heads, &body.to_string());
        assert_eq!(code, 201, "{said}");
        assert_eq!(there.got(n).len(), n);
    }
    // Four looks are twenty seconds; a slow machine has half of them.
    let took = began.elapsed();
    assert!(took < Duration::from_secs(10), "{took:?}");
}

/// The type, the content type and the id of an event are the program's to
/// say, and it reads those of one it hears.
#[test]
fn an_event_goes_out_as_the_program_says_it_is() {
    let main = r#"
use roles { owner, robot }
type Order { id: Text }
signal placed: Order
signal note: Text
signal heard: Json
events bus { url: SW_URL  source: "https://a.example"  ids: own  form: headers  send placed as "com.order", note }
webhook "/events" from cloudevents key SW_KEY as robot { on any e: Json emit heard(e) }
workflow sell(o: Order) -> Text {
  access { run: [owner] }
  emit placed(o) { id: "evt-{o.id}"  type: "com.order.placed.v2" }
  emit note("<x/>") { attributes: Map { "datacontenttype": "application/xml", "dataschema": "https://a.example/x.xsd" } }
  return "sold"
}
workflow hears(h: Json) -> Text {
  access { run: [robot] }
  on signal heard as robot
  let r = received(h)
  return "{r?.type ?? "-"} {r?.attributes?.get("datacontenttype") ?? "-"} {r?.attributes?.get("dataschema") ?? "-"}"
}
test "what an event says of itself is read" {
  run hears from webhook "/events" { specversion: "1.0" id: "1" source: "https://b" type: "com.b.x" datacontenttype: "application/json" dataschema: "https://b/s" data: { a: 1 } }
  expect result == "com.b.x application/json https://b/s"
}
"#;
    passes(main);
    let there = taker(&[204]);
    let url = format!("http://127.0.0.1:{}/in", there.port);
    let dir = folder("says", main);
    let args = [
        "run",
        ".",
        "sell",
        "--as",
        "owner",
        "--input",
        "{\"o\":{\"id\":\"7\"}}",
        "--runs",
        "runs",
    ];
    let vars = [
        ("SW_URL", url.as_str()),
        ("SW_KEY", "k"),
        ("NO_PROXY", "127.0.0.1"),
    ];
    let (code, said) = leash(&dir, &args, &vars);
    assert_eq!(code, 0, "{said}");
    let got = there.got(2);
    let (head, body) = &got[0];
    assert!(head.contains("ce-id: evt-7\r\n"), "{head}");
    assert!(head.contains("ce-type: com.order.placed.v2"), "{head}");
    assert_eq!(body, "{\"id\":\"7\"}");
    let (head, body) = &got[1];
    assert!(head.contains("ce-type: note"), "{head}");
    assert!(head.contains("content-type: application/xml"), "{head}");
    assert!(
        head.contains("ce-dataschema: https://a.example/x.xsd"),
        "{head}"
    );
    assert!(!head.contains("ce-datacontenttype"), "{head}");
    assert_eq!(body, "<x/>");

    let with =
        |block: &str| main.replace("form: headers  send placed as \"com.order\", note", block);
    refused(&with("send placed as \"com.{o.id}\""), "`type`");
    refused(
        &main.replace(
            "source: \"https://a.example\"",
            "source: \"https://{day}.example\"",
        ),
        "events bus",
    );
    refused(&main.replace("ids: own", "ids: mine"), "`own`");
}

/// Taken back while it waits for a service that is down, a signal is not sent
/// when that is up again. Of one that has gone, it is said.
#[test]
fn a_signal_taken_back_before_it_is_sent_does_not_go() {
    let dir = folder("back", &seller(""));
    let nobody = format!("http://127.0.0.1:{}/in", support_port::free_port());
    let to = |url: &str| {
        [
            ("SW_URL", url.to_string()),
            ("SW_KEY", "k1".into()),
            ("NO_PROXY", "127.0.0.1".into()),
        ]
    };
    let sold = |id: &str, url: &str| {
        let vars = to(url);
        let vars = vars.each_ref().map(|(k, v)| (*k, v.as_str()));
        assert_eq!(sell(&dir, id, &vars).0, 0);
    };
    let drop = |more: &[&str]| {
        let args = [
            &["signals", ".", "drop", "order_placed"],
            more,
            &["--runs", "runs"],
        ]
        .concat();
        let (code, said) = leash(&dir, &args, &[]);
        assert_eq!(code, 0, "{said}");
        said
    };
    let there = taker(&[204]);
    let url = format!("http://127.0.0.1:{}/in", there.port);
    sold("C0", &url);
    assert_eq!(there.got(1).len(), 1);
    for id in ["C1", "C2", "C3"] {
        sold(id, &nobody);
    }
    // By the id it is kept under, or the one that the program gave it.
    assert!(drop(&["C1"]).contains("1 signal(s) `order_placed` taken back"));
    assert!(drop(&["order_placed/C3"]).contains("1 signal(s)"));
    assert!(drop(&["C9"]).contains("no signal `order_placed` with the id `C9`"));
    let said = drop(&["C0"]);
    assert!(
        said.contains("1 of them had been sent to `shop` already"),
        "{said}"
    );
    sold("C4", &url);
    let ids = |all: Vec<(String, String)>| -> Vec<String> {
        let of = |b: &str| serde_json::from_str::<Value>(b).unwrap()["data"]["id"].to_string();
        all.iter().map(|(_, b)| of(b)).collect()
    };
    let vars = to(&url);
    let _on = serve(&dir, &vars.each_ref().map(|(k, v)| (*k, v.as_str())));
    let mut got = ids(there.got(3));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(there.got(3).len(), 3);
    got.sort();
    assert_eq!(got, ["\"C0\"", "\"C2\"", "\"C4\""]);
}

#[test]
fn what_an_events_block_must_say_is_asked_for_by_the_compiler() {
    let with = |block: &str| format!("{SHOP}\n{block}\nmain() {{ say \"x\" }}\n");
    refused(&with("events e { send paid }"), "says where they go");
    refused(
        &with("events e { url: E_URL  send paid }"),
        "`source` says which program",
    );
    refused(
        &with("events e { url: E_URL  source: \"a\" }"),
        "it sends nothing",
    );
    refused(
        &with("events e { url: E_URL  source: \"a\"  send payd }"),
        "no signal `payd` (did you mean `paid`?)",
    );
    refused(
        &with("events e { url: \"ftp://x\"  source: \"a\"  send paid }"),
        "over `https`",
    );
    refused(
        &with("events e { url: \"kafka://x\"  source: \"a\"  send paid }"),
        "`send paid` names no topic: `send paid to \"...\"`",
    );
    refused(
        &with("events e { url: E_URL  source: \"a\"  send paid  form: both }"),
        "`form` is `whole`",
    );
    refused(
        &with("policy { egress allow [\"api.example\"] }\nevents e { url: \"https://bus.example\"  source: \"a\"  send paid }"),
        "events e is at",
    );
    // A server that could not send says so as it begins.
    let dir = folder("lacks", &seller(""));
    let (code, said) = leash(
        &dir,
        &["serve", ".", "--runs", "runs", "--port", "0"],
        &[("SW_KEY", "k")],
    );
    assert_ne!(code, 0);
    assert!(said.contains("`SW_URL` is not set"), "{said}");
}

fn accepted(src: &str) {
    if let Err(e) = Program::parse(src) {
        panic!("refused:\n{}\n{src}", e.join("\n"));
    }
}

/// How a program tells of a trail, and its side of what two programs share.
const TOLD: &str = r#"
use roles { owner, bus }
type Bill { id: Text }
fn told(all: List<Hop>) -> Text =
  all.map(h => "{h.name} {h.id} by {h.by} of {h.source ?? "us"} after {h.after.join("+")}").join(" | ")
"#;

fn beside(name: &str, form: &str, trail: &str, sends: &str) -> String {
    format!(
        r#"
events out {{ url: SW_URL  key: SW_KEY  source: "https://{name}.example"  form: {form}  {trail}  send {sends} }}
webhook "/in" from cloudevents key SW_KEY as bus {{ {trail} on any b: Bill emit came(b) }}
"#
    )
}

/// A signal goes from one program to another and back, and each reads all of
/// where it has been: also that it came of two.
#[test]
fn where_a_signal_has_been_goes_with_its_event() {
    for (form, trail) in [
        ("whole", "trail: shared"),
        ("headers", "trail: shared"),
        ("whole", ""),
    ] {
        let shop = format!(
            r#"{TOLD}
signal placed: Bill
signal paid: Bill
signal billed: Bill
signal came: Bill
signal closed: Bill
{}
workflow bill(o: Bill, p: Bill) -> Text {{
  on signal placed and paid where o.id == p.id as owner
  emit billed(o) {{ id: "b" }}
  // The answer of the other program, and with it what led to it.
  wait for signal came where c.id == o.id timeout 20s -> c
  emit closed(o) {{ id: "z" }}
  return "billed"
}}
workflow close(b: Bill) -> Text {{
  on signal closed as owner
  return told(received(b)?.trail ?? [])
}}
"#,
            beside("shop", form, trail, "billed")
        );
        let office = format!(
            r#"{TOLD}
signal came: Bill
signal stamped: Bill
{}
workflow stamp(b: Bill) -> Text {{
  on signal came as bus
  emit stamped(b) {{ id: "s" }}
  return told(received(b)?.trail ?? [])
}}
"#,
            beside("office", form, trail, "stamped")
        );
        let name = format!("trail-{form}-{}", trail.len());
        let (a, b) = (
            folder(&format!("{name}-shop"), &shop),
            folder(&format!("{name}-office"), &office),
        );
        let (at, to) = (support_port::free_port(), support_port::free_port());
        let on = |dir: &Path, port: u16, other: u16| {
            let url = format!("http://127.0.0.1:{other}/in");
            serve_at(
                dir,
                port,
                &[
                    ("SW_URL", url.as_str()),
                    ("SW_KEY", "k1"),
                    ("LEASH_TOKEN", "k"),
                    ("NO_PROXY", "127.0.0.1"),
                    ("LEASH_RETRY_SECS", "1"),
                ],
            )
        };
        let (_shop, _office) = (on(&a, at, to), on(&b, to, at));
        for (signal, id) in [("placed", "o"), ("paid", "p")] {
            let said = json!({"signal": signal, "value": {"id": "1"}, "as": "owner", "id": id});
            let key = [("authorization", "Bearer k")];
            let (code, _, got) = call(at, "POST", "/signals", &key, &said.to_string());
            assert!(code < 300, "{got}");
        }
        let there = results(&b, 1);
        let here = results(&a, 2);
        if trail.is_empty() {
            assert_eq!(there, ["came billed/b by bus of us after "]);
            assert!(!here[1].contains("example"), "{here:?}");
            continue;
        }
        let shop = "placed o by owner of S after  | paid p by owner of S after  | billed b by bill of S after o+p";
        let of = |s: &str| shop.replace(" of S", &format!(" of {s}"));
        assert_eq!(
            there,
            [format!(
                "{} | came billed/b by bus of us after b",
                of("https://shop.example")
            )],
            "{form}"
        );
        // What it said itself is its own, though it came back.
        let mine = shop.replace("of S", "of us");
        let mut all: Vec<&str> = here[1].split(" | ").collect();
        for own in mine.split(" | ").take(2) {
            assert!(all.contains(&own), "{own}: {here:?}");
            all.retain(|h| *h != own);
        }
        assert_eq!(
            all,
            [
                "billed b by bill of https://shop.example after o+p",
                "came billed/b by bus of https://office.example after b",
                "stamped s by stamp of https://office.example after billed/b",
                "came stamped/s by bus of us after s",
                "closed z by bill of us after o+p+stamped/s",
            ],
            "{form}"
        );
    }
}

/// What may not leave the program does not leave it in a trail; and what is
/// not sent keeps no event back.
#[test]
fn a_trail_is_held_to_the_data_rules_where_it_is_sent() {
    for (trail, rule, goes) in [
        ("", "*", 1),
        ("trail: shared", "*", 0),
        ("trail: shared", "out.billed", 0),
        ("trail: shared", "out.*", 0),
    ] {
        let there = taker(&[204]);
        let url = format!("http://127.0.0.1:{}/in", there.port);
        let src = format!(
            r#"{TOLD}
policy {{ deny emails to tool {rule} }}
signal placed: Bill
signal billed: Bill
events out {{ url: SW_URL  source: "https://shop.example"  {trail}  send billed }}
workflow bill(b: Bill) -> Text {{
  on signal placed as owner
  emit billed(b) {{ id: "b" }}
  return told(received(b)?.trail ?? [])
}}
"#
        );
        let dir = folder("held", &src);
        let vars = [("SW_URL", url.as_str()), ("NO_PROXY", "127.0.0.1")];
        let args = [
            "emit",
            ".",
            "placed",
            "--as",
            "owner",
            "--id",
            "ana@shop.example",
            "--value",
            r#"{"id": "1"}"#,
            "--runs",
            "runs",
        ];
        let (_, said) = leash(&dir, &args, &vars);
        // (The run goes on by itself, and sends once it is over.)
        let until = Instant::now() + Duration::from_secs(30);
        let mut kept = String::new();
        while !kept.contains("billed") && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
            kept = std::fs::read_to_string(dir.join("runs/events/out.jsonl")).unwrap_or_default();
        }
        assert_eq!(
            kept.contains("which the policy"),
            goes == 0,
            "{said}\n{kept}"
        );
    }
}

/// What an event says of where it has been, as a test plays it; and what is
/// no such thing begins a trail as if nothing had been said.
#[test]
fn an_event_goes_on_from_where_it_says_it_has_been() {
    let program = |trail: &str| {
        format!(
            r#"{TOLD}
signal came: Bill
webhook "/in" from cloudevents key SW_KEY as bus {{ {trail} on any b: Bill emit came(b) }}
workflow take(b: Bill) -> Text {{
  on signal came as bus
  return "{{told(received(b)?.trail ?? [])}}, {{received(b)?.attributes?.get("trail") ?? "-"}}"
}}
"#
        )
    };
    let plays = |shared: &str, said: &str, then: &str| {
        let src = format!(
            r#"{}
test "it comes" {{
  run take from webhook "/in" {{ specversion: "1.0", id: "e", source: "https://bank.example", type: "x", trail: r"""{said}""", data: {{ id: "1" }} }}
  expect result == r"""{then}"""
}}
"#,
            program(shared)
        );
        passes(&src);
    };
    let one = r#"[{"name":"paid","id":"7","by":"till","at":"2026-01-01T10:00:00+02:00"}]"#;
    plays(
        "trail: shared",
        one,
        "paid 7 by till of https://bank.example after  | came e by bus of us after 7, -",
    );
    // Not read where the program does not say so: an attribute as any other.
    plays("", one, &format!("came e by bus of us after , {one}"));
    for no in [
        "mountain",
        "[]",
        r#"[{"name":"paid"}]"#,
        r#"[{"name":"paid","id":"7","by":"till","at":"soon"}]"#,
        r#"[{"name":"paid","id":"7","by":["till"],"at":"2026-01-01T10:00:00Z"}]"#,
    ] {
        plays(
            "trail: shared",
            no,
            &format!("came e by bus of us after , {no}"),
        );
    }
    // Too long for an attribute, and no trail that is read here: left out.
    let long = format!("[{}]", vec![&one[1..one.len() - 1]; 20].join(","));
    plays("", &long, "came e by bus of us after , -");
}

#[test]
fn what_a_shared_trail_cannot_stand_in_is_refused() {
    let with = |more: &str| format!("{SHOP}\n{more}\n");
    refused(
        &with("events e { url: \"mqtt://x\"  source: \"a\"  form: plain  trail: shared  send paid to \"p\" }"),
        "`form: plain` sends the value alone",
    );
    refused(
        &with("events e { url: E_URL  source: \"a\"  trail: all  send paid }"),
        "`trail` is `shared`",
    );
    refused(
        &with("webhook \"/g\" from github key G_KEY as robot { trail: shared  on \"issues\" o: Order emit paid(o) }"),
        "only a CloudEvent says that",
    );
    // The names in it may be another program's words.
    let sent = |trail: &str| {
        format!(
            r#"{SHOP}
tools desk {{ url: "http://127.0.0.1:1/mcp" use: [send] }}
webhook "/in" from cloudevents key SW_KEY as robot {{ {trail} on any o: Order emit paid(o) }}
workflow take(o: Order) -> Text {{
  on signal paid as robot
  call send(to: received(o)?.trail?.first?.name ?? "") -> r: Text
  return r
}}
"#
        )
    };
    accepted(&sent(""));
    refused(&sent("trail: shared"), "untrusted");
}

const LEFT: &str = r#"
use roles { owner }
type Paid { id: Text, cents: Int }
type Job { id: Text, kind: Text }
signal paid: Paid
queue jobs: Job by id
workflow waits(id: Text) -> Text {
  access { run: [owner] }
  wait 3s
  wait for signal paid where p.id == id timeout 1s -> p
  return if p == none { "nobody" } else { "paid" }
}
"#;

/// Those kept are listed and taken back, and a part of a queue is cleared, by
/// a condition: on the command line and at the server.
#[test]
fn what_is_left_over_is_listed_and_taken_back() {
    let dir = folder("left", LEFT);
    let ok = |args: &[&str]| {
        let (code, said) = leash(&dir, args, &[]);
        assert_eq!(code, 0, "{args:?}: {said}");
        said
    };
    let wrong = |args: &[&str], why: &str| {
        let (code, said) = leash(&dir, args, &[]);
        assert!(code != 0 && said.contains(why), "{args:?}: {said}");
    };
    let server = serve(&dir, &[("LEASH_TOKEN", "k")]);
    let key = [("authorization", "Bearer k")];
    let ask = |method: &str, at: &str| call(server.port, method, at, &key, "");
    // Under way before the signals are said, and not at their wait yet.
    for id in ["a", "b", "c", "d"] {
        let body = json!({"workflow": "waits", "as": "owner", "inputs": {"id": id}}).to_string();
        let heads = [key[0], ("content-type", "application/json")];
        assert_eq!(call(server.port, "POST", "/runs", &heads, &body).0, 201);
    }
    for (id, cents) in [("a", 100), ("b", 200), ("c", 300), ("d", 400)] {
        let value = format!(r#"{{"id":"{id}","cents":{cents}}}"#);
        ok(&[
            "emit", ".", "paid", "--as", "owner", "--value", &value, "--id", id,
        ]);
        let kind = if cents < 300 { "old" } else { "new" };
        let item = format!(r#"{{"id":"{id}/1","kind":"{kind}"}}"#);
        ok(&["carried", ".", "jobs", "add", &item]);
    }
    let said = ok(&["signals", ".", "paid", "--where", "cents > 100"]);
    assert!(
        said.contains("3 kept") && !said.contains(r#""id":"a""#),
        "{said}"
    );
    wrong(
        &["signals", ".", "payed"],
        "no signal `payed`: the program has paid",
    );
    wrong(
        &["signals", ".", "--where", "cent > 1"],
        "reads `cent`, which none of these has",
    );
    ok(&["signals", ".", "drop", "paid", "a"]);
    assert!(ok(&["signals", "."]).contains("3 kept"));
    // The same delivery again is the same event, and for nobody.
    let again = [
        "emit",
        ".",
        "paid",
        "--as",
        "owner",
        "--value",
        r#"{"id":"a","cents":100}"#,
        "--id",
        "a",
    ];
    assert!(ok(&again).contains("was taken back"));

    wrong(
        &["carried", ".", "jobs", "drop"],
        "takes the id of an item, or `--where",
    );
    wrong(
        &["carried", ".", "jobs", "drop", "--where", "kid == 1"],
        "reads `kid`",
    );
    let said = ok(&[
        "carried",
        ".",
        "jobs",
        "drop",
        "--where",
        r#"kind == "old" && id != "a/1""#,
    ]);
    assert!(said.contains("1 item(s) of `jobs` dropped"), "{said}");

    assert_eq!(call(server.port, "GET", "/signals", &[], "").0, 401);
    let (code, _, v) = ask("GET", "/signals?name=paid&where=cents%20%3C%20400");
    assert_eq!(
        (code, v["signals"].as_array().unwrap().len()),
        (200, 2),
        "{v}"
    );
    assert_eq!(
        ask("DELETE", "/signals/paid?where=cents%20%3D%3D%20300").2["dropped"],
        1
    );
    assert_eq!(ask("DELETE", "/signals/paid/d").2["dropped"], 1);
    assert_eq!(ask("DELETE", "/signals/other").0, 400);
    assert_eq!(
        ask("DELETE", "/carried/jobs?where=kind%20%3D%3D%20%22old%22").2["dropped"],
        1
    );
    let left = ask("GET", "/carried/jobs").2;
    assert_eq!(left["items"].as_array().unwrap().len(), 2, "{left}");
    // A run that comes to its wait hears what is left, and nothing else.
    assert_eq!(results(&dir, 4), ["nobody", "nobody", "nobody", "paid"]);
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

const BOTH: &str = r#"
use roles { owner, warehouse }
type Order { id: Text, what: Text }
type Payment { order: Text, cents: Int }
signal order_placed: Order
signal order_paid: Payment

workflow ship(o: Order, p: Payment) -> Text {
  access { run: [warehouse] }
  on signal order_placed and order_paid where p.order == o.id && p.cents > 100 within 2d as warehouse
  return "{o.what} for {p.cents} ({received(o)?.id ?? "-"}, {received(p)?.id ?? "-"}, {received.len})"
}

workflow shop(id: Text) -> Text {
  access { run: [owner] }
  emit order_placed(Order { id: id, what: "tea" }) { id: "o-{id}" }
  emit order_paid(Payment { order: id, cents: 900 }) { id: "p-{id}" }
  return "sold"
}

test "both" {
  run ship from signal order_placed(Order { id: "a", what: "mug" }) { id: "A" } and order_paid(Payment { order: "a", cents: 300 })
  expect result == "mug for 300 (A, order_paid-test-1, 2)"
}

test "not of one order" {
  run ship from signal order_placed(Order { id: "a", what: "mug" }) and order_paid(Payment { order: "b", cents: 300 })
  expect refused
}

test "by its inputs" {
  run ship(o: Order { id: "a", what: "mug" }, p: Payment { order: "a", cents: 300 }) as warehouse
  expect result == "mug for 300 (order_placed-test-1, order_paid-test-1, 2)"
}
"#;

/// `on signal a and b where ...`: one run for one of each that belong
/// together, whichever comes first and whoever says them; and no signal is in
/// two runs.
#[test]
fn a_run_begins_once_several_signals_have_come() {
    let program = Program::parse(BOTH).unwrap();
    for t in &program.file.tests {
        let r = leash::testing::run_test(&program.file, &program.plan, t);
        assert!(r.failures.is_empty(), "{}: {:?}", t.name, r.failures);
    }
    let dir = folder("both", BOTH);
    let say = |signal: &str, value: &str, id: &str| {
        let args = [
            "emit", ".", signal, "--as", "owner", "--value", value, "--id", id,
        ];
        let (code, said) = leash(&dir, &args, &[]);
        assert_eq!(code, 0, "{said}");
        said
    };
    let order = |id: &str| format!(r#"{{"id":"{id}","what":"mug {id}"}}"#);
    let paid = |id: &str, cents: i64| format!(r#"{{"order":"{id}","cents":{cents}}}"#);
    assert!(say("order_paid", &paid("a", 300), "pa").contains("until the others are there"));
    assert!(say("order_placed", &order("b"), "ob").contains("until the others are there"));
    assert!(say("order_placed", &order("a"), "oa").contains("began ship as warehouse"));
    assert!(!say("order_placed", &order("a"), "oa").contains("began ship"));
    // Too little is paid; then enough.
    assert!(!say("order_paid", &paid("b", 5), "pb").contains("began ship"));
    assert!(say("order_paid", &paid("b", 500), "pb2").contains("began ship"));

    // Many said at once, at a server and beside it, by services and by runs.
    let server = serve(&dir, &[("LEASH_TOKEN", "k")]);
    let heads = [
        ("authorization", "Bearer k"),
        ("content-type", "application/json"),
    ];
    let post = |at: &str, body: Value| {
        let (code, _, v) = call(server.port, "POST", at, &heads, &body.to_string());
        assert!(code < 300, "{code} {v}");
    };
    std::thread::scope(|s| {
        let post = &post;
        for t in 0..4 {
            s.spawn(move || {
                for i in 0..5 {
                    let id = format!("t{t}-{i}");
                    let one = json!({"signal": "order_placed", "as": "owner", "id": format!("o{id}"),
                        "value": {"id": id, "what": "cup"}});
                    let two = json!({"signal": "order_paid", "as": "owner", "id": format!("p{id}"),
                        "value": {"order": id, "cents": 500}});
                    let (a, b) = if t % 2 == 0 { (one, two) } else { (two, one) };
                    post("/signals", a);
                    post("/signals", b);
                }
            });
        }
        s.spawn(move || {
            for i in 0..3 {
                post(
                    "/runs",
                    json!({"workflow": "shop", "as": "owner", "inputs": {"id": format!("s{i}")}}),
                );
            }
        });
    });
    // Two of `a` and `b`, twenty of services, three of runs, and those runs.
    let mut all = results(&dir, 2 + 20 + 3 + 3);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(results(&dir, 28).len(), 28);
    all.retain(|r| r != "sold");
    let whole = all.clone();
    all.dedup();
    assert_eq!((all.len(), whole.len()), (25, 25), "{all:?}");
    assert!(
        all.contains(&"mug a for 300 (oa, pa, 2)".to_string()),
        "{all:?}"
    );
    assert!(
        all.contains(&"mug b for 500 (ob, pb2, 2)".to_string()),
        "{all:?}"
    );
    assert!(
        all.contains(&"cup for 500 (ot3-4, pt3-4, 2)".to_string()),
        "{all:?}"
    );
    // What has met nobody yet is said.
    let follows = call(server.port, "GET", "/follows", &heads, "").2;
    let of = &follows["gathering"][0];
    assert_eq!(
        of["waiting_of"],
        json!({"order_placed": 0, "order_paid": 1}),
        "{follows}"
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn several_signals_are_the_inputs_in_their_order() {
    let with = |old: &str, new: &str| {
        assert!(BOTH.contains(old), "{old}");
        let src = BOTH.replacen(old, new, 1);
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    let line = "where p.order == o.id && p.cents > 100 within 2d as warehouse";
    for (old, new, why) in [
        (
            "order_placed and order_paid where",
            "order_paid and order_placed where",
            "the inputs are the signals, in the order they are named",
        ),
        (
            "order_placed and order_paid where",
            "order_placed and order_payed where",
            "did you mean `order_paid`",
        ),
        (
            line,
            "where p.cents > 100 as warehouse",
            "does not read `o`",
        ),
        (
            line,
            "as warehouse skip x when x.id == \"\"",
            "say in its `where` which of them belong together",
        ),
        (line, "as warehouse gather 2m", "takes no `gather`"),
        (
            line,
            "where p.cents + o.what.len as warehouse",
            "it must be true or false",
        ),
        (
            "access { run: [warehouse] }",
            "access { run: [warehouse] }\n  one per o.id",
            "`spawn` a workflow that is `one per o.id`",
        ),
        (
            ") and order_paid(Payment { order: \"b\", cents: 300 })",
            ")",
            "from signal order_placed(...) and order_paid(...)",
        ),
    ] {
        let said = with(old, new);
        assert!(said.contains(why), "not said `{why}` for `{new}`:\n{said}");
    }
}
