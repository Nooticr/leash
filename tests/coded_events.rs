//! An `events` block whose values go in Avro or Protobuf: what is refused
//! before anything runs, a test of a line, and a server that hears and sends
//! them, with a schema registry. The brokers and the registry are of this
//! test (`broker_events` has the same with real brokers).

#[allow(dead_code)]
mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const PARCEL: &str = r#"{"type": "record", "name": "Parcel", "namespace": "acme", "fields": [
  {"name": "number", "type": "string"},
  {"name": "weight", "type": {"type": "bytes", "logicalType": "decimal", "precision": 9, "scale": 2}},
  {"name": "to", "type": "Place"},
  {"name": "state", "type": {"type": "enum", "name": "State", "symbols": ["OUT", "DONE"]}, "default": "OUT"},
  {"name": "by", "type": ["null", "string"], "default": null}
]}"#;

const PLACE: &str = r#"{"type": "record", "name": "Place", "namespace": "acme", "fields": [
  {"name": "city", "type": "string"}
]}"#;

const PROTO: &str = "syntax = \"proto3\"; package acme;
message Other { string x = 1; }
message Parcel {
  string number = 1;
  double weight = 2;
  Place to = 3;
  State state = 4;
  optional string by = 5;
}
message Place { string city = 1; }
enum State { OUT = 0; DONE = 1; }
";

const DEPOT: &str = r#"
use roles { owner, depot }

type Parcel from "parcel.avsc"

signal seen: Parcel
signal done: Parcel

events depot {
  url: FEED_URL
  form: plain
  data: avro
  send done to "/out"
  hear "/feed" as depot { on any p: Parcel where p.weight > 1 emit seen(p) }
}

workflow follow(p: Parcel) -> Text {
  on signal seen as depot
  emit done({ ...p, state: "DONE", weight: p.weight + 1 })
  return "{p.number} {p.weight} {p.to.city} {p.state} {p.by ?? "nobody"}"
}

test "one that is heavy" {
  run follow from events depot "/feed" { "number": "P1", "weight": 2.5, "to": { "city": "Lyon" } }
  expect result == "P1 2.5 Lyon OUT nobody"
}
"#;

fn folder(name: &str, main: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-coded-events-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let all = [
        ("main.leash", main),
        ("parcel.avsc", PARCEL),
        ("Place.avsc", PLACE),
        ("parcel.proto", PROTO),
        (
            "parcel.json",
            r#"{"type": "object", "required": ["number"], "properties": {"number": {"type": "string"}}}"#,
        ),
    ];
    for (name, text) in all {
        std::fs::write(d.join(name), text).unwrap();
    }
    d
}

fn load(name: &str, main: &str) -> Result<Program, Vec<String>> {
    Program::load(folder(name, main).join("main.leash").to_str().unwrap())
}

