//! Brokers that an `events` block signs in to with a token (`oauth { ... }`),
//! and Anypoint MQ, which is a web service: here a small one of the test's
//! own, that speaks what MuleSoft publishes of its Broker API.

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

const DESK: &str = r#"use roles { shop, carrier }

type Order { id: Text, customer: Text }
type Parcel { number: Text, state: Text }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  url:  MQ_URL
  key:  MQ_KEY
  form: headers
  source: "https://shop.example"
  send order_placed as "com.example.order.placed" to "orders"
  hear "parcels" as carrier { on "com.carrier.parcel" p: Parcel emit parcel_moved(p) }
}

workflow place(order: Order) -> Text {
  access { run: [shop] }
  emit order_placed(order)
  return "placed {order.id}"
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return "{p.number} {p.state}"
}
"#;

fn folder(name: &str, main: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-more-brokers-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), main).unwrap();
    d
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
    let mut log = std::fs::OpenOptions::new();
    let log = log.create(true).append(true).open(dir.join("log")).unwrap();
    let child = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .spawn();
    Served(child.unwrap())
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

/// The results of the runs that signals began.
fn followed(dir: &Path) -> Vec<String> {
    let all = std::fs::read_dir(dir.join("runs"))
        .into_iter()
        .flatten()
        .flatten();
    let all = all.filter(|e| e.file_name().to_string_lossy().starts_with("sig-"));
    let mut out = vec![];
    for e in all {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let lines = (text.lines()).filter_map(|l| serde_json::from_str::<Value>(l).ok());
        for l in lines.filter(|l| l["kind"] == "run.done") {
            out.push(l["data"]["output"].as_str().unwrap_or("?").to_string());
        }
    }
    out.sort();
    out
}

fn place(d: &Path, id: &str, vars: &[(&str, &str)]) {
    let inputs = json!({"order": {"id": id, "customer": "Ana"}}).to_string();
    let args = ["run", ".", "--workflow", "place", "--as", "shop"];
    let out = Command::new(BIN)
        .args(args)
        .args(["--runs", "runs", "--input", &inputs])
        .current_dir(d)
        .envs(vars.iter().copied())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
}

/// What waits in the queue `parcels`: until when it is held for whoever was
/// given it, and under which lock.
struct Waits {
    id: String,
    message: Value,
    held: Option<(Instant, String)>,
}

#[derive(Default)]
struct Kept {
    /// How many tokens were given, and how many of them are over.
    tokens: usize,
    over: usize,
    asked: Vec<String>,
    /// To the queue `orders`.
    came: Vec<(String, Value)>,
    parcels: Vec<Waits>,
    locks: usize,
}

struct Mq {
    port: u16,
    kept: Arc<Mutex<Kept>>,
}

const AT: &str = "/api/v1/organizations/shop-1/environments/test-1/destinations/";

