//! What a program sends to a message broker and hears there, by its `events`
//! blocks: `send order_placed o to "orders/{o.id}"`, `hear "parcels/#" as
//! carrier { ... }`.
//!
//! The broker is a small one of the test's own, that speaks what is needed of
//! MQTT. The clients of each broker are tried against real ones in
//! `tests/brokers.rs`, and the same program with each of them in the last
//! test here, which is asked for by name.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const SHOP: &str = r#"
use roles { shop, carrier }

type Order { id: Text  customer: Text }
type Parcel { number: Text  state: Text }

signal order_placed: Order
signal parcel_moved: Parcel

events shop {
  url: BROKER_URL
  source: "https://shop.example"
  send order_placed o as "com.example.order.placed" to "orders/{o.id}/placed"
  hear "parcels/#" as carrier {
    on "com.carrier.parcel" p: Parcel where p.state != "draft" emit parcel_moved(p)
    on "parcels/raw" p: Parcel emit parcel_moved(p) { subject: "raw" }
  }
}

workflow place(order: Order) -> Text {
  access { run: [shop] }
  emit order_placed(order)
  return "placed {order.id}"
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  let topic = received(p)?.attributes?.get("topic") ?? "?"
  return "{p.number} {p.state} at {topic}"
}
"#;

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

fn folder(name: &str, main: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-broker-events-{}", std::process::id()))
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

/// A server of the program, for as long as this is held.
struct Served(Child);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path, vars: &[(&str, &str)]) -> Served {
    let port = support_port::free_port();
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("log"))
        .unwrap();
    let child = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .spawn()
        .unwrap();
    Served(child)
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default()
}

