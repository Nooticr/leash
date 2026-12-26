//! An `events` block that is held to the AsyncAPI document of the broker it
//! speaks to: `asyncapi: "shop.yaml"`; and a message that is its value alone,
//! with headers of its own: `form: plain`, `headers { ... }`.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

/// The older form, in which a channel is named by its address.
const OLD: &str = r##"
asyncapi: 2.6.0
info: { title: Shop, version: 1.0.0 }
servers:
  production:
    url: "mq.{region}.example:8883"
    protocol: mqtts
    variables:
      region: { default: eu, enum: [eu, us] }
    security: [ { userPassword: [] } ]
channels:
  orders/{city}:
    parameters:
      city: { schema: { type: string } }
    subscribe:
      message: { $ref: "#/components/messages/OrderPlaced" }
  parcels/{number}/moved:
    parameters:
      number: { schema: { type: string } }
    publish:
      message:
        oneOf:
          - $ref: "#/components/messages/ParcelMoved"
          - $ref: "#/components/messages/ParcelLost"
components:
  messages:
    OrderPlaced:
      payload:
        type: object
        required: [id, city, total]
        properties:
          id: { type: string }
          city: { type: string }
          total: { type: integer, minimum: 1 }
    ParcelMoved:
      payload: { $ref: "parcel.json" }
    ParcelLost:
      payload:
        type: object
        required: [number, reason]
        properties:
          number: { type: string }
          reason: { type: string }
"##;

const PARCEL: &str = r#"{
  "type": "object", "required": ["number", "state"],
  "properties": {"number": {"type": "string"}, "state": {"enum": ["out", "in"]}}
}"#;

const DESK: &str = r#"use roles { shop, carrier }

type Order { id: Text, city: Text, total: Int }
type State = "out" | "in"
type Parcel { number: Text, state: State }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  asyncapi: "shop.yaml"
  server:   "production" { region: "us" }
  key:      BROKER_KEY
  form:     plain
  send order_placed o to "orders/{o.city}"
  hear "parcels/+/moved" as carrier { on any p: Parcel emit parcel_moved(p) }
}

workflow sell(o: Order) -> Text {
  access { run: [shop] }
  emit order_placed(o)
  return "sold"
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return "{p.number} is {p.state}"
}

test "moved" {
  run follow from events desk "parcels/7/moved" Parcel { number: "P1", state: "out" }
  expect result == "P1 is out"
}
"#;

/// The newer one: channels have an address, and messages names. What goes to
/// the exchange of a shop, whole CloudEvents and values with headers.
const NEW: &str = r##"
asyncapi: 3.0.0
info: { title: Shop, version: 1.0.0 }
servers:
  test: { host: "127.0.0.1:5672", protocol: amqp, pathname: /shop }
  live: { host: "mq.example", protocol: amqps, pathname: /shop }
channels:
  orders:
    address: "orders.{city}"
    parameters: { city: { enum: [lyon, paris] } }
    messages:
      placed: { $ref: "#/components/messages/placed" }
    bindings: { amqp: { is: routingKey, exchange: { name: shop, type: topic } } }
  parcels:
    address: "parcels"
    messages:
      moved:
        contentType: application/cloudevents+json
        payload:
          type: object
          required: [specversion, type, data]
          properties:
            specversion: { const: "1.0" }
            type: { const: com.carrier.parcel }
            data:
              type: object
              required: [number]
              properties: { number: { type: string } }
  notes:
    address: "notes"
    messages:
      note: { payload: { schemaFormat: "application/vnd.apache.avro;version=1.9.0", schema: { type: record } } }
components:
  messages:
    placed:
      traits: [ { headers: { type: object, required: [x-shop], properties: { x-shop: { type: string } } } } ]
      payload: { type: object, required: [id], properties: { id: { type: string }, city: { type: string } } }
operations:
  sendOrder: { action: send, channel: { $ref: "#/channels/orders" } }
"##;

const WORKS: &str = r#"use roles { shop, carrier }

type Order { id: Text, city: Text }
type Parcel { number: Text }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  asyncapi: "shop.yaml"
  server:   "test"
  form:     plain
  send order_placed o to "shop/orders.{o.city}" headers { "x-shop": "nord", "x-order": o.id }
  hear "parcels" as carrier { on "com.carrier.parcel" p: Parcel emit parcel_moved(p) }
}

workflow sell(o: Order) -> Text {
  access { run: [shop] }
  emit order_placed(o)
  return "sold"
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return p.number
}
"#;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Folder {
        let d = std::env::temp_dir().join(format!("leash-asyncapi-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for (path, text) in files {
            std::fs::write(d.join(path), text).unwrap();
        }
        Folder(d)
    }

    fn leash(&self, args: &[&str], vars: &[(&str, &str)]) -> (bool, String) {
        let out = Command::new(BIN)
            .args(args)
            .current_dir(&self.0)
            .envs(vars.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.success(), text(&out.stdout) + &text(&out.stderr))
    }

    fn file(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap_or_default()
    }
}