fn refused(name: &str, main: &str, why: &str) {
    match load(name, main) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{main}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn played(name: &str, main: &str) -> Vec<String> {
    let p = load(name, main).unwrap_or_else(|e| panic!("refused:\n{}\n{main}", e.join("\n")));
    assert!(!p.file.tests.is_empty());
    let run = |t| leash::testing::run_test(&p.file, &p.plan, t).failures;
    p.file.tests.iter().flat_map(run).collect()
}

/// The program with one part of it changed.
fn with(a: &str, b: &str) -> String {
    assert!(DEPOT.contains(a), "{a}");
    DEPOT.replace(a, b)
}

/// The same in Protobuf, where a message inside another may be left out.
fn in_protobuf(main: &str) -> String {
    main.replace("parcel.avsc", "parcel.proto#Parcel")
        .replace("data: avro", "data: protobuf")
        .replace("{p.to.city}", "{p.to?.city ?? \"?\"}")
}

#[test]
fn a_test_puts_a_value_in_bytes_and_reads_it() {
    let fine = |name: &str, main: &str| assert_eq!(played(name, main), Vec::<String>::new());
    fine("avro", DEPOT);
    fine("protobuf", &in_protobuf(DEPOT));
    // One that is light is passed over.
    let light = with("\"weight\": 2.5", "\"weight\": 0.5");
    let said = played("light", &light).join("\n");
    assert!(said.contains("no line's `where` holds for it"), "{said}");
    // What its schema does not have is said, and where.
    let long = with("\"weight\": 2.5", "\"weight\": 2.555");
    let said = played("long", &long).join("\n");
    assert!(said.contains("weight"), "{said}");
    let none = with("\"to\": { \"city\": \"Lyon\" }", "\"by\": \"Ana\"");
    let said = played("none", &none).join("\n");
    assert!(said.contains("`to`") || said.contains("to:"), "{said}");
}

#[test]
fn a_block_says_what_its_values_go_in() {
    refused(
        "json",
        &with("parcel.avsc", "parcel.json"),
        "`data: avro`, and `Parcel` does not say how it goes in Avro",
    );
    refused(
        "own",
        &with(
            "type Parcel from \"parcel.avsc\"",
            "type Place { city: Text }\ntype Parcel { number: Text weight: Number to: Place state: Text by: Text? }",
        ),
        "`type Parcel from \"parcel.avsc\"`",
    );
    refused(
        "other",
        &with("parcel.avsc", "parcel.proto#Parcel"),
        "`Parcel` is read from a schema of Protobuf: a block has its values in one or the other",
    );
    refused("word", &with("data: avro", "data: thrift"), "avro");
    refused(
        "no-data",
        &with("data: avro", "registry: SCHEMAS_URL"),
        "`registry` is where the schemas of its values are numbered, and these go as JSON",
    );
    refused(
        "queue",
        &with(
            "url: FEED_URL",
            "url: \"sqs://sqs.eu-west-3.amazonaws.com/1234\"",
        )
        .replace("\"/", "\""),
        "is a text. Leave `form` out",
    );
    refused(
        "web",
        with(
            "url: FEED_URL",
            "url: \"https://shop.example\"\n  registry: SCHEMAS_URL",
        )
        .replace(
            "  hear \"/feed\" as depot { on any p: Parcel where p.weight > 1 emit seen(p) }\n",
            "",
        )
        .replace("on signal seen as depot", "access { run: [owner] }")
        .split("test \"")
        .next()
        .unwrap(),
        "`registry` is of a message broker",
    );
    // A `Json` is read by what wrote it, where a registry says what that is.
    let json = with(
        "on any p: Parcel where p.weight > 1 emit seen(p)",
        "on any p: Json emit raw(p)",
    )
    .replace("signal done", "signal raw: Json\nsignal done");
    let json = json.split("test \"").next().unwrap();
    refused("a-json", json, "`Json` does not say how it goes in Avro");
    let known = json.replace("data: avro", "data: avro\n  registry: SCHEMAS_URL");
    load("known-json", &known).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

#[test]
fn a_schema_that_cannot_be_read_says_why() {
    let given = |schema: &str| {
        let d = folder("broken", DEPOT);
        std::fs::write(d.join("parcel.avsc"), schema).unwrap();
        match Program::load(d.join("main.leash").to_str().unwrap()) {
            Ok(_) => panic!("accepted: {schema}"),
            Err(e) => e.join("\n"),
        }
    };
    let no = |schema: &str, why: &str| {
        let said = given(schema);
        assert!(said.contains(why), "{why}:\n{said}");
    };
    no("{", "parcel.avsc");
    no(&PARCEL.replace("\"Place\"", "\"Plaza\""), "Plaza");
    no(
        &PARCEL.replace("\"OUT\", \"DONE\"", "\"OUT\", \"OUT\""),
        "OUT",
    );
    no(
        &PARCEL.replace("\"default\": \"OUT\"", "\"default\": \"LOST\""),
        "LOST",
    );
    no("\"string\"", "it is a `string`");
    no(&PARCEL.replace("\"weight\"", "\"number\""), "number");
}

#[test]
fn a_document_that_keeps_its_messages_in_avro_is_compared() {
    let doc = |schema: &str| {
        let schema: Value = serde_json::from_str(schema).unwrap();
        json!({"asyncapi": "3.0.0", "info": {"title": "Depot", "version": "1"},
            "servers": {"s": {"host": "feed.example", "protocol": "wss"}},
            "channels": {
                "feed": {"address": "/feed", "messages": {"parcel": {
                    "payload": {"schemaFormat": "application/vnd.apache.avro;version=1.9.0", "schema": schema}}}},
                "out": {"address": "/out", "messages": {"parcel": {"contentType": "application/avro"}}}}})
    };
    let place: Value = serde_json::from_str(PLACE).unwrap();
    let whole = PARCEL.replace("\"type\": \"Place\"", &format!("\"type\": {place}"));
    let against = |doc: Value, main: &str| {
        let d = folder("document", main);
        std::fs::write(d.join("depot.json"), doc.to_string()).unwrap();
        match Program::load(d.join("main.leash").to_str().unwrap()) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    let held = with("form: plain", "form: plain\n  asyncapi: \"depot.json\"");
    assert_eq!(against(doc(&whole), &held), "");
    // More than it reads, and in another order.
    let more = whole.replace(
        "{\"name\": \"number\"",
        "{\"name\": \"desk\", \"type\": \"long\"}, {\"name\": \"number\"",
    );
    assert_eq!(against(doc(&more), &held), "");
    let less = whole.replace("{\"name\": \"number\", \"type\": \"string\"},", "");
    let said = against(doc(&less), &held);
    assert!(said.contains("`number`, which has no `default`"), "{said}");
    let said = against(doc(&whole), &in_protobuf(&held));
    assert!(said.contains("is kept in Avro: `data: avro`"), "{said}");
    let mut plain = doc(&whole);
    plain["channels"]["out"]["messages"]["parcel"] = json!({"payload": {"type": "object"}});
    let said = against(plain, &held);
    assert!(said.contains("is not kept in Avro"), "{said}");
}

#[derive(Default)]
struct Kept {
    /// What a registry has, by its path.
    has: BTreeMap<String, Value>,
    /// The paths it was asked, with who asked.
    asked: Vec<String>,
    /// What came to `/out`: whether as bytes, and what.
    sent: Vec<(bool, Vec<u8>)>,
}

type Held = Arc<Mutex<Kept>>;

/// A registry that answers what it has, to who has its key.
fn registry(kept: &Held) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://desk:reg-word@{}", l.local_addr().unwrap());
    let kept = kept.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut own) = (String::new(), false);
            let _ = r.read_line(&mut first);
            let mut line = String::new();
            while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                // desk:reg-word
                own |= line.trim_end().ends_with("Basic ZGVzazpyZWctd29yZA==");
                line.clear();
            }
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            let mut k = kept.lock().unwrap();
            k.asked.push(first.trim_end().replace(" HTTP/1.1", ""));
            let (code, v) = match (own, k.has.get(&path)) {
                (false, _) => (401, json!({"error_code": 401, "message": "who are you?"})),
                (_, Some(v)) => (200, v.clone()),
                _ => (404, json!({"error_code": 40401, "message": "not found"})),
            };
            drop(k);
            let v = v.to_string();
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 {code} X\r\ncontent-type: application/vnd.schemaregistry.v1+json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len());
        }
    });
    url
}