impl Mq {
    fn new() -> Mq {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let kept = Arc::new(Mutex::new(Kept::default()));
        let k = kept.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let k = k.clone();
                std::thread::spawn(move || while Mq::one(&s, &k).is_some() {});
            }
        });
        Mq { port, kept }
    }

    /// Every token it gave so far is refused from now on.
    fn tokens_are_over(&self) {
        let mut k = self.kept.lock().unwrap();
        k.over = k.tokens;
    }

    fn url(&self) -> String {
        format!("anypointmq+http://127.0.0.1:{}/shop-1/test-1", self.port)
    }

    /// One request, and what is said to it.
    fn one(mut s: &TcpStream, kept: &Mutex<Kept>) -> Option<()> {
        let (mut head, mut b) = (vec![], [0u8; 1]);
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).ok()?;
            head.push(b[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let of = |name: &str| -> String {
            let mut its = head.lines().filter_map(|l| l.split_once(':'));
            let its = its.find(|(n, _)| n.eq_ignore_ascii_case(name));
            its.map(|(_, v)| v.trim().to_string()).unwrap_or_default()
        };
        let mut body = vec![0u8; of("content-length").parse().unwrap_or(0)];
        s.read_exact(&mut body).ok()?;
        let mut words = head.split(' ');
        let (method, path) = (words.next()?, words.next()?);
        let (code, said) = Mq::answer(method, path, &of("authorization"), &body, kept);
        let said = match said {
            Value::Null => String::new(),
            v => v.to_string(),
        };
        let head = format!("HTTP/1.1 {code} -\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{said}", said.len());
        s.write_all(head.as_bytes()).ok()
    }

    fn answer(method: &str, path: &str, word: &str, body: &[u8], k: &Mutex<Kept>) -> (u16, Value) {
        let text = String::from_utf8_lossy(body).into_owned();
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        if path == "/api/v1/authorize" || path == "/token" {
            let mut k = k.lock().unwrap();
            k.asked.push(format!("{path} {text}"));
            if !text.contains("client_secret=desk-word") {
                return (401, json!({"message": "Unauthorized"}));
            }
            k.tokens += 1;
            let one = format!("tok-{}", k.tokens);
            return (
                200,
                json!({"access_token": one, "token_type": "bearer", "expires_in": 3600}),
            );
        }
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<&str> = match path.strip_prefix(AT) {
            Some(rest) => rest.split('/').collect(),
            None => return (404, json!({"message": "no such environment"})),
        };
        let end = Instant::now() + Duration::from_secs(20);
        let of = |name: &str| -> u64 {
            let mut its = query.split('&').filter_map(|p| p.split_once('='));
            let its = its.find(|(n, _)| *n == name);
            its.map_or(0, |(_, v)| v.parse().unwrap())
        };
        loop {
            let mut k = k.lock().unwrap();
            let given = word.strip_prefix("Bearer tok-");
            let given = given.and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
            if given <= k.over || given > k.tokens {
                return (401, json!({"message": "Unauthorized"}));
            }
            match (method, &parts[..]) {
                ("PUT", ["orders", "messages", id]) => {
                    k.came.push((id.to_string(), v));
                    return (201, json!({"messageId": id, "status": "successful"}));
                }
                ("GET", ["parcels", "messages"]) => {
                    let ttl = Duration::from_millis(of("lockTtl"));
                    k.locks += 1;
                    let lock = format!("lock {}", k.locks);
                    let now = Instant::now();
                    let free = |w: &&mut Waits| w.held.as_ref().is_none_or(|(t, _)| *t < now);
                    let mut out = vec![];
                    for w in k
                        .parcels
                        .iter_mut()
                        .filter(free)
                        .take(of("batchSize") as usize)
                    {
                        w.held = Some((now + ttl, lock.clone()));
                        let mut m = w.message.clone();
                        m["headers"] = json!({"messageId": w.id, "lockId": lock});
                        out.push(m);
                    }
                    if !out.is_empty() {
                        return (200, json!(out));
                    }
                    if of("pollingTime") == 0 || now > end {
                        return (204, Value::Null);
                    }
                }
                ("DELETE", ["parcels", "messages", id]) => {
                    let lock = v["lockId"].as_str();
                    let its =
                        |w: &Waits| w.id == *id && w.held.as_ref().map(|(_, l)| l.as_str()) == lock;
                    let n = k.parcels.len();
                    k.parcels.retain(|w| !its(w));
                    return match k.parcels.len() < n {
                        true => (204, Value::Null),
                        false => (404, json!({"message": "no such lock"})),
                    };
                }
                ("DELETE", ["parcels", "messages", id, "locks", lock]) => {
                    let lock = lock.replace("%20", " ");
                    for w in k.parcels.iter_mut().filter(|w| w.id == *id) {
                        w.held.take_if(|(_, l)| *l == lock);
                    }
                    return (204, Value::Null);
                }
                _ => return (404, json!({"statusMessage": "no such destination"})),
            }
            drop(k);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn parcel(&self, id: &str, state: &str) {
        let message = json!({
            "headers": {},
            "properties": {"ce-id": id, "ce-type": "com.carrier.parcel", "ce-source": "x", "ce-specversion": "1.0", "contentType": "application/json"},
            "body": json!({"number": id, "state": state}).to_string(),
        });
        self.kept.lock().unwrap().parcels.push(Waits {
            id: id.into(),
            message,
            held: None,
        });
    }
}

#[test]
fn a_program_hears_anypoint_mq_and_sends_to_it() {
    let mq = Mq::new();
    let d = folder("mq", DESK);
    let url = mq.url();
    let vars = [("MQ_URL", url.as_str()), ("MQ_KEY", "desk-id:desk-word")];
    mq.parcel("P1", "out");
    let held = serve(&d, &vars);
    until(&d, "the first is not heard", || followed(&d).len() == 1);
    // Its token is over: another is asked for, and what waits is not lost.
    mq.tokens_are_over();
    mq.parcel("P2", "in");
    until(&d, "the second is not heard", || followed(&d).len() == 2);
    assert_eq!(followed(&d), ["P1 out", "P2 in"]);
    until(&d, "they are not taken", || {
        mq.kept.lock().unwrap().parcels.is_empty()
    });
    place(&d, "A-17", &vars);
    place(&d, "A 18/é", &vars);
    until(&d, "nothing was sent", || {
        mq.kept.lock().unwrap().came.len() == 2
    });
    drop(held);
    let k = mq.kept.lock().unwrap();
    let (id, m) = &k.came[0];
    assert_eq!(m["headers"]["messageId"], id.as_str());
    let body: Value = serde_json::from_str(m["body"].as_str().unwrap()).unwrap();
    assert_eq!(body, json!({"id": "A-17", "customer": "Ana"}));
    assert_eq!(m["properties"]["ce-type"], "com.example.order.placed");
    assert_ne!(*id, k.came[1].0);
    assert!(k.asked[0]
        .starts_with("/api/v1/authorize grant_type=client_credentials&client_id=desk-id&"));
    let said = log(&d);
    assert!(
        !said.contains("desk-word") && !said.contains("tok-"),
        "{said}"
    );
}

/// A server that ends lets others have what it was given and did not take.
#[test]
fn what_a_server_was_given_and_did_not_take_is_free_again() {
    use leash::broker::{self, Address, Who};
    let mq = Mq::new();
    let a = Address::read(&mq.url(), Some("desk-id:desk-word")).unwrap();
    (0..3).for_each(|i| mq.parcel(&format!("P{i}"), "out"));
    let who = Who {
        own: "leash-desk-in".into(),
        group: None,
        keeps: None,
    };
    let mut h = broker::hearer(&a, &["parcels".into()], &who).unwrap();
    let wait = Duration::from_secs(10);
    let one = h.next(wait).unwrap().unwrap();
    h.took(&one.mark).unwrap();
    let two = h.next(wait).unwrap().unwrap();
    drop(h);
    let mut h = broker::hearer(&a, &["parcels".into()], &who).unwrap();
    let mut ids = vec![];
    for _ in 0..2 {
        let m = h.next(wait).unwrap().unwrap();
        h.took(&m.mark).unwrap();
        ids.push(m.id.unwrap());
    }
    ids.sort();
    assert_eq!(ids, ["P1", "P2"]);
    assert!(ids.contains(&two.id.unwrap()));
    assert!(mq.kept.lock().unwrap().parcels.is_empty());
    // What is not there is said before anything waits for it.
    let Err(why) = broker::hearer(&a, &["parcel".into()], &who) else {
        panic!("there is no such queue");
    };
    assert!(
        why.contains("\"parcel\"") && why.contains("no such destination"),
        "{why}"
    );
    let a = Address::read(&mq.url(), Some("desk-id:other-word")).unwrap();
    let Err(why) = broker::hearer(&a, &["parcels".into()], &who) else {
        panic!("it has the wrong word");
    };
    assert!(
        why.contains("does not let this program in") && !why.contains("other-word"),
        "{why}"
    );
}

/// `oauth { ... }` of a block that speaks to a broker: its token goes where a
/// password would, and one that is over is had anew.
#[test]
fn a_block_signs_in_to_its_broker() {
    let mq = Mq::new();
    let how = format!(
        "oauth {{ token: \"http://127.0.0.1:{}/token\"  client: MQ_ID  secret: MQ_KEY }}",
        mq.port
    );
    let d = folder("door", &DESK.replace("key:  MQ_KEY", &how));
    let url = mq.url();
    let vars = [
        ("MQ_URL", url.as_str()),
        ("MQ_ID", "desk-id"),
        ("MQ_KEY", "desk-word"),
    ];
    mq.parcel("P1", "out");
    let _held = serve(&d, &vars);
    until(&d, "the first is not heard", || followed(&d).len() == 1);
    mq.tokens_are_over();
    mq.parcel("P2", "in");
    until(&d, "the second is not heard", || followed(&d).len() == 2);
    place(&d, "A-17", &vars);
    until(&d, "nothing was sent", || {
        mq.kept.lock().unwrap().came.len() == 1
    });
    let k = mq.kept.lock().unwrap();
    assert!(
        k.asked.iter().all(|a| a.starts_with("/token ")),
        "{:?}",
        k.asked
    );
    assert!(!log(&d).contains("tok-"), "{}", log(&d));
}

/// What each of the brokers can do and cannot, said by the compiler.
#[test]
fn a_block_is_held_to_what_its_broker_can_do() {
    let with = |url: &str, more: &str, to: &str, hears: &str| {
        DESK.replace("MQ_URL", &format!("\"{url}\""))
            .replace("  key:  MQ_KEY\n", more)
            .replace("to \"orders\"", &format!("to \"{to}\""))
            .replace("hear \"parcels\"", &format!("hear \"{hears}\""))
    };
    let fine = |src: &str| {
        if let Err(e) = Program::parse(src) {
            panic!("{}\n{src}", e.join("\n"));
        }
    };
    let no = |src: &str, why: &str| match Program::parse(src) {
        Ok(_) => panic!("accepted, and should not for `{why}`:\n{src}"),
        Err(e) => assert!(e.iter().any(|e| e.contains(why)), "{why}\n{}", e.join("\n")),
    };
    let key = "  key: MQ_KEY\n";
    let door = "  oauth { token: \"https://in.example/token\"  client: MQ_ID  secret: MQ_KEY }\n";
    let hub = "mercure://hub.example/.well-known/mercure";
    let topic = "https://shop.example/parcels";
    for (url, to, hears) in [
        ("stomps://mq.example", "/topic/orders", "/topic/parcels.*"),
        (
            "pulsar+ssl://mq.example",
            "orders",
            "persistent://shop/desk/parcels",
        ),
        ("anypointmq://mq-eu.example/o/e", "orders", "parcels"),
        ("kafkas://k.example", "orders", "parcels"),
        ("amqps://mq.example", "shop/orders", "shop/parcels.#"),
        ("mqtt5s://mq.example", "orders", "parcels/+"),
        ("tls://nats.example", "orders", "parcels.>"),
    ] {
        fine(&with(url, key, to, hears));
        fine(&with(url, door, to, hears));
        // A signature is of a web request.
        let aws = "  aws { id: A  secret: B  region: \"x\"  service: \"y\" }\n";
        no(
            &with(url, aws, to, hears),
            "is no web address, and is signed in to with `oauth { ... }`",
        );
        no(
            &with(url, "  header: \"X\"\n  key: MQ_KEY\n", to, hears),
            "`header` says where the key goes in a web request",
        );
    }
    // An update of a hub has no headers.
    no(&with(hub, key, topic, topic), "`form: headers`");
    let whole = |src: String| src.replace("  form: headers\n", "");
    fine(&whole(with(hub, key, topic, topic)));
    let group = "  key: MQ_KEY\n  group: \"desks\"\n";
    no(
        &whole(with(hub, group, topic, topic)),
        "a Mercure hub gives each message to all who listen",
    );
    no(
        &with("anypointmq://mq.example/o/e", group, "a", "b"),
        "share the messages of an Anypoint MQ queue as it is",
    );
    fine(&with("pulsar+ssl://mq.example", group, "a", "b"));
    no(
        &with("pulsar+ssl://mq.example", key, "a/b", "b"),
        "a topic of Pulsar is a name",
    );
    no(
        &with("stomps://mq.example", key, "/topic/a.*", "/topic/b"),
        "a message goes to one topic",
    );
    no(
        &with("stomps://mq.example", key, "/topic/a", "/topic/b/+"),
        "`+` is MQTT's sign",
    );
}