/// The program, with one thing in it otherwise, against its document.
fn held(name: &str, doc: &str, main: &str, was: &str, is: &str) -> (bool, String) {
    assert!(was.is_empty() || main.contains(was), "no `{was}`");
    let main = match was {
        "" => main.to_string(),
        _ => main.replace(was, is),
    };
    let files = [("shop.yaml", doc), ("parcel.json", PARCEL)];
    let d = Folder::new(name, &files);
    std::fs::write(d.0.join("main.leash"), main).unwrap();
    d.leash(&["check", "."], &[])
}

fn no(name: &str, doc: &str, main: &str, was: &str, is: &str, why: &str) {
    let (ok, said) = held(name, doc, main, was, is);
    assert!(!ok, "{was} -> {is}: accepted, and should not for: {why}");
    let line = said.replace('\n', " ");
    assert!(
        line.contains(why),
        "{was} -> {is}: not for `{why}`:\n{said}"
    );
}

#[test]
fn a_program_is_held_to_the_document_of_its_broker() {
    let d = Folder::new(
        "old",
        &[
            ("shop.yaml", OLD),
            ("parcel.json", PARCEL),
            ("main.leash", DESK),
        ],
    );
    let (ok, said) = d.leash(&["test", "."], &[]);
    assert!(ok, "{said}");
    // The address is the document's: that is where it speaks, and what a
    // policy holds it to.
    let (_, said) = d.leash(&["doctor", "."], &[]);
    assert!(said.contains("mq.us.example"), "{said}");
    let no = |was: &str, is: &str, why: &str| no("old-no", OLD, DESK, was, is, why);
    no(
        "orders/{o.city}",
        "order/{o.city}",
        "no such place. It has \"orders/{city}\", \"parcels/{number}/moved\"",
    );
    no(
        "parcels/+/moved\"",
        "parcels/+\"",
        "`hear \"parcels/+\"`: the document has no such place",
    );
    no(
        "total: Int",
        "total: Text",
        "`OrderPlaced` at \"orders/{city}\" has a field `total` that is `Int`, not `Text`",
    );
    no(
        ", total: Int",
        "",
        "needs a field `total`, and `Order` has none",
    );
    no(
        "state: State",
        "state: Int",
        "`ParcelMoved` has a field `state` that is one of \"out\", \"in\", not `Int`; `ParcelLost`",
    );
    no(
        "\"production\" {",
        "\"prodution\" {",
        "no server \"prodution\" (did you mean `production`?)",
    );
    no(
        "\"us\"",
        "\"asia\"",
        "its `region` is one of eu, us, not \"asia\"",
    );
    no(
        "region:",
        "regio:",
        "no variable `regio` (did you mean `region`?)",
    );
    no(
        "  key:      BROKER_KEY\n",
        "",
        "signs in: `key: BROKER_KEY`",
    );
    no(
        "  form:     plain\n",
        "  source: \"x\"\n",
        "is the value alone, and the block puts it in a CloudEvent: `form: plain`",
    );
    no(
        "server:   \"production\" { region: \"us\" }",
        "url: \"kafkas://k.example\"",
        "the address is of `kafkas`, and the servers of the document speak mqtts",
    );
    no(
        "  asyncapi: \"shop.yaml\"\n",
        "",
        "is one of an AsyncAPI document, and none is named",
    );
    no("shop.yaml", "gone.yaml", "gone.yaml");
    // With the usual value of the variable, and an address of its own.
    let (ok, said) = held("old-a", OLD, DESK, " { region: \"us\" }", "");
    assert!(ok, "{said}");
    let own = "url: BROKER_URL";
    let (ok, said) = held(
        "old-b",
        OLD,
        DESK,
        "server:   \"production\" { region: \"us\" }",
        own,
    );
    assert!(ok, "{said}");
}