/// A WebSocket whose `/feed` says these, and whose `/out` keeps what comes.
fn feed(kept: &Held, says: Vec<Vec<u8>>) -> String {
    fn read(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
        let mut head = [0u8; 2];
        s.read_exact(&mut head).ok()?;
        let n = (head[1] & 0x7f) as usize;
        assert!(n < 126, "a message of this test is short");
        let mut mask = [0u8; 4];
        s.read_exact(&mut mask).ok()?;
        let mut body = vec![0u8; n];
        s.read_exact(&mut body).ok()?;
        (body.iter_mut().enumerate()).for_each(|(i, b)| *b ^= mask[i % 4]);
        Some((head[0] & 15, body))
    }
    fn speak(mut s: TcpStream, kept: Held, says: Vec<Vec<u8>>) -> Option<()> {
        let mut r = BufReader::new(s.try_clone().ok()?);
        let (mut path, mut key, mut line) = (String::new(), String::new(), String::new());
        r.read_line(&mut path).ok()?;
        while r.read_line(&mut line).ok()? > 2 {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("sec-websocket-key") {
                    key = v.trim().to_string();
                }
            }
            line.clear();
        }
        let accept = leash::endpoint::accept_key(&key);
        write!(s, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").ok()?;
        if path.contains("/feed") {
            for b in &says {
                s.write_all(&[&[0x82, b.len() as u8], &b[..]].concat())
                    .ok()?;
            }
        }
        while let Some((kind, body)) = read(&mut s) {
            match kind {
                9 => s
                    .write_all(&[&[0x8a, body.len() as u8], &body[..]].concat())
                    .ok()?,
                1 | 2 => kept.lock().unwrap().sent.push((kind == 2, body)),
                _ => {}
            }
        }
        None
    }
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", l.local_addr().unwrap());
    let kept = kept.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (kept, says) = (kept.clone(), says.clone());
            std::thread::spawn(move || speak(s, kept, says));
        }
    });
    url
}

