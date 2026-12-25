//! The clients of the message brokers against real ones.
//!
//!   LEASH_TEST_MQTT=mqtt://127.0.0.1:1883 LEASH_TEST_AMQP=amqp://127.0.0.1 \
//!   LEASH_TEST_NATS=nats://127.0.0.1:4222 LEASH_TEST_KAFKA=kafka://127.0.0.1:9092 \
//!   cargo test --test brokers -- --ignored
//!
//! The same is asked of each. What a program does with them is in
//! `tests/broker_events.rs`, against a broker of the test's own.

use leash::broker::{self, Address, Came, Hearer, Kind, Mark, Not, Out, Who};
use std::time::{Duration, Instant};

fn url(var: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| panic!("{var} names the broker"))
}

fn fresh(tag: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let at = leash::inbox::now_ms() % 100_000_000;
    format!("{tag}{}x{at}x{n}", std::process::id())
}

fn who(own: &str, group: Option<&str>) -> Who {
    Who {
        own: own.into(),
        group: group.map(String::from),
    }
}

/// A place nobody used, as this broker names one, and a filter that hears it.
fn place(kind: Kind) -> (String, String) {
    let n = fresh("t");
    match kind {
        Kind::Mqtt => (format!("{n}/eu/placed"), format!("{n}/+/placed")),
        // (An exchange every RabbitMQ has.)
        Kind::Amqp => (
            format!("amq.topic/{n}.eu.placed"),
            format!("amq.topic/{n}.*.placed"),
        ),
        Kind::Nats => (format!("{n}.eu.placed"), format!("{n}.*.placed")),
        Kind::Kafka => (n.clone(), n),
    }
}

fn next(h: &mut dyn Hearer) -> Came {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(m) = h.next(Duration::from_millis(500)).unwrap() {
            return m;
        }
        assert!(Instant::now() < until, "nothing came");
    }
}

fn quiet(h: &mut dyn Hearer) {
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        assert_eq!(h.next(Duration::from_millis(300)).unwrap(), None);
    }
}