#[test]
fn channels_messages_and_headers_of_the_newer_form() {
    let (ok, said) = held("new", NEW, WORKS, "", "");
    assert!(ok, "{said}");
    let no = |was: &str, is: &str, why: &str| no("new-no", NEW, WORKS, was, is, why);
    no(
        "  server:   \"test\"\n",
        "",
        "several servers: say which, `server: \"test\"`",
    );
    no(
        "\"x-shop\": \"nord\", ",
        "",
        "needs the header `x-shop`: `headers { \"x-shop\": ... }`",
    );
    no("orders.{o.city}", "orders.rome", "no such place");
    no(
        "shop/orders.",
        "desk/orders.",
        "no such place. It has \"shop/orders.{city}\"",
    );
    no(
        "on \"com.carrier.parcel\"",
        "on \"com.carrier.parcels\"",
        "the document has no such event there. It has \"com.carrier.parcel\"",
    );
    no(
        "type Parcel { number: Text }",
        "type Parcel { number: Int }",
        "has a field `number` that is",
    );
    no(
        "shop/orders.{o.city}",
        "notes",
        "is kept in Avro, and the program speaks JSON and text",
    );
    // A CloudEvent, whole, is what the document of the parcels asks for.
    let out = |form: &str, kind: &str| {
        let main = WORKS
            .replace("shop/orders.{o.city}\"", &format!("parcels\" {form}"))
            .replace("o to", &format!("o {kind} to"))
            .replace("type Order { id: Text, city: Text }", "type Order { number: Text }")
            .replace("\"x-shop\": \"nord\", \"x-order\": o.id", "\"x-shop\": o.number")
            .replace("hear \"parcels\" as carrier { on \"com.carrier.parcel\" p: Parcel emit parcel_moved(p) }", "")
            .replace("on signal parcel_moved as carrier", "access { run: [shop] }");
        held("new-out", NEW, &main, "", "")
    };
    let (ok, said) = out("", "as \"com.carrier.parcel\"");
    assert!(
        !ok && said.contains("is a CloudEvent, whole in the message: leave `form` out"),
        "{said}"
    );
    let (_, said) = out("", "");
    assert!(said.contains("is a CloudEvent of the type \"com.carrier.parcel\", and this one is of \"order_placed\""), "{said}");
}

#[test]
fn a_document_that_is_none_or_that_nothing_here_speaks_is_said() {
    let no = |doc: &str, why: &str| no("odd", doc, DESK, "", "", why);
    no(
        "openapi: 3.0.0",
        "it says no `asyncapi: 2.x` or `3.x` at its top",
    );
    no(
        "asyncapi: 1.2.0",
        "it is of AsyncAPI 1.2.0, and 2.x and 3.x are read",
    );
    no(
        &OLD.replace("mqtts", "wss"),
        "it speaks `wss`, which an `events` block does not",
    );
    no(
        &OLD.replace("{ default: eu, enum: [eu, us] }", "{ enum: [eu] }"),
        "is one of eu",
    );
    let bare = OLD.split("channels:").next().unwrap().to_string();
    no(&bare, "the document has no channel");
}

#[test]
fn headers_are_held_to_what_they_are() {
    let no = |was: &str, is: &str, why: &str| no("heads", NEW, WORKS, was, is, why);
    no(
        "\"x-order\"",
        "\"x order\"",
        "the name of a header is letters, digits, `-`, `_` and `.`",
    );
    no("\"x-order\"", "\"X-Shop\"", "it is there twice");
    no(
        "\"x-order\"",
        "\"Content-Type\"",
        "the engine says that one",
    );
    no(
        "\"x-order\"",
        "\"ce-type\"",
        "what a CloudEvent says of itself is said by its signal",
    );
    no(
        "\"x-order\": o.id",
        "\"x-order\": o",
        "the header \"x-order\" of `order_placed`",
    );
    no("\"x-order\": o.id", "\"x-order\": x.id", "x");
}

/// What was posted: the path, the headers and the body.
type Posted = (String, Vec<String>, String);

/// A web server that keeps what is posted to it.
struct Web {
    port: u16,
    came: Arc<Mutex<Vec<Posted>>>,
}

impl Web {
    fn new() -> Web {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let came: Arc<Mutex<Vec<_>>> = Default::default();
        let all = Arc::clone(&came);
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                let _ = r.read_line(&mut line);
                let path = line.split(' ').nth(1).unwrap_or("").to_string();
                let (mut heads, mut long) = (vec![], 0);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let h = h.trim().to_string();
                    if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        long = n.trim().parse().unwrap();
                    }
                    heads.push(h);
                }
                let mut body = vec![0; long];
                let _ = r.read_exact(&mut body);
                let body = String::from_utf8(body).unwrap();
                all.lock().unwrap().push((path, heads, body));
                let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
            }
        });
        Web { port, came }
    }
}

fn sell(d: &Folder, order: Value, vars: &[(&str, &str)]) -> String {
    let inputs = json!({ "o": order }).to_string();
    let args = [
        "run",
        ".",
        "--workflow",
        "sell",
        "--as",
        "shop",
        "--runs",
        "runs",
    ];
    let (ok, said) = d.leash(&[&args[..], &["--input", &inputs]].concat(), vars);
    assert!(ok, "{said}");
    said
}