fn until(dir: &Path, what: &str, ok: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !ok() {
        assert!(Instant::now() < end, "{what}\n{}", log(dir));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The results of the runs that signals began, in the order of the text.
fn followed(dir: &Path) -> Vec<String> {
    let Ok(all) = std::fs::read_dir(dir.join("runs")) else {
        return vec![];
    };
    let mut out = vec![];
    for e in all.flatten() {
        if !e.file_name().to_string_lossy().starts_with("sig-") {
            continue;
        }
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let lines = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok());
        for l in lines.filter(|l| l["kind"] == "run.done") {
            out.push(l["data"]["output"].as_str().unwrap_or("?").to_string());
        }
    }
    out.sort();
    out
}

fn file(dir: &Path, name: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(dir.join("runs/events").join(name)).unwrap_or_default();
    (text.lines())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

// ---- a broker ----

#[derive(Default)]
struct Session {
    filters: Vec<String>,
    /// What it was not heard to have taken yet.
    waits: Vec<(u16, String, Vec<u8>)>,
    line: Option<TcpStream>,
    next: u16,
}

#[derive(Default)]
struct Kept {
    sessions: HashMap<String, Session>,
    came: Vec<(String, Vec<u8>)>,
    signed: Vec<(String, String)>,
    away: bool,
}

/// What is needed of an MQTT broker: sessions that outlive a connection, and
/// messages given until they are said to be taken.
#[derive(Clone)]
struct Broker {
    kept: Arc<Mutex<Kept>>,
    port: u16,
}

fn text(b: &[u8], at: &mut usize) -> String {
    let n = u16::from_be_bytes([b[*at], b[*at + 1]]) as usize;
    let s = String::from_utf8(b[*at + 2..*at + 2 + n].to_vec()).unwrap();
    *at += 2 + n;
    s
}

fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let (mut out, mut n) = (vec![first], body.len());
    loop {
        let b = (n % 128) as u8;
        n /= 128;
        out.push(if n > 0 { b | 128 } else { b });
        if n == 0 {
            break;
        }
    }
    [&out, body].concat()
}

fn message(id: u16, topic: &str, body: &[u8]) -> Vec<u8> {
    let head = [&(topic.len() as u16).to_be_bytes(), topic.as_bytes()].concat();
    packet(0x32, &[&head, &id.to_be_bytes()[..], body].concat())
}

impl Broker {
    fn new() -> Broker {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let b = Broker {
            kept: Arc::default(),
            port: l.local_addr().unwrap().port(),
        };
        let me = b.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let me = me.clone();
                std::thread::spawn(move || me.speak(s));
            }
        });
        b
    }

    fn url(&self) -> String {
        format!("mqtt://127.0.0.1:{}", self.port)
    }

    fn speak(&self, mut s: TcpStream) -> Option<()> {
        let mut who = String::new();
        loop {
            let mut first = [0u8; 1];
            s.read_exact(&mut first).ok()?;
            let (mut n, mut shift) = (0usize, 0);
            loop {
                let mut b = [0u8; 1];
                s.read_exact(&mut b).ok()?;
                n |= ((b[0] & 127) as usize) << shift;
                shift += 7;
                if b[0] & 128 == 0 {
                    break;
                }
            }
            let mut body = vec![0u8; n];
            s.read_exact(&mut body).ok()?;
            let mut k = self.kept.lock().unwrap();
            if k.away {
                return None;
            }
            let mut at = 0;
            match first[0] >> 4 {
                1 => {
                    let flags = body[7];
                    at = 10;
                    who = text(&body, &mut at);
                    if flags & 0x80 != 0 {
                        let user = text(&body, &mut at);
                        let word = text(&body, &mut at);
                        k.signed.push((user, word));
                    }
                    let its = k.sessions.entry(who.clone()).or_default();
                    s.write_all(&packet(0x20, &[0, 0])).ok()?;
                    for (id, topic, body) in &its.waits {
                        s.write_all(&message(*id, topic, body)).ok()?;
                    }
                    its.line = s.try_clone().ok();
                }
                3 => {
                    let topic = text(&body, &mut at);
                    let id = [body[at], body[at + 1]];
                    let what = body[at + 2..].to_vec();
                    k.came.push((topic.clone(), what.clone()));
                    s.write_all(&packet(0x40, &id)).ok()?;
                    give(&mut k, &topic, &what);
                }
                4 => {
                    let id = u16::from_be_bytes([body[0], body[1]]);
                    let its = k.sessions.get_mut(&who)?;
                    its.waits.retain(|w| w.0 != id);
                }
                8 => {
                    let id = [body[0], body[1]];
                    let mut said = id.to_vec();
                    at = 2;
                    let its = k.sessions.get_mut(&who)?;
                    while at < body.len() {
                        let filter = text(&body, &mut at);
                        at += 1;
                        if !its.filters.contains(&filter) {
                            its.filters.push(filter);
                        }
                        said.push(1);
                    }
                    s.write_all(&packet(0x90, &said)).ok()?;
                }
                12 => s.write_all(&packet(0xd0, &[])).ok()?,
                14 => return None,
                other => panic!("a packet of sort {other}"),
            }
        }
    }

    /// Somebody else says something.
    fn say(&self, topic: &str, body: &str) {
        give(&mut self.kept.lock().unwrap(), topic, body.as_bytes());
    }

    fn event(&self, topic: &str, id: &str, data: Value) {
        let e = json!({"specversion": "1.0", "id": id, "source": "dhl",
                       "type": "com.carrier.parcel", "data": data});
        self.say(topic, &e.to_string());
    }

    fn came(&self) -> Vec<(String, Value)> {
        let k = self.kept.lock().unwrap();
        let read = |b: &Vec<u8>| serde_json::from_slice(b).unwrap();
        (k.came.iter()).map(|(t, b)| (t.clone(), read(b))).collect()
    }

    /// It is gone for a while, with every connection.
    fn away(&self, away: bool) {
        let mut k = self.kept.lock().unwrap();
        k.away = away;
        for s in k.sessions.values_mut() {
            if let Some(l) = s.line.take() {
                let _ = l.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    fn heard(&self) -> bool {
        let k = self.kept.lock().unwrap();
        k.sessions.values().any(|s| !s.filters.is_empty())
    }

    fn waiting(&self) -> usize {
        let k = self.kept.lock().unwrap();
        k.sessions.values().map(|s| s.waits.len()).sum()
    }
}

fn give(k: &mut Kept, topic: &str, body: &[u8]) {
    for s in k.sessions.values_mut() {
        let of = |f: &String| leash::broker::fits(leash::broker::Kind::Mqtt, f, topic);
        if !s.filters.iter().any(of) {
            continue;
        }
        s.next += 1;
        s.waits.push((s.next, topic.to_string(), body.to_vec()));
        if let Some(l) = &mut s.line {
            let _ = l.write_all(&message(s.next, topic, body));
        }
    }
}

// ---- what a program does with it ----

#[test]
fn a_program_hears_a_broker_and_sends_to_it() {
    let b = Broker::new();
    let d = folder("both", SHOP);
    let vars = [("BROKER_URL", b.url())];
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let held = serve(&d, &vars);
    until(&d, "it does not listen", || b.heard());
    let out = json!({"number": "P1", "state": "out"});
    b.event("parcels/1", "e1", out.clone());
    // The same event again, and one that nobody here is for.
    b.event("parcels/1", "e1", out);
    b.event("parcels/2", "e2", json!({"number": "P2", "state": "draft"}));
    // One that is no event, by the name of its topic; one that cannot be
    // read; and the next goes on.
    b.say("parcels/raw", r#"{"number":"P3","state":"in"}"#);
    b.say("parcels/raw", r#"{"number":3}"#);
    b.say("parcels/raw", "no json at all");
    b.event(
        "parcels/4/late",
        "e4",
        json!({"number": "P4", "state": "lost"}),
    );
    let want = [
        "P1 out at parcels/1",
        "P3 in at parcels/raw",
        "P4 lost at parcels/4/late",
    ];
    until(&d, "not all is heard", || followed(&d).len() >= 3);
    assert_eq!(followed(&d), want, "{}", log(&d));
    until(&d, "not all is taken", || b.waiting() == 0);
    let left = file(&d, "shop.refused.jsonl");
    assert_eq!(left.len(), 2, "{left:?}");
    assert_eq!(left[0]["topic"], "parcels/raw");
    assert_eq!(left[0]["body"], r#"{"number":3}"#);
    let why = left[1]["why"].as_str().unwrap();
    assert!(why.contains("not read as Parcel"), "{why}");

    // What comes while the server is down is kept by the broker for it.
    drop(held);
    b.say("parcels/raw", r#"{"number":"P5","state":"in"}"#);
    let _held = serve(&d, &vars);
    until(&d, "what came meanwhile is lost", || {
        followed(&d).contains(&"P5 in at parcels/raw".to_string())
    });

    // The other way: from any run of the folder, to where its value says.
    let inputs = r#"{"order":{"id":"A-17","customer":"Ana"}}"#;
    let args = ["run", ".", "--workflow", "place", "--as", "shop"];
    let args = [&args[..], &["--runs", "runs", "--input", inputs]].concat();
    let (code, said) = leash(&d, &args, &vars);
    assert_eq!(code, 0, "{said}");
    until(&d, "nothing was sent", || !b.came().is_empty());
    let (topic, e) = b.came().remove(0);
    assert_eq!(topic, "orders/A-17/placed");
    assert_eq!(e["type"], "com.example.order.placed");
    assert_eq!(e["source"], "https://shop.example");
    assert_eq!(e["data"], json!({"id": "A-17", "customer": "Ana"}));

    // A value fills in one word, and does not choose another topic.
    let inputs = r#"{"order":{"id":"x/../#","customer":"Eve"}}"#;
    let args = ["run", ".", "--workflow", "place", "--as", "shop"];
    let args = [&args[..], &["--runs", "runs", "--input", inputs]].concat();
    leash(&d, &args, &vars);
    until(&d, "it is not said to be refused", || {
        file(&d, "shop.jsonl")
            .iter()
            .any(|l| l["refused"].is_string())
    });
    assert_eq!(b.came().len(), 1);
    assert_eq!(left.len(), 2);
}

/// `form: plain`: what is in the message is the value, and no event is around
/// it. Heard again, it is known by its topic.
#[test]
fn a_value_goes_alone() {
    let b = Broker::new();
    let src = SHOP.replace("  source: \"https://shop.example\"", "  form: plain");
    let d = folder("plain", &src);
    let url = b.url();
    let vars = [("BROKER_URL", url.as_str())];
    let inputs = r#"{"order":{"id":"A-17","customer":"Ana"}}"#;
    let args = ["run", ".", "--workflow", "place", "--as", "shop"];
    let args = [&args[..], &["--runs", "runs", "--input", inputs]].concat();
    let (code, said) = leash(&d, &args, &vars);
    assert_eq!(code, 0, "{said}");
    let want = json!({"id": "A-17", "customer": "Ana"});
    assert_eq!(b.came(), [("orders/A-17/placed".to_string(), want)]);
    // MQTT 3.1.1 has no headers.
    let src = src.replace("/placed\"", "/placed\" headers { \"x-a\": o.id }");
    let src = src.replace("BROKER_URL", "\"mqtts://mq.example\"");
    refused(&src, "a message of MQTT 3.1.1 has no headers");
}

#[test]
fn a_broker_that_is_away_is_waited_for() {
    let b = Broker::new();
    let d = folder("away", SHOP);
    let url = b.url();
    let _held = serve(&d, &[("BROKER_URL", &url)]);
    until(&d, "it does not listen", || b.heard());
    b.away(true);
    b.event("parcels/1", "e1", json!({"number": "P1", "state": "out"}));
    let inputs = r#"{"order":{"id":"A-17","customer":"Ana"}}"#;
    let args = ["run", ".", "--workflow", "place", "--as", "shop"];
    let args = [&args[..], &["--runs", "runs", "--input", inputs]].concat();
    let (_, said) = leash(&d, &args, &[("BROKER_URL", &url)]);
    assert!(said.contains("events shop"), "{said}");
    until(&d, "nothing is said of it", || {
        log(&d).contains("it is tried again")
    });
    assert!(b.came().is_empty());
    b.away(false);
    until(&d, "what waited is lost", || {
        !followed(&d).is_empty() && b.came().len() == 1
    });
    assert_eq!(followed(&d), ["P1 out at parcels/1"]);
}

#[test]
fn of_two_servers_of_one_folder_one_listens() {
    let b = Broker::new();
    let d = folder("two", SHOP);
    let url = b.url();
    let one = serve(&d, &[("BROKER_URL", &url)]);
    until(&d, "it does not listen", || b.heard());
    let _two = serve(&d, &[("BROKER_URL", &url)]);
    until(&d, "the second does not begin", || {
        log(&d).matches("serving 2 workflow(s)").count() == 2
    });
    b.event("parcels/1", "e1", json!({"number": "P1", "state": "out"}));
    until(&d, "it is not heard", || followed(&d).len() == 1);
    // The other listens once the first is gone, under the same name.
    drop(one);
    b.event("parcels/2", "e2", json!({"number": "P2", "state": "out"}));
    until(&d, "nobody took over", || followed(&d).len() == 2);
    let k = b.kept.lock().unwrap();
    let ears = |s: &&Session| !s.filters.is_empty();
    assert_eq!(k.sessions.values().filter(ears).count(), 1);
}

#[test]
fn a_key_is_a_name_and_a_password_and_never_crosses_a_network_unhidden() {
    let b = Broker::new();
    let src = SHOP.replace(
        "url: BROKER_URL",
        "url: BROKER_URL\n  key: BROKER_KEY\n  group: \"desks\"",
    );
    let d = folder("key", &src);
    let url = b.url();
    let vars = [("BROKER_URL", url.as_str()), ("BROKER_KEY", "ana:wo:rd")];
    let _held = serve(&d, &vars);
    until(&d, "it does not listen", || b.heard());
    {
        let k = b.kept.lock().unwrap();
        assert_eq!(k.signed[0], ("ana".to_string(), "wo:rd".to_string()));
        let filters: Vec<&String> = k.sessions.values().flat_map(|s| &s.filters).collect();
        assert_eq!(filters, ["$share/desks/parcels/#"]);
    }
    // A server that could not speak to it does not begin.
    for (url, key, why) in [
        ("mqtt://mq.example", Some("ana:word"), "in clear text"),
        ("mqtt://mq.example", None, "`BROKER_KEY` is not set"),
        ("https://mq.example", Some("k"), "is of a message broker"),
        ("kafka://k.example", Some("a:b"), "a Kafka topic is letters"),
        (
            "nats://n.example",
            Some("a:b"),
            "in clear text, and anyone on the way",
        ),
    ] {
        let mut vars = vec![("BROKER_URL", url)];
        vars.extend(key.map(|k| ("BROKER_KEY", k)));
        let port = support_port::free_port().to_string();
        let args = ["serve", ".", "--runs", "other", "--port", &port];
        let (code, said) = leash(&d, &args, &vars);
        assert!(code != 0 && said.contains(why), "{url}: {said}");
    }
}

#[test]
fn a_test_plays_what_a_broker_brings() {
    let of = |tests: &str| format!("{SHOP}\n{tests}");
    let src = of(r#"
test "an event" {
  run follow from events shop "parcels/7" "com.carrier.parcel" { number: "P1", state: "out" }
  expect result == "P1 out at parcels/7"
}
test "a message that is no event" {
  run follow from events shop "parcels/raw" Parcel { number: "P1", state: "in" }
  expect result == "P1 in at parcels/raw"
}
test "one that does not hold" {
  run follow from events shop "parcels/7" "com.carrier.parcel" { number: "P1", state: "draft" }
  expect result == "x"
}
test "one that is not read" {
  run follow from events shop "parcels/raw" "a text"
  expect result == "x"
}
test "a signal that is sent" {
  run place(order: Order { id: "A", customer: "c" }) as shop
  expect emitted order_placed
}
"#);
    let all = played(&src);
    let why: Vec<&str> = all.iter().map(|(_, w)| w.as_str()).collect();
    assert_eq!((why[0], why[1], why[4]), ("", "", ""));
    assert!(why[2].contains("no line's `where` holds"), "{}", why[2]);
    assert!(why[3].contains("is not read as Parcel"), "{}", why[3]);
    let test = |line: &str| of(&format!("test \"t\" {{ {line} expect result == \"x\" }}"));
    refused(
        &test(r#"run follow from events shop "letters/7" "x" { number: "P", state: "s" }"#),
        "events shop hears nothing at \"letters/7\": it hears \"parcels/#\"",
    );
    refused(
        &test(r#"run follow from events desk "parcels/7" "x" { number: "P", state: "s" }"#),
        "no `events` block of the name `desk`",
    );
    refused(
        &test(
            r#"run follow from events shop "parcels/7" "com.carrier.parcle" { number: "P", state: "s" }"#,
        ),
        "hears `com.carrier.parcle` (did you mean `com.carrier.parcel`?)",
    );
}

#[test]
fn what_does_not_fit_a_broker_is_refused_by_the_compiler() {
    let at = |url: &str| SHOP.replace("url: BROKER_URL", &format!("url: \"{url}\""));
    Program::parse(&at("mqtt://mq.example")).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    refused(&at("https://e.example"), "`hear` is of a message broker");
    refused(&at("kafka://k.example"), "a Kafka topic is letters");
    refused(&at("mqttt://k.example"), "http");
    let with = |a: &str, b: &str| {
        assert!(SHOP.contains(a), "{a}");
        at("mqtt://mq.example").replace(a, b)
    };
    let to = " to \"orders/{o.id}/placed\"";
    refused(&with(to, ""), "`send order_placed` names no topic");
}

/// What goes out is what the runs say: a signal that only what is heard says
/// would never go, and that is refused.
#[test]
fn what_was_heard_is_not_sent_on_by_itself() {
    let more = r#"
events office {
  url: OFFICE_URL
  source: "https://office.example"
  send parcel_moved as "moved" to "office"
}
"#;
    refused(
        &format!("{SHOP}{more}"),
        "`parcel_moved` would never be sent: what goes out is what a run says with `emit`, and this signal is said by `events shop, hear \"parcels/#\"` alone",
    );
    let pass = SHOP.replace(
        "workflow place(order",
        "workflow correct(p: Parcel) -> Text {\n  emit parcel_moved(p)\n  return p.number\n}\n\nworkflow place(order",
    );
    assert_ne!(pass, SHOP);
    Program::parse(&format!("{pass}{more}")).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

#[test]
fn a_block_is_held_to_what_it_says() {
    let with = |a: &str, b: &str| {
        assert!(SHOP.contains(a), "{a}");
        SHOP.replace(a, b)
    };
    let to = "to \"orders/{o.id}/placed\"";
    refused(&with(to, "to \"orders/{x.id}\""), "`x`");
    refused(&with(to, "to \"orders/{o.idd}\""), "idd");
    refused(&with(to, "to o.id"), "between quotes");
    refused(&with(to, "to \"orders/\" + o.id"), "is one text");
    refused(&with("as carrier {", "as courier {"), "`courier`");
    refused(&with("as carrier {", "{"), "as whom the program hears it");
    refused(
        &with("\"parcels/#\"", "\"parcels/{x}\""),
        "nothing is filled in",
    );
    refused(
        &with("\"parcels/#\"", "\"parcels/#\", \"parcels/#\""),
        "is heard already",
    );
    refused(
        &with("emit parcel_moved(p) {", "emit parcel_mved(p) {"),
        "parcel_mved",
    );
    refused(
        &with("url: BROKER_URL", "url: BROKER_URL  group: \"a b\""),
        "`group` is a name",
    );
    // What a run says and the program would hear again from the broker.
    let back = with(to, "to \"orders\"").replace(
        "hear \"parcels/#\" as carrier {",
        "hear \"orders\" as carrier { on any o: Order emit order_placed(o) }\n  hear \"parcels/#\" as carrier {",
    );
    refused(&back, "would be told twice");
}

// ---- a service that speaks over a WebSocket ----

const FEED: &str = r#"
use roles { desk, feed }
type Price { of: Text  is: Number }
signal priced: Price
signal wanted: Price
events market {
  url: FEED_URL
  key: FEED_KEY
  source: "https://desk.example"
  subscribe: r"""{"op": "subscribe", "to": ["eur"]}"""
  hear "/prices?of=eur" as feed {
    on any p: Price where p.is / 10 > 0.1 emit priced(Price { of: p.of, is: p.is / 10 })
  }
  send wanted to "/orders"
}
workflow follow(p: Price) -> Text {
  on signal priced as feed
  return "{p.of} {p.is}"
}
workflow want(p: Price) -> Text {
  access { run: [desk] }
  emit wanted(p)
  return "asked"
}
"#;

type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// Speaks as such a service does, by the hand of this test: every connection
/// is greeted, `/prices` waits to be asked and says two prices, one of them
/// in three frames, then goes; `/orders` keeps what it is sent.
fn market() -> (u16, Asked) {
    fn read(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
        let mut head = [0u8; 2];
        s.read_exact(&mut head).ok()?;
        assert_eq!(head[1] & 0x80, 0x80, "a client masks what it says");
        let mut n = (head[1] & 0x7f) as usize;
        if n == 126 {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).ok()?;
            n = u16::from_be_bytes(b) as usize;
        }
        let mut mask = [0u8; 4];
        s.read_exact(&mut mask).ok()?;
        let mut body = vec![0u8; n];
        s.read_exact(&mut body).ok()?;
        (body.iter_mut().enumerate()).for_each(|(i, b)| *b ^= mask[i % 4]);
        Some((head[0] & 15, body))
    }
    fn say(s: &mut TcpStream, first: u8, body: &[u8]) -> Option<()> {
        s.write_all(&[&[first, body.len() as u8], body].concat())
            .ok()
    }
    fn speak(mut s: TcpStream, kept: Asked) -> Option<()> {
        let (mut head, mut b) = (vec![], [0u8; 1]);
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).ok()?;
            head.push(b[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let of = |name: &str| {
            let line = head
                .lines()
                .find(|l| l.to_lowercase().starts_with(&format!("{name}:")));
            line.map_or("", |l| l.split_once(':').unwrap().1.trim())
        };
        let path = head.split(' ').nth(1).unwrap().to_string();
        let word = of("authorization");
        kept.lock().unwrap().push((path.clone(), word.to_string()));
        if word != "Bearer feed-word" {
            s.write_all(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n")
                .ok()?;
            return None;
        }
        let accept = leash::endpoint::accept_key(of("sec-websocket-key"));
        let hello = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
        s.write_all(hello.as_bytes()).ok()?;
        while let Some((kind, body)) = read(&mut s) {
            match kind {
                9 => say(&mut s, 0x8a, &body)?,
                1 | 2 if path.starts_with("/v1/prices") => {
                    let mut k = kept.lock().unwrap();
                    k.push(("asked".into(), String::from_utf8(body).unwrap()));
                    let times = k.iter().filter(|(p, _)| p == "asked").count();
                    drop(k);
                    say(&mut s, 0x01, br#"{"of": "eur", "#)?;
                    say(&mut s, 0x89, b"still there?")?;
                    say(&mut s, 0x00, br#""is": "#)?;
                    say(&mut s, 0x80, format!("{times}5.5}}").as_bytes())?;
                    say(&mut s, 0x82, br#"{"of": "low", "is": 0.5}"#)?;
                    if times == 1 {
                        std::thread::sleep(Duration::from_millis(200));
                        return say(&mut s, 0x88, b"\x03\xe9going");
                    }
                }
                1 | 2 => {
                    let said = String::from_utf8(body).unwrap();
                    kept.lock().unwrap().push(("sent".into(), said));
                }
                _ => {}
            }
        }
        None
    }
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let asked = Asked::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || speak(s, kept));
        }
    });
    (port, asked)
}

#[test]
fn a_program_hears_a_websocket_and_sends_to_one() {
    let (port, asked) = market();
    let d = folder("market", FEED);
    let url = format!("ws://127.0.0.1:{port}/v1");
    let vars = [("FEED_URL", url.as_str()), ("FEED_KEY", "feed-word")];
    let held = serve(&d, &vars);
    // The first connection ends, and the next is told again what it wants.
    until(&d, "both prices", || followed(&d).len() == 2);
    drop(held);
    assert_eq!(followed(&d), ["eur 1.55", "eur 2.55"]);
    let of = |what: &str| -> Vec<String> {
        let all = asked.lock().unwrap();
        let its = all.iter().filter(|(p, _)| p == what);
        its.map(|(_, b)| b.clone()).collect()
    };
    assert_eq!(of("/v1/prices?of=eur"), ["Bearer feed-word"; 2]);
    assert_eq!(of("asked"), [r#"{"op": "subscribe", "to": ["eur"]}"#; 2]);
    let said = log(&d);
    assert!(said.contains("a WebSocket keeps nothing"), "{said}");
    assert!(said.contains("going (1001); it is tried again"), "{said}");
    let args = [
        "run",
        ".",
        "--workflow",
        "want",
        "--as",
        "desk",
        "--runs",
        "runs",
        "--input",
        r#"{"p": {"of": "usd", "is": 1.1}}"#,
    ];
    let (code, said) = leash(&d, &args, &vars);
    assert_eq!(code, 0, "{said}");
    let sent = of("sent");
    assert_eq!(sent.len(), 1, "{sent:?}");
    let e: Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(e["type"], "wanted");
    assert_eq!(e["data"], json!({"of": "usd", "is": 1.1}));
    // The wrong key.
    let d = folder("market-shut", FEED);
    let _held = serve(&d, &[("FEED_URL", &url), ("FEED_KEY", "other-word")]);
    until(&d, "it is told", || {
        log(&d).contains("does not let this program in")
    });
    assert!(!log(&d).contains("other-word"));
}

/// A WebSocket is opened with the token of a sign-in: one that is not known
/// there is had anew, and not shown again.
#[test]
fn a_websocket_is_opened_with_a_token_that_was_signed_in_for() {
    let (port, asked) = market();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let door = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (i, mut s) in l.incoming().flatten().enumerate() {
            let (mut all, mut b) = (vec![], [0u8; 4096]);
            while !String::from_utf8_lossy(&all).contains("client_credentials") {
                match s.read(&mut b) {
                    Ok(n) if n > 0 => all.extend_from_slice(&b[..n]),
                    _ => break,
                }
            }
            let word = if i == 0 { "old-word-1" } else { "feed-word" };
            let said = json!({ "access_token": word, "expires_in": 3600 }).to_string();
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len()).as_bytes());
        }
    });
    let how = format!(
        "oauth {{ token: \"http://127.0.0.1:{door}/token\"  client: FEED_ID  secret: FEED_KEY }}"
    );
    let d = folder("market-door", &FEED.replace("key: FEED_KEY", &how));
    let url = format!("ws://127.0.0.1:{port}/v1");
    let vars = [
        ("FEED_URL", url.as_str()),
        ("FEED_ID", "desk"),
        ("FEED_KEY", "a-secret-of-the-desk"),
    ];
    let held = serve(&d, &vars);
    until(&d, "both prices", || followed(&d).len() == 2);
    drop(held);
    let all = asked.lock().unwrap();
    let of = all.iter().filter(|(p, _)| p.starts_with("/v1/prices"));
    let shown: Vec<&str> = of.map(|(_, w)| w.as_str()).collect();
    assert_eq!(
        shown[..3],
        ["Bearer old-word-1", "Bearer feed-word", "Bearer feed-word"]
    );
    let said = log(&d);
    assert!(!said.contains("word"), "{said}");
}

#[test]
fn a_websocket_is_held_to_what_it_can_do() {
    let with = |a: &str, b: &str| {
        assert!(FEED.contains(a), "{a}");
        FEED.replace("url: FEED_URL", "url: \"wss://m.example\"")
            .replace(a, b)
    };
    let p = Program::parse(&with("source:", "header: \"X-Key\"\n  source:"));
    p.unwrap_or_else(|e| panic!("{}", e.join("\n")));
    refused(&with("source:", "group: \"d\"  source:"), "keeps none");
    refused(
        &with("source:", "form: headers  source:"),
        "a message of a WebSocket has none",
    );
    refused(&with("\"/orders\"", "\"orders\""), "a path of its address");
    refused(
        &with(
            "r\"\"\"{\"op\": \"subscribe\", \"to\": [\"eur\"]}\"\"\"",
            "\"{op}\"",
        ),
        "`subscribe` is said as it stands",
    );
    let other = FEED.replace("url: FEED_URL", "url: \"mqtt://m.example\"");
    refused(&other, "`subscribe` is of a WebSocket");
}

/// What stands in a block is worked out by the types of its values: a
/// division of numbers, a method of the program, one of a `Json`.
#[test]
fn what_a_block_works_out_has_its_type() {
    let src = r#"
use roles { bridge }
type R { x: Number  j: Json }
fn halved(n: Number) -> Number { n / 2 }
impl R { fn small(self) -> Number { self.x / 4 } }
signal a: R
signal b: Number
events shop {
  url: "mqtt5://127.0.0.1:1"
  source: "https://x.example"
  form: headers
  send a r to "t/{(r.x / 10).to_text}/{r.small()}" headers { "h": (r.x / 10), "i": r.j.at("k")?.to_text }
  hear "u" as bridge {
    on "one" r: R where r.x / 10 > 0.5 emit b(r.x / 10) { subject: "{r.x / 10}" }
    on "two" r: R where r.j.at("k") != none emit b(r.small())
    on any r: R emit b(halved(r.x)) { attributes: { n: "{r.x / 8}" } }
  }
}
webhook "/m" from token "x-key" key K as bridge {
  event: "x-event"
  on "reading" r: R where r.x / 10 > 1.0 emit b(r.small()) { id: "{r.x / 10}" }
}
workflow w(m: Number) -> Text { on signal b as bridge  return "{m}" }
test "one" {
  run w from events shop "u" "one" { x: 25.5, j: {} }
  expect result == "2.55"
}
test "two" {
  run w from events shop "u" "two" { x: 25.5, j: { k: 1 } }
  expect result == "6.375"
}
test "any" {
  run w from events shop "u" "three" { x: 25.5, j: {} }
  expect result == "12.75"
}
test "a webhook" {
  run w from webhook "/m" "reading" { x: 25.5, j: {} }
  expect result == "6.375"
}
"#;
    for (name, why) in played(src) {
        assert_eq!(why, "", "{name}");
    }
}

/// What strangers write at a broker does not reach what acts.
#[test]
fn what_a_broker_brings_is_untrusted() {
    let src = SHOP.replace(
        "workflow follow(p: Parcel) -> Text {",
        "tools mail { url: \"http://127.0.0.1:1/mcp\" use: [send] }\nworkflow act(p: Parcel) -> Text {\n  on signal parcel_moved as carrier\n  call send(to: p.state) -> r: Text\n  return r\n}\nworkflow follow(p: Parcel) -> Text {",
    );
    refused(&src, "what `events shop, hear \"parcels/#\"` hears");
}

/// Hears one parcel from a broker and sends one order, in the form and the
/// bytes that are said.
fn through(var: &str, url: &str, places: [&String; 4], n: &str, form: &str, data: &str) {
    use leash::broker::{self, Address, Out, Who};
    let [hear, one, send, sent] = places;
    let key = std::env::var(format!("{var}_KEY")).ok();
    let own = match key {
        Some(_) => "url: BROKER_URL\n  key: BROKER_KEY",
        None => "url: BROKER_URL",
    };
    let var = &format!("{var}{data}");
    let mut src = SHOP
        .replace("url: BROKER_URL", own)
        .replace("parcels/#", hear)
        .replace("orders/{o.id}/placed", send)
        .replace("source:", &format!("form: {form}\n  source:"));
    if !data.is_empty() {
        src = coded(&src, data);
    }
    let d = folder(var, &src);
    if !data.is_empty() {
        schemas(&d);
    }
    let who = |own: &str| Who {
        own: format!("{n}{own}"),
        group: None,
        keeps: None,
    };
    let a = Address::read(url, key.as_deref()).unwrap();
    let key = key.unwrap_or_default();
    let vars = [("BROKER_URL", url), ("BROKER_KEY", key.as_str())];
    let _held = serve(&d, &vars);
    std::thread::sleep(Duration::from_secs(4));
    let mut out = broker::sender(&a, &who("s")).unwrap();
    let parcel: &[u8] = match data {
        "avro" => b"\x04P1\x06out",
        "protobuf" => b"\x0a\x02P1\x12\x03out",
        _ => br#"{"number": "P1", "state": "out"}"#,
    };
    let sort = format!(
        "application/{}",
        if data.is_empty() { "json" } else { data }
    );
    // (Each time another, for a broker that takes an id once.)
    let own = format!("e1{n}");
    let mut e = json!({"specversion": "1.0", "id": own, "source": "dhl",
                       "type": "com.carrier.parcel", "datacontenttype": sort});
    let (headers, body) = match form {
        "whole" => {
            use base64::Engine as _;
            let b64 = base64::engine::general_purpose::STANDARD;
            e["data_base64"] = json!(b64.encode(parcel));
            let kind = "application/cloudevents+json".to_string();
            (
                vec![("content-type".to_string(), kind)],
                e.to_string().into_bytes(),
            )
        }
        _ => {
            let all = e.as_object().unwrap().iter();
            let all = all.filter(|(k, _)| *k != "datacontenttype");
            let all = all.map(|(k, v)| (format!("ce-{k}"), v.as_str().unwrap().to_string()));
            let all = all.chain([("content-type".to_string(), sort.clone())]);
            (all.collect(), parcel.to_vec())
        }
    };
    for id in [&own, &format!("{own}-again")] {
        let m = Out {
            to: one,
            key: None,
            id,
            headers: &headers,
            body: &body,
        };
        out.send(&m).unwrap_or_else(|e| panic!("{var}: {e:?}"));
    }
    until(&d, var, || !followed(&d).is_empty());
    if a.kind == broker::Kind::Kafka {
        // (Which makes a topic when something is first sent to it.)
        let m = Out {
            to: sent,
            key: None,
            id: "0",
            headers: &[],
            body: b"0",
        };
        out.send(&m).unwrap_or_else(|e| panic!("{var}: {e:?}"));
    }
    let mut ears = broker::hearer(&a, std::slice::from_ref(sent), &who("h")).unwrap();
    // (Kafka tells a new group where it begins once it is let in; what was
    // there before is of the last time.)
    for _ in 0..8 {
        ears.next(Duration::from_millis(500)).unwrap();
    }
    let inputs = r#"{"order":{"id":"A-17","customer":"Ana"}}"#;
    let args = ["run", ".", "--workflow", "place", "--as", "shop"];
    let args = [&args[..], &["--runs", "runs", "--input", inputs]].concat();
    let (code, said) = leash(&d, &args, &vars);
    assert_eq!(code, 0, "{var}: {said}");
    let end = Instant::now() + Duration::from_secs(20);
    let m = loop {
        if let Some(m) = ears.next(Duration::from_millis(500)).unwrap() {
            break m;
        }
        assert!(Instant::now() < end, "{var}: nothing came\n{}", log(&d));
    };
    let events = leash::webhook::of_message(&m, None).unwrap();
    assert_eq!(events[0].name, "com.example.order.placed", "{var}");
    let bytes = (events[0].raw.as_ref()).map(|r| r.bytes.clone().unwrap());
    match data {
        "avro" => assert_eq!(bytes.unwrap(), b"\x08A-17\x06Ana", "{var}"),
        "protobuf" => assert_eq!(bytes.unwrap(), b"\x0a\x04A-17\x12\x03Ana", "{var}"),
        _ => assert_eq!(events[0].body, json!({"id": "A-17", "customer": "Ana"})),
    }
    assert_eq!(followed(&d).len(), 1, "{var}: {:?}", followed(&d));
    assert!(!d.join("runs/events/shop.refused.jsonl").exists());
}

/// The program with types that say how their values go in bytes.
fn coded(src: &str, data: &str) -> String {
    let from = |t: &str| match data {
        "avro" => format!("type {t} from \"shop.avsc#{t}\""),
        _ => format!("type {t} from \"shop.proto#{t}\""),
    };
    let own = [
        ("type Order { id: Text  customer: Text }", from("Order")),
        ("type Parcel { number: Text  state: Text }", from("Parcel")),
        ("  source:", format!("  data: {data}\n  source:")),
    ];
    own.iter().fold(src.to_string(), |s, (a, b)| {
        assert!(s.contains(a), "{a}");
        s.replacen(a, b, 1)
    })
}

fn schemas(d: &Path) {
    let record = |name: &str, a: &str, b: &str| {
        json!({"type": "record", "name": name, "namespace": "shop", "fields": [
            {"name": a, "type": "string"}, {"name": b, "type": "string"}]})
    };
    let both = json!([
        record("Order", "id", "customer"),
        record("Parcel", "number", "state")
    ]);
    std::fs::write(d.join("shop.avsc"), both.to_string()).unwrap();
    let proto = "syntax = \"proto3\"; package shop;
        message Order { string id = 1; string customer = 2; }
        message Parcel { string number = 1; string state = 2; }";
    std::fs::write(d.join("shop.proto"), proto).unwrap();
}

/// The same program with each real broker:
///
///   LEASH_TEST_AMQP=amqp://127.0.0.1 ... cargo test --test broker_events -- --ignored
#[test]
#[ignore]
fn the_same_with_each_real_broker() {
    use leash::broker::{self, Address};
    let n = format!(
        "t{}x{}",
        std::process::id(),
        leash::inbox::now_ms() % 1_000_000
    );
    let of = |var: &str| std::env::var(var).ok();
    let mut tried = 0;
    for (var, hear, one, send, sent) in [
        (
            "LEASH_TEST_MQTT",
            format!("{n}/parcels/#"),
            format!("{n}/parcels/7"),
            format!("{n}/orders/{{o.id}}"),
            format!("{n}/orders/A-17"),
        ),
        (
            "LEASH_TEST_AMQP",
            format!("amq.topic/{n}.parcels.#"),
            format!("amq.topic/{n}.parcels.7"),
            format!("amq.topic/{n}.orders.{{o.id}}"),
            format!("amq.topic/{n}.orders.A-17"),
        ),
        (
            "LEASH_TEST_NATS",
            format!("{n}.parcels.>"),
            format!("{n}.parcels.7"),
            format!("{n}.orders.{{o.id}}"),
            format!("{n}.orders.A-17"),
        ),
        (
            "LEASH_TEST_KAFKA",
            format!("{n}.parcels"),
            format!("{n}.parcels"),
            format!("{n}.orders"),
            format!("{n}.orders"),
        ),
        (
            "LEASH_TEST_REDIS",
            format!("{n}:parcels"),
            format!("{n}:parcels"),
            format!("{n}:orders:{{o.id}}"),
            format!("{n}:orders:A-17"),
        ),
        (
            "LEASH_TEST_MQTT5",
            format!("{n}/parcels/#"),
            format!("{n}/parcels/7"),
            format!("{n}/orders/{{o.id}}"),
            format!("{n}/orders/A-17"),
        ),
        (
            "LEASH_TEST_ACTIVEMQ",
            format!("{n}.parcels"),
            format!("{n}.parcels"),
            format!("{n}.orders.{{o.id}}"),
            format!("{n}.orders.A-17"),
        ),
        (
            "LEASH_TEST_SQS",
            format!("{n}-parcels"),
            format!("{n}-parcels"),
            format!("{n}-orders-{{o.id}}"),
            format!("{n}-orders-A-17"),
        ),
        (
            "LEASH_TEST_PUBSUB",
            format!("{n}-parcels"),
            format!("{n}-parcels"),
            format!("{n}-orders-{{o.id}}"),
            format!("{n}-orders-A-17"),
        ),
        (
            "LEASH_TEST_STOMP",
            format!("/topic/{n}.parcels.*"),
            format!("/topic/{n}.parcels.7"),
            format!("/topic/{n}.orders.{{o.id}}"),
            format!("/topic/{n}.orders.A-17"),
        ),
        (
            "LEASH_TEST_STOMP_ACTIVE",
            format!("/queue/{n}.parcels"),
            format!("/queue/{n}.parcels"),
            format!("/queue/{n}.orders.{{o.id}}"),
            format!("/queue/{n}.orders.A-17"),
        ),
        (
            "LEASH_TEST_PULSAR",
            format!("{n}-parcels"),
            format!("{n}-parcels"),
            format!("{n}-orders-{{o.id}}"),
            format!("{n}-orders-A-17"),
        ),
        (
            "LEASH_TEST_MERCURE",
            format!("https://shop.example/{n}/parcels"),
            format!("https://shop.example/{n}/parcels"),
            format!("https://shop.example/{n}/orders/{{o.id}}"),
            format!("https://shop.example/{n}/orders/A-17"),
        ),
    ] {
        let Some(url) = of(var) else { continue };
        tried += 1;
        // Two of them have nothing that nobody made.
        for place in [&one, &sent] {
            let a = Address::read(&url, None).unwrap();
            let host = format!("http://{}", a.hosts[0]);
            match a.kind {
                broker::Kind::Sqs => {
                    ureq::post(&host)
                        .set("x-amz-target", "AmazonSQS.CreateQueue")
                        .set("content-type", "application/x-amz-json-1.0")
                        .set("authorization", "AWS4-HMAC-SHA256 Credential=k/20260101/us-east-1/sqs/aws4_request, SignedHeaders=host, Signature=0")
                        .send_string(&json!({"QueueName": place}).to_string())
                        .unwrap();
                }
                broker::Kind::PubSub => {
                    ureq::put(&format!("{host}/v1/projects/{}/topics/{place}", a.path))
                        .send_string("{}")
                        .unwrap();
                }
                _ => {}
            }
        }
        for (i, data) in ["", "avro", "protobuf"].into_iter().enumerate() {
            let kind = Address::read(&url, None).unwrap().kind;
            // MQTT 3 and an update of a hub have no headers, and what goes
            // over SQS is text.
            let bare = matches!(kind, broker::Kind::Mqtt | broker::Kind::Mercure);
            let whole = bare || (i > 0 && kind == broker::Kind::Sqs);
            let form = ["headers", "whole"][whole as usize];
            let places = [&hear, &one, &send, &sent];
            through(var, &url, places, &format!("{n}{i}"), form, data);
        }
    }
    assert!(tried > 0, "no broker is named");
}