struct Served(Child);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path, vars: &[(&str, &str)]) -> Served {
    let port = support_port::free_port();
    let log = std::fs::File::create(dir.join("log")).unwrap();
    let child = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .env("LEASH_RETRY_SECS", "1")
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

fn results(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir.join("runs"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let lines = (text.lines()).filter_map(|l| serde_json::from_str::<Value>(l).ok());
        for l in lines.filter(|l| l["kind"] == "run.done") {
            out.push(l["data"]["output"].as_str().unwrap_or("?").to_string());
        }
    }
    out.sort();
    out
}

fn refusals(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("runs/events/depot.refused.jsonl"));
    let text = text.unwrap_or_default();
    let of = |l: &str| serde_json::from_str::<Value>(l).unwrap()["why"].to_string();
    text.lines().map(of).collect()
}

/// `P7`, 2.50, to Lyon, `OUT`, by nobody.
const P7: &[u8] = b"\x04P7\x04\x00\xfa\x08Lyon\x00\x00";

#[test]
fn what_comes_and_goes_is_the_value_in_avro() {
    let kept = Held::default();
    // (The third ends too soon.)
    let url = feed(
        &kept,
        vec![
            P7.to_vec(),
            b"\x04P8\x02\x32\x06Pau\x02\x02\x06Ana".to_vec(),
            b"\x04P9".to_vec(),
        ],
    );
    let d = folder("plain", DEPOT);
    let _held = serve(&d, &[("FEED_URL", &url)]);
    until(&d, "it goes on", || !kept.lock().unwrap().sent.is_empty());
    until(&d, "the third is refused", || !refusals(&d).is_empty());
    // 0.50 is not above 1.
    // (The run ends a moment after its message went.)
    until(&d, "its run is done", || !results(&d).is_empty());
    assert_eq!(results(&d), ["P7 2.5 Lyon OUT nobody"]);
    // 3.50, `DONE`.
    let sent = b"\x04P7\x04\x01\x5e\x08Lyon\x02\x00".to_vec();
    assert_eq!(kept.lock().unwrap().sent, [(true, sent)]);
    let said = refusals(&d).join("\n");
    assert!(said.contains("ends"), "{said}");
}

/// A number of a schema, and the value.
fn numbered(id: u32, b: &[u8]) -> Vec<u8> {
    [&[0], &id.to_be_bytes()[..], b].concat()
}

#[test]
fn a_registry_says_what_a_value_was_written_by() {
    let kept = Held::default();
    // An older writer: other fields, in another order, by way of a schema of
    // its own; and one that was never of this program.
    let old = r#"{"type": "record", "name": "Parcel", "namespace": "acme", "fields": [
        {"name": "to", "type": "Place"}, {"name": "legacy", "type": "double"},
        {"name": "number", "type": "string"},
        {"name": "weight", "type": {"type": "bytes", "logicalType": "decimal", "precision": 9, "scale": 2}}]}"#;
    let other = r#"{"type": "record", "name": "Pallet", "namespace": "acme", "fields": [
        {"name": "n", "type": "long"}]}"#;
    let refs = json!([{"name": "acme.Place", "subject": "place", "version": 1}]);
    {
        let has = &mut kept.lock().unwrap().has;
        has.insert(
            "/schemas/ids/3".into(),
            json!({"schema": old, "references": refs}),
        );
        has.insert("/schemas/ids/4".into(), json!({"schema": other}));
        has.insert(
            "/subjects/place/versions/1".into(),
            json!({"subject": "place", "version": 1, "id": 2, "schema": PLACE}),
        );
    }
    let was = [
        &b"\x08Lyon"[..],
        &1.5f64.to_le_bytes(),
        b"\x04P7\x04\x00\xfa",
    ]
    .concat();
    let url = feed(
        &kept,
        vec![
            numbered(3, &was),
            numbered(4, b"\x02"),
            numbered(9, b"\x02"),
        ],
    );
    let schemas = registry(&kept);
    let main = with("data: avro", "data: avro\n  registry: SCHEMAS_URL");
    let d = folder("registry", &main);
    let _held = serve(&d, &[("FEED_URL", &url), ("SCHEMAS_URL", &schemas)]);
    until(&d, "it is said", || {
        log(&d).contains("is not registered as")
    });
    // (The run ends a moment after its message went.)
    until(&d, "its run is done", || !results(&d).is_empty());
    assert_eq!(results(&d), ["P7 2.5 Lyon OUT nobody"]);
    until(&d, "two are refused", || refusals(&d).len() >= 2);
    let said = refusals(&d).join("\n");
    assert!(said.contains("acme.Pallet"), "{said}");
    assert!(said.contains("9"), "{said}");
    assert!(kept.lock().unwrap().sent.is_empty());
    // Where its own is registered, it goes. (The newest is another's.)
    {
        let has = &mut kept.lock().unwrap().has;
        has.insert("/subjects/%2Fout-value/versions".into(), json!([1, 2]));
        let own = json!({"id": 7, "version": 1, "schema": PARCEL, "references": refs});
        has.insert("/subjects/%2Fout-value/versions/1".into(), own);
        let newer = json!({"id": 8, "version": 2, "schema": other});
        has.insert("/subjects/%2Fout-value/versions/2".into(), newer);
    }
    until(&d, "it goes", || !kept.lock().unwrap().sent.is_empty());
    let k = kept.lock().unwrap();
    let sent = numbered(7, b"\x04P7\x04\x01\x5e\x08Lyon\x02\x00");
    assert_eq!(k.sent, [(true, sent)]);
    // It only asks, and what has a number stays what it is.
    assert!(
        k.asked.iter().all(|a| a.starts_with("GET /")),
        "{:?}",
        k.asked
    );
    let times = |p: &str| k.asked.iter().filter(|a| a.ends_with(p)).count();
    assert_eq!(times("/schemas/ids/3"), 1);
    assert!(!log(&d).contains("reg-word"), "{}", log(&d));
}