/// A document of a service that takes them over HTTP: its value alone, with
/// its headers, at a path that the value has a part of.
#[test]
fn a_value_goes_alone_with_its_headers_to_a_path() {
    let web = Web::new();
    let doc = format!(
        r##"{{"asyncapi": "3.0.0", "info": {{}}, "servers": {{"web": {{"host": "127.0.0.1:{}", "protocol": "http", "pathname": "/in"}}}},
            "channels": {{"orders": {{"address": "orders/{{city}}", "messages": {{"m": {{"payload": {{"type": "object", "properties":
            {{"id": {{"type": "string"}}, "city": {{"type": "string"}}, "total": {{"type": "integer"}}}}}}}}}}}}}}}}"##,
        web.port
    );
    let main = r#"use roles { shop }
type Order { id: Text, city: Text, total: Int, note: Text? }
signal order_placed: Order

events desk {
  asyncapi: "shop.json"
  form:     plain
  send order_placed o to "/orders/{o.city}" headers {
    "x-order": o.id
    "x-total": o.total * 2
    "x-note":  o.note
  }
}

workflow sell(o: Order) -> Text {
  access { run: [shop] }
  emit order_placed(o)
  return "sold"
}
"#;
    let d = Folder::new("web", &[("main.leash", main), ("shop.json", &doc)]);
    let (ok, said) = d.leash(&["check", "."], &[]);
    assert!(!ok && said.contains("has no field `note`"), "{said}");
    let doc = doc.replace(
        "\"total\"",
        "\"note\": {\"type\": [\"string\", \"null\"]}, \"total\"",
    );
    std::fs::write(d.0.join("shop.json"), doc).unwrap();
    // Its address is where they go.
    sell(
        &d,
        json!({"id": "A0", "city": "lyon", "total": 1, "note": "gift"}),
        &[],
    );
    let (path, heads, _) = web.came.lock().unwrap().remove(0);
    assert_eq!(path, "/in/orders/lyon");
    assert!(heads.contains(&"x-note: gift".to_string()), "{heads:?}");
    let main = main.replace("asyncapi: \"shop.json\"", "url: EVENTS_URL");
    std::fs::write(d.0.join("main.leash"), &main).unwrap();
    let url = format!("http://127.0.0.1:{}/in/?v=1", web.port);
    let vars = [("EVENTS_URL", url.as_str())];
    sell(
        &d,
        json!({"id": "A1", "city": "lyon/../x y", "total": 3, "note": null}),
        &vars,
    );
    let (path, heads, body) = web.came.lock().unwrap().remove(0);
    assert_eq!(path, "/in/orders/lyon%2F..%2Fx%20y?v=1");
    let has = |h: &str| heads.iter().any(|x| x.eq_ignore_ascii_case(h));
    assert!(has("x-order: A1") && has("x-total: 6"), "{heads:?}");
    assert!(has("content-type: application/json"), "{heads:?}");
    let about = |h: &String| h.starts_with("ce-") || h.starts_with("x-note");
    assert!(!heads.iter().any(about), "{heads:?}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["id"], "A1");
    assert_eq!(body["specversion"], Value::Null);

    // A header is one line, and a part of a path is a part: neither is sent
    // otherwise, and both are written down.
    sell(
        &d,
        json!({"id": "A\nx-a: 1", "city": "lyon", "total": 3, "note": null}),
        &vars,
    );
    sell(
        &d,
        json!({"id": "A3", "city": "..", "total": 3, "note": null}),
        &vars,
    );
    assert!(web.came.lock().unwrap().is_empty());
    let log = d.file("runs/events/desk.jsonl");
    assert!(
        log.contains("is not one line") && log.contains("is no part of a path"),
        "{log}"
    );
    // To a web address, a place is a path.
    let main = main
        .replace("\"/orders", "\"orders")
        .replace("EVENTS_URL", "\"https://x.example\"");
    std::fs::write(d.0.join("main.leash"), main).unwrap();
    let (ok, said) = d.leash(&["check", "."], &[]);
    assert!(
        !ok && said.contains("a place there is a path of it"),
        "{said}"
    );
}

/// The document is part of the program: it stands at its address, and a kept
/// version has it.
#[test]
fn a_document_that_changed_is_another_plan() {
    let d = Folder::new(
        "plan",
        &[
            ("shop.yaml", OLD),
            ("parcel.json", PARCEL),
            ("main.leash", DESK),
        ],
    );
    let plan = |d: &Folder| d.leash(&["plan", ".", "--json", "yes"], &[]).1;
    let before = plan(&d);
    assert_eq!(before, plan(&d));
    let wider = PARCEL.replace("[\"out\", \"in\"]", "[\"out\", \"in\", \"lost\"]");
    std::fs::write(d.0.join("parcel.json"), wider).unwrap();
    let (ok, said) = d.leash(&["check", "."], &[]);
    assert!(!ok && said.contains("lost"), "{said}");
    std::fs::write(d.0.join("parcel.json"), format!("{PARCEL} ")).unwrap();
    assert_ne!(before, plan(&d));
}