fn headers(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn goes_and_comes(a: &Address) {
    let kind = a.kind;
    let (to, at) = place(kind);
    let me = fresh("leash-");
    let who1 = who(&me, None);
    let mut s = broker::sender(a, &who1).unwrap();
    if kind == Kind::Kafka {
        // (The first message makes the topic.)
        s.send(&Out {
            to: &to,
            key: None,
            id: "0",
            headers: &[],
            body: b"before",
        })
        .unwrap();
    }
    let mut h = broker::hearer(a, std::slice::from_ref(&at), &who1).unwrap();
    let hs = headers(&[
        ("content-type", "application/json"),
        ("ce-type", "com.example.placed"),
    ]);
    let mut say = |id: &str, body: &[u8]| {
        s.send(&Out {
            to: &to,
            key: Some("ana"),
            id,
            headers: &hs,
            body,
        })
        .unwrap()
    };
    let big = vec![b'x'; 700_000];
    say("1", b"one");
    say("2", b"");
    say("3", &big);
    let one = next(h.as_mut());
    assert_eq!(one.body, b"one");
    let sent = match kind {
        Kind::Amqp => to.split_once('/').unwrap().1,
        _ => &to,
    };
    assert_eq!(one.topic, sent);
    if kind != Kind::Mqtt {
        assert_eq!(
            one.headers["ce-type"], "com.example.placed",
            "{:?}",
            one.headers
        );
        assert_eq!(one.headers["content-type"], "application/json");
        assert!(one.id.is_some() || kind == Kind::Nats, "{one:?}");
    }
    h.took(&one.mark).unwrap();
    let two = next(h.as_mut());
    assert_eq!(two.body, b"");
    h.took(&two.mark).unwrap();
    // The third is heard, and not dealt with: the server dies.
    let three = next(h.as_mut());
    assert_eq!(three.body.len(), big.len());
    drop(h);
    say("4", b"four");
    if kind == Kind::Nats && three.mark == Mark::None {
        return;
    }
    // It is given again, and what was sent while nobody listened.
    let mut h = broker::hearer(a, std::slice::from_ref(&at), &who1).unwrap();
    let mut got = vec![];
    while got.len() < 2 {
        let m = next(h.as_mut());
        h.took(&m.mark).unwrap();
        got.push(m);
    }
    got.sort_by_key(|m| m.body.len());
    assert_eq!(got[0].body, b"four");
    assert_eq!(got[1].body.len(), big.len());
    if kind != Kind::Mqtt {
        assert_eq!(got[1].id, three.id, "the same when it is given again");
    }
    quiet(h.as_mut());
    drop(h);
    let mut h = broker::hearer(a, &[at], &who1).unwrap();
    quiet(h.as_mut());
}

/// Two servers of one group: each message goes to one of them.
fn shared(a: &Address) {
    let (to, at) = place(a.kind);
    let group = fresh("desks");
    let mut s = broker::sender(a, &who(&fresh("s"), None)).unwrap();
    if a.kind == Kind::Kafka {
        s.send(&Out {
            to: &to,
            key: None,
            id: "0",
            headers: &[],
            body: b"before",
        })
        .unwrap();
    }
    let hears = |n: usize| {
        let (a, at, w) = (a.clone(), at.clone(), who(&fresh("leash-"), Some(&group)));
        std::thread::spawn(move || {
            let mut h = broker::hearer(&a, &[at], &w).unwrap();
            let until = Instant::now() + Duration::from_secs(14);
            let mut got = vec![];
            while Instant::now() < until {
                if let Some(m) = h.next(Duration::from_millis(200)).unwrap() {
                    h.took(&m.mark).unwrap();
                    got.push(String::from_utf8(m.body).unwrap());
                }
            }
            (n, got)
        })
    };
    let (one, two) = (hears(1), hears(2));
    std::thread::sleep(Duration::from_secs(7));
    for i in 0..60 {
        let body = format!("{i:02}");
        s.send(&Out {
            to: &to,
            key: None,
            id: &body,
            headers: &[],
            body: body.as_bytes(),
        })
        .unwrap();
    }
    let (one, two) = (one.join().unwrap().1, two.join().unwrap().1);
    let mut all = [one.clone(), two.clone()].concat();
    all.sort();
    let want: Vec<String> = (0..60).map(|i| format!("{i:02}")).collect();
    assert_eq!(all, want, "{} and {}", one.len(), two.len());
    assert!(
        !one.is_empty() && !two.is_empty(),
        "{} and {}",
        one.len(),
        two.len()
    );
}

fn at(var: &str) -> Address {
    Address::read(&url(var), None).unwrap()
}

#[test]
#[ignore = "needs an MQTT broker: LEASH_TEST_MQTT"]
fn mqtt() {
    goes_and_comes(&at("LEASH_TEST_MQTT"));
    shared(&at("LEASH_TEST_MQTT"));
}

/// What a topic keeps is one message, however often somebody begins to listen.
#[test]
#[ignore = "needs an MQTT broker: LEASH_TEST_MQTT"]
fn mqtt_gives_what_a_topic_keeps_with_the_same_id() {
    use std::io::{Read, Write};
    let a = at("LEASH_TEST_MQTT");
    let topic = fresh("kept");
    // (By hand: Leash sends none that are kept.)
    let mut c = std::net::TcpStream::connect(&a.hosts[0]).unwrap();
    c.write_all(b"\x10\x0e\x00\x04MQTT\x04\x02\x00\x00\x00\x02kk")
        .unwrap();
    c.read_exact(&mut [0; 4]).unwrap();
    let mut p = vec![0x31, (topic.len() + 4) as u8, 0, topic.len() as u8];
    p.extend(topic.as_bytes());
    p.extend(b"on");
    c.write_all(&p).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let mut ids = vec![];
    for _ in 0..2 {
        let mut h =
            broker::hearer(&a, std::slice::from_ref(&topic), &who(&fresh("l"), None)).unwrap();
        let m = next(h.as_mut());
        assert_eq!(m.body, b"on");
        ids.push(m.id.unwrap());
    }
    assert_eq!(ids[0], ids[1]);
}

#[test]
#[ignore = "needs a RabbitMQ: LEASH_TEST_AMQP"]
fn amqp() {
    goes_and_comes(&at("LEASH_TEST_AMQP"));
    shared(&at("LEASH_TEST_AMQP"));
}

#[test]
#[ignore = "needs a RabbitMQ: LEASH_TEST_AMQP"]
fn amqp_says_what_is_not_there() {
    let a = at("LEASH_TEST_AMQP");
    let Err(m) = broker::hearer(&a, &["no-such-queue".into()], &who("x", None)) else {
        panic!("there is none")
    };
    assert!(
        m.contains("no queue 'no-such-queue'") && m.contains("exchange/key"),
        "{m}"
    );
    let mut s = broker::sender(&a, &who("x", None)).unwrap();
    let Err(Not::Yet(m)) = s.send(&Out {
        to: "no-such-queue",
        key: None,
        id: "1",
        headers: &[],
        body: b"x",
    }) else {
        panic!("nobody has it")
    };
    assert!(m.contains("there is no queue"), "{m}");
    let Err(Not::Yet(m)) = s.send(&Out {
        to: "no-such-exchange/k",
        key: None,
        id: "1",
        headers: &[],
        body: b"x",
    }) else {
        panic!("nobody has it")
    };
    assert!(m.contains("no exchange 'no-such-exchange'"), "{m}");
    let mut wrong = a.clone();
    wrong.user = Some("ana".into());
    wrong.password = Some("not-it".into());
    let Err(m) = broker::sender(&wrong, &who("x", None)) else {
        panic!("it is not the password")
    };
    assert!(
        m.contains("does not let `ana` in") || m.contains("ACCESS_REFUSED"),
        "{m}"
    );
    assert!(!m.contains("not-it"), "{m}");
}

#[test]
#[ignore = "needs a NATS server with JetStream: LEASH_TEST_NATS"]
fn nats() {
    // (Subjects no stream takes: heard by who listens.)
    goes_and_comes(&at("LEASH_TEST_NATS"));
    shared(&at("LEASH_TEST_NATS"));
}

#[test]
#[ignore = "needs a NATS server with JetStream and a stream that takes `t*.>`, made with `nats`: LEASH_TEST_NATS_KEPT"]
fn nats_with_a_stream() {
    goes_and_comes(&at("LEASH_TEST_NATS_KEPT"));
    shared(&at("LEASH_TEST_NATS_KEPT"));
}

#[test]
#[ignore = "needs a Kafka: LEASH_TEST_KAFKA"]
fn kafka() {
    goes_and_comes(&at("LEASH_TEST_KAFKA"));
    shared(&at("LEASH_TEST_KAFKA"));
}

#[test]
#[ignore = "needs a Kafka that asks for a password: LEASH_TEST_KAFKA_SASL, with the user in it"]
fn kafka_with_a_password() {
    goes_and_comes(&at("LEASH_TEST_KAFKA_SASL"));
    let mut wrong = at("LEASH_TEST_KAFKA_SASL");
    wrong.password = Some("not-it".into());
    let Err(m) = broker::sender(&wrong, &who("x", None)) else {
        panic!("it is not the password")
    };
    assert!(
        m.contains("does not let this program in") && !m.contains("not-it"),
        "{m}"
    );
}

/// What Kafka's own client writes: each way of pressing a batch, and
/// transactions, one of three taken back. (`P.java` beside this test's notes:
/// for each way, 3 transactions of 4 messages, the second aborted.)
#[test]
#[ignore = "needs a Kafka, and LEASH_TEST_KAFKA_PRODUCER, a command that is given the topic"]
fn kafka_hears_what_its_own_client_writes() {
    let a = at("LEASH_TEST_KAFKA");
    let topic = fresh("pressed");
    let me = who(&fresh("l"), None);
    let mut s = broker::sender(&a, &me).unwrap();
    s.send(&Out {
        to: &topic,
        key: None,
        id: "0",
        headers: &[],
        body: b"before",
    })
    .unwrap();
    let mut h = broker::hearer(&a, std::slice::from_ref(&topic), &me).unwrap();
    let done = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{} {topic}", url("LEASH_TEST_KAFKA_PRODUCER")))
        .status()
        .unwrap();
    assert!(done.success());
    let mut got = vec![];
    while got.len() < 5 * 2 * 4 {
        let m = next(h.as_mut());
        h.took(&m.mark).unwrap();
        got.push(String::from_utf8(m.body).unwrap());
    }
    quiet(h.as_mut());
    for way in ["none", "gzip", "snappy", "lz4", "zstd"] {
        for t in [0, 2] {
            for i in 0..4 {
                let want = format!("{way} {t} {i} {}{i}", "ab cd ef gh ".repeat(400));
                assert!(got.contains(&want), "{way} {t} {i}");
            }
        }
    }
}
