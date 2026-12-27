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
        keeps: None,
    }
}

/// A place nobody used, as this broker names one, and a filter that hears it.
fn place(kind: Kind) -> (String, String) {
    let n = fresh("t");
    match kind {
        Kind::Mqtt | Kind::Mqtt5 => (format!("{n}/eu/placed"), format!("{n}/+/placed")),
        // (An exchange every RabbitMQ has.)
        Kind::Amqp => (
            format!("amq.topic/{n}.eu.placed"),
            format!("amq.topic/{n}.*.placed"),
        ),
        // (As ActiveMQ names one.)
        Kind::Amqp1 => (
            format!("topic://{n}.eu.placed"),
            format!("topic://{n}.*.placed"),
        ),
        Kind::Nats => (format!("{n}.eu.placed"), format!("{n}.*.placed")),
        Kind::Kafka => (n.clone(), n),
        Kind::Sqs | Kind::Sns => (n.clone(), n),
        Kind::PubSub => (n.clone(), format!("{n}/{n}-desk")),
        Kind::Redis => (format!("{n}:eu:placed"), format!("{n}:eu:placed")),
        Kind::RedisChannel => (format!("{n}:eu:placed"), format!("{n}:*:placed")),
        // (A service: `broker_events` has one of its own.)
        Kind::Ws => (format!("/{n}"), format!("/{n}")),
        Kind::Stomp => (
            format!("/topic/{n}.eu.placed"),
            format!("/topic/{n}.*.placed"),
        ),
        Kind::Pulsar | Kind::Mercure | Kind::AnypointMq => (n.clone(), n),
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
    let (to, at) = place(a.kind);
    goes_there(a, to, at);
}

fn goes_there(a: &Address, to: String, at: String) {
    let kind = a.kind;
    let me = fresh("leash-");
    let mut who1 = who(&me, None);
    who1.keeps = Some(std::env::temp_dir().join(&me));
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
        ("ce-specversion", "1.0"),
        ("ce-type", "com.example.placed"),
    ]);
    let mut say = |id: &str, body: &[u8]| {
        s.send(&Out {
            to: &to,
            key: Some("ana"),
            id: &format!("{me}-{id}"),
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
    if kind.is_bare().is_none() {
        assert_eq!(
            one.headers["ce-type"], "com.example.placed",
            "{:?}",
            one.headers
        );
        assert_eq!(one.headers["content-type"], "application/json");
        assert!(
            one.id.is_some() || matches!(kind, Kind::Nats | Kind::Mqtt5 | Kind::Stomp),
            "{one:?}"
        );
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
    if matches!(kind, Kind::Nats | Kind::RedisChannel) && three.mark == Mark::None {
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
    if !matches!(kind, Kind::Mqtt | Kind::Mqtt5) {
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

#[test]
#[ignore = "needs an MQTT 5 broker: LEASH_TEST_MQTT5=mqtt5://127.0.0.1:1883"]
fn mqtt5() {
    let a = at("LEASH_TEST_MQTT5");
    goes_and_comes(&a);
    shared(&a);
    // The key goes beside it, and a header that is no event's as it is.
    let topic = fresh("t");
    let me = who(&fresh("l"), None);
    let mut h = broker::hearer(&a, std::slice::from_ref(&topic), &me).unwrap();
    broker::sender(&a, &me)
        .unwrap()
        .send(&Out {
            to: &topic,
            key: Some("ana"),
            id: "1",
            headers: &headers(&[("content-type", "text/plain"), ("shop", "eu")]),
            body: b"x",
        })
        .unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.key.as_deref(), Some("ana"));
    assert_eq!((m.headers["shop"].as_str(), m.headers.len()), ("eu", 2));
    h.took(&m.mark).unwrap();
    // Another of the same name takes its place, and the first is told so.
    let _two = broker::hearer(&a, std::slice::from_ref(&topic), &me).unwrap();
    let why = h.next(Duration::from_secs(5)).unwrap_err();
    assert!(
        why.contains("another program took this one's name"),
        "{why}"
    );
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
#[ignore = "needs a RabbitMQ that speaks STOMP: LEASH_TEST_STOMP=stomp://127.0.0.1:61613"]
fn stomp() {
    let a = at("LEASH_TEST_STOMP");
    goes_and_comes(&a);
    shared(&a);
    let q = format!("/queue/{}", fresh("t"));
    goes_there(&a, q.clone(), q);
    not_let_in(&a);
}

#[test]
#[ignore = "needs an ActiveMQ that speaks STOMP: LEASH_TEST_STOMP_ACTIVE=stomp://127.0.0.1:61613"]
fn stomp_of_activemq() {
    let a = at("LEASH_TEST_STOMP_ACTIVE");
    goes_and_comes(&a);
    let q = format!("/queue/{}", fresh("t"));
    goes_there(&a, q.clone(), q);
    // Bytes that are no text, and what goes together.
    let q = format!("/queue/{}", fresh("t"));
    let me = who(&fresh("l"), None);
    let mut h = broker::hearer(&a, std::slice::from_ref(&q), &me).unwrap();
    let all: Vec<u8> = (0..=255).collect();
    let mut s = broker::sender(&a, &me).unwrap();
    s.send(&Out {
        to: &q,
        key: Some("ana"),
        id: "1",
        headers: &headers(&[("a:b", "x\\y: z")]),
        body: &all,
    })
    .unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.body, all);
    assert_eq!(m.headers["a:b"], "x\\y: z");
    let t = "/topic/x".to_string();
    let Err(why) = broker::hearer(&a, &[t], &who(&fresh("l"), Some("desks"))) else {
        panic!("each hears all of a topic")
    };
    assert!(why.contains("the servers share a queue"), "{why}");
    not_let_in(&a);
}

fn not_let_in(a: &Address) {
    let mut wrong = a.clone();
    wrong.user = Some("ana".into());
    wrong.password = Some("not-it".into());
    let Err(m) = broker::sender(&wrong, &who("x", None)) else {
        panic!("it is not the password")
    };
    assert!(
        m.contains("does not let this program in") && !m.contains("not-it"),
        "{m}"
    );
}

#[test]
#[ignore = "needs a Pulsar: LEASH_TEST_PULSAR=pulsar://127.0.0.1:6650"]
fn pulsar() {
    let a = at("LEASH_TEST_PULSAR");
    goes_and_comes(&a);
    shared(&a);
}

/// What Pulsar's own client for Python writes: several in one, pressed in each
/// way there is, and one too long for one piece. And what is written here, read
/// by it, each key in its part of a topic.
#[test]
#[ignore = "needs a Pulsar, a topic there of several parts (LEASH_TEST_PULSAR_PARTS) and a Python with `pulsar-client` (LEASH_TEST_PULSAR_PYTHON)"]
fn pulsar_and_its_own_client() {
    let a = at("LEASH_TEST_PULSAR");
    let python = |src: &str, topic: &str| {
        let src = format!(
            "import pulsar, sys, os\nurl, topic = sys.argv[1:3]\nC = pulsar.CompressionType\nc = pulsar.Client(url, logger=pulsar.ConsoleLogger(pulsar.LoggerLevel.Error))\n{src}\nc.close()\n"
        );
        let mut p = std::process::Command::new(url("LEASH_TEST_PULSAR_PYTHON"));
        p.args(["-I", "-c", &src, &url("LEASH_TEST_PULSAR"), topic]);
        p.stdout(std::process::Stdio::piped()).spawn().unwrap()
    };
    let t = fresh("t");
    let me = who(&fresh("l"), None);
    let mut h = broker::hearer(&a, std::slice::from_ref(&t), &me).unwrap();
    let mut p = python(
        r#"
for name, k in [("none", C.NONE), ("lz4", C.LZ4), ("zlib", C.ZLib), ("zstd", C.ZSTD), ("snappy", C.SNAPPY)]:
    p = c.create_producer(topic, batching_enabled=True, batching_max_publish_delay_ms=200, compression_type=k)
    for i in range(7):
        p.send_async((name + " " + "ab" * 300 + str(i)).encode(), None, properties={"n": str(i), "ce-type": "x." + name}, partition_key="k%d" % (i % 3))
    p.flush(); p.close()
p = c.create_producer(topic, batching_enabled=False, chunking_enabled=True, compression_type=C.LZ4)
p.send(os.urandom(6_000_000).hex().encode(), properties={"long": "yes"})
p.send(b"after")
p.close()"#,
        &t,
    );
    for name in ["none", "lz4", "zlib", "zstd", "snappy"] {
        for i in 0..7 {
            let m = next(h.as_mut());
            let want = format!("{name} {}{i}", "ab".repeat(300));
            assert_eq!(String::from_utf8_lossy(&m.body), want);
            assert_eq!(m.headers["ce-type"], format!("x.{name}"));
            assert_eq!(m.headers["n"], i.to_string());
            assert_eq!(m.key, Some(format!("k{}", i % 3)));
            assert_eq!(m.topic, t);
            // The server dies in the middle of the third: all of what came
            // in one piece comes again, each with the name it had.
            if (name, i) == ("zlib", 3) {
                drop(h);
                h = broker::hearer(&a, std::slice::from_ref(&t), &me).unwrap();
                for k in 0..=3 {
                    let again = next(h.as_mut());
                    assert!(again.body.ends_with(k.to_string().as_bytes()));
                    if k == 3 {
                        assert_eq!(again.id, m.id);
                    }
                    h.took(&again.mark).unwrap();
                }
                continue;
            }
            h.took(&m.mark).unwrap();
        }
    }
    let long = next(h.as_mut());
    assert_eq!(
        (long.body.len(), long.headers["long"].as_str()),
        (12_000_000, "yes")
    );
    h.took(&long.mark).unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.body, b"after");
    h.took(&m.mark).unwrap();
    assert!(p.wait().unwrap().success());
    drop(h);
    let mut h = broker::hearer(&a, &[t], &me).unwrap();
    quiet(h.as_mut());

    // The other way, on a topic of several parts.
    let t = url("LEASH_TEST_PULSAR_PARTS");
    let mut h = broker::hearer(&a, std::slice::from_ref(&t), &me).unwrap();
    let p = python(
        r#"
s = c.subscribe(topic, "py-%d" % os.getpid(), initial_position=pulsar.InitialPosition.Latest)
for _ in range(20):
    m = s.receive(20000)
    print(m.data().decode(), m.partition_key(), m.topic_name().split("-")[-1], m.properties()["ce-type"], flush=True)
    s.acknowledge(m)
s.unsubscribe()"#,
        &t,
    );
    std::thread::sleep(Duration::from_secs(3));
    let mut s = broker::sender(&a, &me).unwrap();
    for i in 0..20 {
        let key = format!("customer-{}", i % 5);
        s.send(&Out {
            to: &t,
            key: Some(&key),
            id: "1",
            headers: &headers(&[("ce-type", "x.y")]),
            body: i.to_string().as_bytes(),
        })
        .unwrap();
    }
    let said = String::from_utf8(p.wait_with_output().unwrap().stdout).unwrap();
    let mut parts = std::collections::BTreeMap::new();
    assert_eq!(said.lines().count(), 20, "{said}");
    for l in said.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        let n: usize = w[0].parse().unwrap();
        assert_eq!(
            (w[1], w[3]),
            (format!("customer-{}", n % 5).as_str(), "x.y")
        );
        let had = parts.insert(w[1].to_string(), w[2].to_string());
        assert!(had.is_none_or(|h| h == w[2]), "one key, one part: {said}");
    }
    let mut got: Vec<usize> = vec![];
    for _ in 0..20 {
        let m = next(h.as_mut());
        assert_eq!(m.topic, t);
        got.push(String::from_utf8(m.body.clone()).unwrap().parse().unwrap());
        h.took(&m.mark).unwrap();
    }
    got.sort();
    assert_eq!(got, (0..20).collect::<Vec<_>>());
}

/// A program that is let in by a token, as `oauth` has one: each of
/// `LEASH_TEST_TOKENS` is an address, a space and a token.
#[test]
#[ignore = "needs brokers that take tokens: LEASH_TEST_TOKENS"]
fn a_token_lets_in() {
    for l in url("LEASH_TEST_TOKENS").lines() {
        let (url, token) = l.split_once(' ').unwrap();
        println!("{url}");
        let mut a = Address::read(url, None).unwrap();
        a.signs_in(token.into());
        goes_and_comes(&a);
        // The same words, signed by nobody it knows.
        let (said, _) = token.rsplit_once('.').unwrap();
        let mut a = Address::read(url, None).unwrap();
        a.signs_in(format!(
            "{said}.bm90IGl0LCBub3QgaXQsIG5vdCBpdCwgbm90IGl0ISE"
        ));
        let Err(m) = broker::sender(&a, &who("x", None)) else {
            panic!("it is not the token")
        };
        assert!(
            m.contains("does not let this program in") && !m.contains("bm90IGl0"),
            "{m}"
        );
    }
}

#[test]
#[ignore = "needs a Mercure hub: LEASH_TEST_MERCURE=mercure+http://127.0.0.1:3000 and its token, LEASH_TEST_MERCURE_KEY"]
fn mercure() {
    hub("LEASH_TEST_MERCURE");
}

#[test]
#[ignore = "needs a Mercure hub that speaks as before 1.0: LEASH_TEST_MERCURE_OLD, and LEASH_TEST_MERCURE_OLD_KEY"]
fn mercure_before_1() {
    hub("LEASH_TEST_MERCURE_OLD");
}

fn hub(var: &str) {
    let key = url(&format!("{var}_KEY"));
    let a = Address::read(&url(var), Some(&key)).unwrap();
    goes_and_comes(&a);
    // The same words, signed by nobody it knows.
    let (said, sign) = key.rsplit_once('.').unwrap();
    let sign: String = sign.chars().rev().collect();
    let wrong = Address::read(&url(var), Some(&format!("{said}.{sign}"))).unwrap();
    let Err(m) = broker::hearer(&wrong, &["x".into()], &who("x", None)) else {
        panic!("it is not the token")
    };
    assert!(
        m.contains("does not let this program in") && !m.contains(&sign),
        "{m}"
    );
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
        m.contains("does not let this program in as `ana`") || m.contains("ACCESS_REFUSED"),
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

/// Asks one of Amazon's services (or a stand-in, that takes any key).
fn amazon(service: &str, target: &str, body: &str) -> String {
    let at = at("LEASH_TEST_SQS");
    let kind = match service {
        "sqs" => "application/x-amz-json-1.0",
        _ => "application/x-www-form-urlencoded",
    };
    let who = format!(
        "AWS4-HMAC-SHA256 Credential=k/20261226/us-east-1/{service}/aws4_request, SignedHeaders=host, Signature=0"
    );
    let r = ureq::post(&format!("http://{}/", at.hosts[0]))
        .set("content-type", kind)
        .set("x-amz-target", target)
        .set("authorization", &who)
        .send_string(body);
    r.unwrap().into_string().unwrap()
}

fn queue(name: &str) {
    let fifo = name.ends_with(".fifo");
    let body = serde_json::json!({"QueueName": name,
        "Attributes": if fifo { serde_json::json!({"FifoQueue": "true"}) } else { serde_json::json!({}) }});
    amazon("sqs", "AmazonSQS.CreateQueue", &body.to_string());
}

#[test]
#[ignore = "needs an SQS and an SNS (moto, LocalStack): LEASH_TEST_SQS=sqs+http://k:s@127.0.0.1:4566/123456789012"]
fn sqs_and_sns() {
    let a = at("LEASH_TEST_SQS");
    let me = who(&fresh("l"), None);
    let say = |s: &mut dyn broker::Sender, to: &str, key: Option<&str>, id: &str, body: &[u8]| {
        let hs = headers(&[("content-type", "text/plain"), ("ce-type", "x.y")]);
        s.send(&Out {
            to,
            key,
            id,
            headers: &hs,
            body,
        })
    };
    let mut s = broker::sender(&a, &me).unwrap();
    let one = fresh("q");
    // One that is not there, for who sends and for who listens.
    let Err(Not::Yet(m)) = say(s.as_mut(), &one, None, "1", b"x") else {
        panic!("there is none")
    };
    assert!(
        m.contains("NonExistentQueue") || m.contains("QueueDoesNotExist"),
        "{m}"
    );
    assert!(broker::hearer(&a, std::slice::from_ref(&one), &me).is_err());
    let two = fresh("r");
    queue(&one);
    queue(&two);
    let topics = [one.clone(), two.clone()];
    let mut h = broker::hearer(&a, &topics, &me).unwrap();
    say(s.as_mut(), &one, Some("ana"), "1", b"one").unwrap();
    let m = next(h.as_mut());
    assert_eq!(
        (m.topic.as_str(), m.body.as_slice()),
        (one.as_str(), &b"one"[..])
    );
    assert_eq!(m.headers["ce-type"], "x.y");
    assert_eq!(m.key.as_deref(), Some("ana"));
    h.took(&m.mark).unwrap();
    say(s.as_mut(), &two, None, "2", b"two").unwrap();
    let m = next(h.as_mut());
    assert_eq!((m.topic.as_str(), m.by), (two.as_str(), Some(1)));
    // It is heard, and not dealt with: the server stops, and it comes again.
    let id = m.id.clone();
    drop(h);
    let mut h = broker::hearer(&a, &topics, &me).unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.id, id);
    h.took(&m.mark).unwrap();
    quiet(h.as_mut());
    assert!(matches!(
        say(s.as_mut(), &one, None, "3", b""),
        Err(Not::Refused(_))
    ));
    // A queue that keeps the order takes one id once.
    let line = format!("{}.fifo", fresh("f"));
    queue(&line);
    for id in ["1", "1", "2"] {
        say(s.as_mut(), &line, Some("ana"), id, id.as_bytes()).unwrap();
    }
    let mut f = broker::hearer(&a, std::slice::from_ref(&line), &me).unwrap();
    for want in ["1", "2"] {
        let m = next(f.as_mut());
        assert_eq!(m.body, want.as_bytes());
        f.took(&m.mark).unwrap();
    }
    quiet(f.as_mut());
    // A topic gives what it is sent to the queue.
    let url = url("LEASH_TEST_SQS").replace("sqs", "sns");
    let t = Address::read(&url, None).unwrap();
    let mut n = broker::sender(&t, &me).unwrap();
    let topic = fresh("t");
    assert!(matches!(
        say(n.as_mut(), &topic, None, "1", b"x"),
        Err(Not::Yet(_))
    ));
    let v = "Version=2010-03-31";
    amazon("sns", "", &format!("Action=CreateTopic&Name={topic}&{v}"));
    amazon(
        "sns",
        "",
        &format!(
            "Action=Subscribe&Protocol=sqs&TopicArn=arn:aws:sns:us-east-1:{0}:{topic}&Endpoint=arn:aws:sqs:us-east-1:{0}:{one}&{v}",
            a.path
        ),
    );
    say(n.as_mut(), &topic, None, "1", b"{\"a\": \"b & c\"}").unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.body, b"{\"a\": \"b & c\"}");
    assert_eq!(m.headers["ce-type"], "x.y");
    assert_eq!(m.headers["snstopic"], topic);
    h.took(&m.mark).unwrap();
}

#[test]
#[ignore = "needs a Pub/Sub (Google's emulator): LEASH_TEST_PUBSUB=pubsub+http://127.0.0.1:8085/shop"]
fn pubsub() {
    let a = at("LEASH_TEST_PUBSUB");
    let me = who(&fresh("leash-"), None);
    let topic = fresh("t");
    let mut s = broker::sender(&a, &me).unwrap();
    let hs = headers(&[("content-type", "text/plain"), ("ce-type", "x.y")]);
    let mut say = |id: &str, body: &[u8]| {
        s.send(&Out {
            to: &topic,
            key: Some("ana"),
            id,
            headers: &hs,
            body,
        })
    };
    let Err(Not::Yet(m)) = say("1", b"x") else {
        panic!("there is none")
    };
    assert!(m.contains(&topic), "{m}");
    let Err(m) = broker::hearer(&a, std::slice::from_ref(&topic), &me) else {
        panic!("there is none")
    };
    assert!(m.contains(&topic), "{m}");
    let base = format!("http://{}/v1/projects/{}", a.hosts[0], a.path);
    ureq::put(&format!("{base}/topics/{topic}"))
        .send_string("{}")
        .unwrap();
    // The topic itself, and a subscription with a name.
    let named = format!("{topic}/{topic}-desk");
    let mut h = broker::hearer(&a, std::slice::from_ref(&topic), &me).unwrap();
    let mut d = broker::hearer(&a, std::slice::from_ref(&named), &me).unwrap();
    say("1", b"one").unwrap();
    say("2", &[0, 159, 146, 150]).unwrap();
    for h in [h.as_mut(), d.as_mut()] {
        let m = next(h);
        assert_eq!(
            (m.topic.as_str(), m.body.as_slice()),
            (topic.as_str(), &b"one"[..])
        );
        assert_eq!(m.headers["ce-type"], "x.y");
        assert_eq!(m.key.as_deref(), Some("ana"));
        h.took(&m.mark).unwrap();
    }
    let m = next(h.as_mut());
    assert_eq!(m.body, [0, 159, 146, 150]);
    let id = m.id.clone();
    drop(h);
    say("3", b"three").unwrap();
    // It is given again, and what was sent while nobody listened.
    let mut h = broker::hearer(&a, std::slice::from_ref(&topic), &me).unwrap();
    // (In which order, the service does not say.)
    let mut both = vec![];
    for _ in 0..2 {
        let m = next(h.as_mut());
        h.took(&m.mark).unwrap();
        both.push((m.body, m.id));
    }
    both.sort();
    assert_eq!(both[0], ([0, 159, 146, 150].to_vec(), id));
    assert_eq!(both[1].0, b"three");
    quiet(h.as_mut());
    // The subscription is another topic's.
    let other = format!("{topic}-other");
    ureq::put(&format!("{base}/topics/{other}"))
        .send_string("{}")
        .unwrap();
    let Err(m) = broker::hearer(&a, &[format!("{other}/{topic}-desk")], &me) else {
        panic!("it is another's")
    };
    assert!(m.contains("is a subscription to"), "{m}");
}

#[test]
#[ignore = "needs an ActiveMQ with its AMQP connector: LEASH_TEST_ACTIVEMQ=amqp1://user:password@127.0.0.1"]
fn activemq() {
    let a = at("LEASH_TEST_ACTIVEMQ");
    goes_and_comes(&a);
    queues(&a, &format!("queue://{}", fresh("q")));
    let mut e = a.clone();
    e.password = Some("not-it".into());
    let Err(m) = broker::sender(&e, &who("x", None)) else {
        panic!("it is let in")
    };
    assert!(m.contains("does not let this program in"), "{m}");
}

#[test]
#[ignore = "needs an AMQP 1.0 broker (RabbitMQ with rabbitmq_amqp1_0): LEASH_TEST_AMQP1=amqp1://guest:guest@127.0.0.1"]
fn amqp1_of_rabbitmq() {
    let a = at("LEASH_TEST_AMQP1");
    queues(&a, &format!("/queue/{}", fresh("q")));
    // An address that is none.
    let e = broker::sender(&a, &who("x", None)).unwrap().send(&Out {
        to: "/exchange/no-such-exchange/x",
        key: None,
        id: "1",
        headers: &[],
        body: b"x",
    });
    let Err(Not::Yet(m)) = e else { panic!("{e:?}") };
    assert!(m.contains("no-such-exchange"), "{m}");
}

/// A queue, which several servers share as it is.
fn queues(a: &Address, q: &str) {
    let q = q.to_string();
    let me = who(&fresh("l"), None);
    let mut h = broker::hearer(a, std::slice::from_ref(&q), &me).unwrap();
    let mut two = broker::hearer(a, std::slice::from_ref(&q), &who(&fresh("k"), None)).unwrap();
    let mut s = broker::sender(a, &me).unwrap();
    let mut say = |id: &str, key: Option<&str>, hs: &[(String, String)], body: &[u8]| {
        s.send(&Out {
            to: &q,
            key,
            id,
            headers: hs,
            body,
        })
        .unwrap()
    };
    for i in 0..60 {
        let id = i.to_string();
        say(&id, None, &[], id.as_bytes());
    }
    let mut got = vec![];
    while got.len() < 60 {
        for h in [h.as_mut(), two.as_mut()] {
            if let Some(m) = h.next(Duration::from_millis(100)).unwrap() {
                h.took(&m.mark).unwrap();
                got.push(m.id.unwrap());
            }
        }
    }
    got.sort_by_key(|i| i.parse::<i32>().unwrap());
    assert_eq!(got, (0..60).map(|i| i.to_string()).collect::<Vec<_>>());
    // A long one, its headers, and one that is given back when its server
    // stops before it is dealt with.
    drop(two);
    let big = vec![b'x'; 700_000];
    let hs = headers(&[
        ("content-type", "application/json"),
        ("ce-type", "com.example.placed"),
    ]);
    say("long", Some("ana"), &hs, &big);
    let m = next(h.as_mut());
    assert_eq!((m.body.len(), m.key.as_deref()), (big.len(), Some("ana")));
    assert_eq!(m.headers["ce-type"], "com.example.placed");
    drop(h);
    let mut h = broker::hearer(a, std::slice::from_ref(&q), &me).unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.id.as_deref(), Some("long"));
    h.took(&m.mark).unwrap();
    quiet(h.as_mut());
    // One that cannot be read is not given again.
    say("odd", None, &[], b"?");
    let m = next(h.as_mut());
    h.threw(&m.mark).unwrap();
    quiet(h.as_mut());
}

#[test]
#[ignore = "needs a Redis: LEASH_TEST_REDIS"]
fn redis() {
    goes_and_comes(&at("LEASH_TEST_REDIS"));
    shared(&at("LEASH_TEST_REDIS"));
    let url = url("LEASH_TEST_REDIS").replace("redis://", "redis+pubsub://");
    goes_and_comes(&Address::read(&url, None).unwrap());
}

/// An entry another program wrote has the fields it likes.
#[test]
#[ignore = "needs a Redis: LEASH_TEST_REDIS"]
fn redis_hears_a_record() {
    use std::io::{Read, Write};
    let a = at("LEASH_TEST_REDIS");
    let (stream, me) = (fresh("made"), who(&fresh("l"), None));
    let mut h = broker::hearer(&a, std::slice::from_ref(&stream), &me).unwrap();
    let mut c = std::net::TcpStream::connect(&a.hosts[0]).unwrap();
    c.write_all(format!("XADD {stream} * number P1 weight 3\r\n").as_bytes())
        .unwrap();
    c.read_exact(&mut [0; 8]).unwrap();
    let m = next(h.as_mut());
    assert_eq!(m.body, br#"{"number":"P1","weight":"3"}"#);
    h.threw(&m.mark).unwrap();
    // What is no stream, and a server that is no Redis.
    let mut s = broker::sender(&a, &me).unwrap();
    c.write_all(format!("SET {stream}x 1\r\n").as_bytes())
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let said = s.send(&Out {
        to: &format!("{stream}x"),
        key: None,
        id: "1",
        headers: &[],
        body: b"x",
    });
    let Err(Not::Yet(m)) = said else {
        panic!("it is a text")
    };
    assert!(m.contains("WRONGTYPE"), "{m}");
    let mut wrong = a.clone();
    wrong.password = Some("not-it".into());
    let Err(m) = broker::sender(&wrong, &me) else {
        panic!("it asks for none")
    };
    assert!(
        m.contains("does not let this program in") && !m.contains("not-it"),
        "{m}"
    );
}

/// What another of the group was given and never dealt with is taken over.
#[test]
#[ignore = "needs a Redis, and takes more than a minute: LEASH_TEST_REDIS"]
fn redis_takes_over_what_a_dead_server_had() {
    let a = at("LEASH_TEST_REDIS");
    let (stream, group) = (fresh("left"), fresh("desks"));
    let of = |own: &str| who(own, Some(&group));
    let mut one = broker::hearer(&a, std::slice::from_ref(&stream), &of("one")).unwrap();
    let mut two = broker::hearer(&a, std::slice::from_ref(&stream), &of("two")).unwrap();
    let mut s = broker::sender(&a, &of("s")).unwrap();
    s.send(&Out {
        to: &stream,
        key: None,
        id: "1",
        headers: &[],
        body: b"left",
    })
    .unwrap();
    let m = next(one.as_mut());
    drop(one);
    let until = Instant::now() + Duration::from_secs(100);
    let again = loop {
        if let Some(m) = two.next(Duration::from_secs(1)).unwrap() {
            break m;
        }
        assert!(Instant::now() < until, "nobody took it over");
    };
    assert_eq!((again.id, again.body), (m.id, m.body));
    two.took(&again.mark).unwrap();
    quiet(two.as_mut());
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