#[test]
fn a_message_of_protobuf_says_which_of_its_file_it_is() {
    let kept = Held::default();
    let value = [
        &b"\x0a\x02P7\x11"[..],
        &2.5f64.to_le_bytes(),
        b"\x1a\x06\x0a\x04Lyon",
    ]
    .concat();
    // The second message of the file: the steps to it, then the value.
    let one = numbered(3, &[&b"\x02\x02"[..], &value].concat());
    let other = numbered(3, b"\x00\x0a\x01x");
    let url = feed(&kept, vec![other, one]);
    let schemas = registry(&kept);
    {
        let has = &mut kept.lock().unwrap().has;
        let own = json!({"id": 3, "schemaType": "PROTOBUF", "schema": PROTO});
        has.insert("/schemas/ids/3".into(), own.clone());
        has.insert("/subjects/%2Fout-value/versions".into(), json!([1]));
        has.insert("/subjects/%2Fout-value/versions/1".into(), own);
    }
    let main = in_protobuf(&with("data: avro", "data: avro\n  registry: SCHEMAS_URL"));
    let d = folder("proto", &main);
    let _held = serve(&d, &[("FEED_URL", &url), ("SCHEMAS_URL", &schemas)]);
    until(&d, "it goes", || !kept.lock().unwrap().sent.is_empty());
    // (The run ends a moment after its message went.)
    until(&d, "its run is done", || !results(&d).is_empty());
    assert_eq!(results(&d), ["P7 2.5 Lyon OUT nobody"]);
    let next = [
        &b"\x02\x02\x0a\x02P7\x11"[..],
        &3.5f64.to_le_bytes(),
        b"\x1a\x06\x0a\x04Lyon\x20\x01",
    ];
    assert_eq!(
        kept.lock().unwrap().sent,
        [(true, numbered(3, &next.concat()))]
    );
    let said = refusals(&d).join("\n");
    assert!(said.contains("it was written as `acme.Other`"), "{said}");
}

#[test]
fn a_schema_is_kept_with_the_program_that_runs() {
    let kept = Held::default();
    let url = feed(&kept, vec![P7.to_vec()]);
    let d = folder("kept", DEPOT);
    let main = d.join("main.leash");
    let plan = || Program::load(main.to_str().unwrap()).unwrap().plan;
    let was = plan();
    let _held = serve(&d, &[("FEED_URL", &url)]);
    until(&d, "it goes", || !kept.lock().unwrap().sent.is_empty());
    // What it runs can be loaded by itself, with the schema beside the one it
    // names.
    let mut all = std::fs::read_dir(d.join("runs/.versions"))
        .unwrap()
        .flatten();
    let tree = all.next().unwrap().path().join("tree");
    assert!(tree.join("Place.avsc").exists());
    let own = Program::load(tree.join("main.leash").to_str().unwrap()).unwrap();
    assert_eq!(own.plan, was);
    let ty = &own.file.signal("done").unwrap().ty;
    assert!(leash::coded::of(&own.file, ty).is_some());
    // Another way to write the same type is another program.
    let ints = PARCEL.replace(
        "{\"name\": \"by\"",
        "{\"name\": \"n\", \"type\": \"int\", \"default\": 0}, {\"name\": \"by\"",
    );
    std::fs::write(d.join("parcel.avsc"), &ints).unwrap();
    let int = plan();
    let long = ints.replace("\"int\"", "\"long\"");
    std::fs::write(d.join("parcel.avsc"), long).unwrap();
    assert!(int != was && plan() != int);
}
