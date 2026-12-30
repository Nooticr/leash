//! `api shop { openapi: "shop.yaml" ... operation "getOrder" }`: a program's
//! tools read from the document of their service and held to it, and their
//! requests sent to a stand-in of the service.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SHOP: &str = r##"
openapi: 3.1.0
info: { title: Shop, version: "1" }
servers: [{ url: "https://shop.example/v1" }]
paths:
  /orders:
    get:
      operationId: listOrders
      parameters:
        - { name: status, in: query, required: true, schema: { type: string, enum: [open, paid, sent] } }
        - { name: per-page, in: query, schema: { type: integer } }
        - { name: X-Lang, in: header, schema: { type: string } }
      responses:
        "200": { content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Order" } } } } }
    post:
      operationId: createOrder
      requestBody: { required: true, content: { application/json: { schema: { $ref: "#/components/schemas/Order" } } } }
      responses:
        "201": { content: { application/json: { schema: { $ref: "#/components/schemas/Order" } } } }
  /orders/{id}:
    parameters: [{ name: id, in: path, required: true, schema: { type: integer } }]
    get:
      operationId: getOrder
      responses:
        "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Order" } } } }
    put:
      parameters: [{ name: dry_run, in: query, schema: { type: boolean } }]
      requestBody:
        content:
          application/x-www-form-urlencoded:
            schema: { type: object, required: [id], properties: { id: { type: string }, note: { type: string } } }
      responses: { "204": { description: Done } }
  /orders/{id}/close:
    post:
      operationId: closeOrder
      parameters: [{ name: id, in: path, required: true, schema: { type: integer } }, { name: why, in: query, schema: { type: string } }]
      responses: { "200": { content: { application/vnd.shop.v2+json: { schema: { $ref: "#/components/schemas/Order" } } } } }
  /stock:
    post:
      operationId: count
      requestBody: { content: { application/json: { schema: { type: array, items: { type: object, required: [sku], properties: { sku: { type: string } } } } } } }
      responses: { "204": { description: Done } }
    put:
      operationId: recount
      requestBody: { content: { application/xml: { schema: { type: object } } } }
      responses: { "204": { description: Done } }
components:
  schemas:
    Order:
      type: object
      required: [id, item, state]
      properties:
        id: { type: integer, readOnly: true }
        item: { type: string }
        count: { type: integer }
        price: { type: number }
        state: { type: string, enum: [open, paid, sent] }
        lines: { type: array, items: { type: object, required: [sku], properties: { sku: { type: string }, qty: { type: integer } } } }
"##;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("leash-called-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("shop.yaml"), SHOP).unwrap();
        Folder(dir)
    }
    fn load(&self, src: &str) -> Result<Program, String> {
        let at = self.0.join("main.leash");
        std::fs::write(&at, src).unwrap();
        Program::load(&at.display().to_string()).map_err(|e| e.join("\n"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const TYPES: &str = r#"use roles { owner }
type State = "open" | "paid" | "sent"
type Few = "open" | "paid"
type Item { sku: Text }
type Order { id: Int, item: Text, state: State, price: Number? }
type New { item: Text, state: Few }
"#;

/// What is said of one tool of the shop, or None when it is taken.
fn said(name: &str, more: &str, tool: &str) -> Option<String> {
    let f = Folder::new(name);
    let src = format!("{TYPES}{more}\napi shop {{\n  openapi: \"shop.yaml\"\n  {tool}\n}}\nmain() -> Text {{ return \"x\" }}\n");
    f.load(&src).err()
}

#[track_caller]
fn refused(name: &str, more: &str, tool: &str, why: &[&str]) {
    let all = said(name, more, tool).unwrap_or_else(|| panic!("taken: {tool}"));
    for w in why {
        assert!(all.contains(w), "no {w:?} in:\n{all}");
    }
}

#[track_caller]
fn taken(name: &str, more: &str, tool: &str) {
    if let Some(why) = said(name, more, tool) {
        panic!("{tool}\n{why}");
    }
}

#[test]
fn what_a_tool_says_is_what_its_operation_does() {
    // Each input by its name there, as this language would write it, or said.
    taken(
        "ok1",
        "",
        r#"tool a(id: Int) -> Order operation "getOrder" "One.""#,
    );
    taken(
        "ok2",
        "",
        r#"tool a(status: Few, per_page: Int? = none, lang: Text as header "X-Lang") -> List<Order> operation "listOrders" "Some.""#,
    );
    taken(
        "ok3",
        "",
        r#"tool a(order: New) -> Order operation "createOrder" body order "New.""#,
    );
    taken(
        "ok4",
        "",
        r#"tool a(item: Text, state: State, price: Int) -> Json operation "createOrder" "New.""#,
    );
    // One without an id, and two of its inputs of one name.
    taken(
        "ok5",
        "",
        r#"tool a(id: Int, ref: Text as "id", note: Text) operation "PUT /orders/{id}" "Notes.""#,
    );
    // A body that has no fields is the input that is nothing else.
    taken(
        "ok8",
        "",
        r#"tool a(all: List<Item>) operation "count" "Stock.""#,
    );
    // A header of the operation, made of an input that is none of its own.
    taken(
        "ok9",
        "",
        r#"tool a(status: Few, run: Text) -> List<Order> operation "listOrders" headers { "X-Lang": "l-{run}" } "Some.""#,
    );
    // An answer can be taken as it came, and a status looked at.
    taken(
        "ok6",
        "",
        r#"tool a(id: Int) -> Text operation "getOrder" "One.""#,
    );
    taken(
        "ok7",
        "",
        r#"tool a(id: Int) -> HttpReply operation "getOrder" "One.""#,
    );
}

#[test]
fn what_is_not_in_the_document_is_refused() {
    refused(
        "no1",
        "",
        r#"tool a(id: Int) -> Order operation "getOrders" "One.""#,
        &["the document has no such operation (did you mean `getOrder`?)"],
    );
    refused(
        "no2",
        "",
        r#"tool a(order: Int) -> Order operation "getOrder" "One.""#,
        &[
            "`order`: the operation takes no such input. It takes id",
            "needs `id` in its path",
            "`number: Int as \"id\"`",
        ],
    );
    refused(
        "no3",
        "",
        r#"tool a(item: Text, state: State, colour: Text) -> Order operation "createOrder" "New.""#,
        &["`colour`: the operation takes no such input. It takes item, state"],
    );
    refused(
        "no4",
        "",
        r#"tool a(per_page: Int) -> List<Order> operation "listOrders" "Some.""#,
        &["the operation needs `status` in its query"],
    );
    refused(
        "no5",
        "",
        r#"tool a(id: Int, what: New) -> Order operation "getOrder" body what "One.""#,
        &["`body what`: the operation is sent no body"],
    );
    refused(
        "no6",
        "",
        r#"tool a(id: Int) -> Order operation "getOrder" as form "One.""#,
        &["the document says how its body is written"],
    );
    refused(
        "no8",
        "",
        r#"tool a(all: Json) operation "recount" "Stock.""#,
        &["xml"],
    );
    refused(
        "no9",
        "",
        r#"tool a(id: Int) -> Order operationId "getOrder" "One.""#,
        &["or `operation \"getOrder\"` in an `api` with the document of its service"],
    );
    refused(
        "no7",
        "",
        r#"tool a(id: Int, again: Int as "id") -> Order operation "getOrder" "One.""#,
        &["`again`: another of its inputs is the operation's `id` already"],
    );
}

#[test]
fn the_types_of_a_tool_are_held_to_the_document() {
    refused(
        "ty1",
        "",
        r#"tool a(id: Text) -> Order operation "getOrder" "One.""#,
        &["`id`: in the document it is `Int`, not `Text`"],
    );
    refused(
        "ty2",
        "type Odd { id: Int, itm: Text }",
        r#"tool a(id: Int) -> Odd operation "getOrder" "One.""#,
        &["what it answers has no field `itm`, and `Odd` does (did you mean `item`?)"],
    );
    refused(
        "ty3",
        "type Short { id: Int, state: Few }",
        r#"tool a(id: Int) -> Short operation "getOrder" "One.""#,
        &["what it answers has a field `state` that may be \"sent\" too, which `Few` has not"],
    );
    refused(
        "ty4",
        "type Line { sku: Int }\ntype Deep { lines: List<Line>? }",
        r#"tool a(id: Int) -> Deep operation "getOrder" "One.""#,
        &["has a field `lines` that is a list, of which each has a field `sku` that is `Text`, not `Int`"],
    );
    refused(
        "ty5",
        "",
        r#"tool a(id: Int) -> List<Order> operation "getOrder" "One.""#,
        &["what it answers is a record of id, item"],
    );
    refused(
        "ty6",
        "",
        r#"tool a(status: Text) -> List<Order> operation "listOrders" "Some.""#,
        &["is one of \"open\", \"paid\", \"sent\", not any `Text`"],
    );
    refused(
        "ty7",
        "type Half { state: State }",
        r#"tool a(order: Half) -> Order operation "createOrder" body order "New.""#,
        &["needs a field `item`, and `Half` has none"],
    );
    refused(
        "ty8",
        "type Maybe { item: Text?, state: State }",
        r#"tool a(order: Maybe) -> Order operation "createOrder" body order "New.""#,
        &["needs its `item`, and `Maybe.item` may be none"],
    );
    refused(
        "ty9",
        "type More = \"open\" | \"lost\"",
        r#"tool a(status: More) -> List<Order> operation "listOrders" "Some.""#,
        &["is one of \"open\", \"paid\", \"sent\", and `More` has \"lost\""],
    );
}

#[test]
fn the_document_is_a_file_of_the_program() {
    let one = |of: &str| {
        format!("api shop {{\n  {of}\n  tool a(id: Int) -> Json operation \"getOrder\" \"One.\"\n}}\nmain() -> Text {{ return \"x\" }}\n")
    };
    let f = Folder::new("file");
    let why = |of: &str| f.load(&one(of)).err().unwrap_or_default();
    let address = why("openapi: \"https://shop.example/openapi.json\"");
    assert!(
        address.contains("https://shop.example/openapi.json is not fetched: `leash fetch`"),
        "{address}"
    );
    assert!(why("openapi: \"none.yaml\"").contains("none.yaml"));
    let up = why("openapi: \"../shop.yaml\"");
    assert!(up.contains("shop.yaml"), "{up}");
    let none = why("url: \"https://shop.example\"");
    assert!(
        none.contains("names that file, `openapi: \"service.yaml\"`"),
        "{none}"
    );
    // Where the service is, unless the program says it.
    let p = f.load(&one("openapi: \"shop.yaml\"")).unwrap();
    assert_eq!(
        p.file.tools[0].url.as_deref(),
        Some("https://shop.example/v1")
    );
    let p = f
        .load(&one(
            "openapi: \"shop.yaml\"  url: \"https://test.example\"",
        ))
        .unwrap();
    assert_eq!(p.file.tools[0].url.as_deref(), Some("https://test.example"));
    let nowhere = SHOP.replace("servers: [{ url: \"https://shop.example/v1\" }]", "");
    std::fs::write(f.0.join("shop.yaml"), nowhere).unwrap();
    let why = why("openapi: \"shop.yaml\"");
    assert!(
        why.contains("which `shop.yaml` does not say (`servers`)"),
        "{why}"
    );
}

type Asked = Arc<Mutex<Vec<String>>>;

/// A stand-in of the shop: what it was asked, line by line.
fn shop() -> (u16, Asked) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked: Asked = Default::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let (mut first, mut said, mut length) = (String::new(), String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if low.starts_with("x-lang:") || low.contains("vnd.shop") {
                    said += &format!(" [{}]", low.trim());
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            let first = first.trim().trim_end_matches(" HTTP/1.1").to_string();
            let one = json!({"id": 7, "item": "Chair", "state": "open", "price": 12.5});
            let answer = match first.starts_with("GET /v1/orders?") {
                true => json!([one, one]).to_string(),
                false => one.to_string(),
            };
            let line = format!("{first}{said} {}", String::from_utf8_lossy(&body));
            kept.lock().unwrap().push(line.trim().to_string());
            let _ = write!(
                &s,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (port, asked)
}

#[test]
fn it_is_asked_for_as_the_document_says() {
    let (port, asked) = shop();
    let f = Folder::new("asked");
    let src = format!(
        r#"{TYPES}
api shop {{
  url: "http://127.0.0.1:{port}/v1"
  openapi: "shop.yaml"
  tool some(status: State, size: Int as "per-page", lang: Text as header "X-Lang") -> List<Order> operation "listOrders" "Some."
  tool one(number: Int as "id") -> Order operation "getOrder" "One."
  tool add(order: New) -> Order operation "createOrder" body order "New."
  tool put_note(id: Int, ref: Text as "id", dry_run: Bool, note: Text) -> Json operation "PUT /orders/{{id}}" "Notes."
  tool close(number: Int as "id", why: Text) -> Order operation "closeOrder" "Closes one."
}}
main() -> Text {{
  call some(status: "open", size: 2, lang: "fr") -> all: List<Order>
  call one(number: 7) -> one: Order
  call add(order: New {{ item: "Lamp", state: "paid" }}) -> made: Order
  call put_note(id: 7, ref: "r 1", dry_run: true, note: "soon") -> done: Json
  call close(number: 7, why: "late") -> shut: Order
  return "{{all.len}} {{one.item}} {{made.state}} {{shut.id}}"
}}
"#
    );
    let p = f.load(&src).unwrap_or_else(|e| panic!("{e}"));
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Done(v) if v == "2 Chair open 7"),
        "{:?}",
        r.outcome
    );
    let sent = asked.lock().unwrap().clone();
    assert_eq!(
        sent[0],
        "GET /v1/orders?status=open&per-page=2 [x-lang: fr]"
    );
    assert_eq!(sent[1], "GET /v1/orders/7");
    let (head, body) = sent[2]
        .split_once(' ')
        .and_then(|(m, r)| r.split_once(' ').map(|(p, b)| (format!("{m} {p}"), b)))
        .unwrap();
    assert_eq!(head, "POST /v1/orders");
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body, json!({"item": "Lamp", "state": "paid"}));
    assert_eq!(sent[3], "PUT /v1/orders/7?dry_run=true note=soon&id=r+1");
    // No body, and an answer in a JSON of its own name.
    assert_eq!(
        sent[4],
        "POST /v1/orders/7/close?why=late [accept: application/vnd.shop.v2+json]"
    );
}

/// A run that was left waiting goes on with the document its version had.
#[test]
fn a_kept_version_keeps_its_document() {
    let f = Folder::new("kept");
    let src = format!("{TYPES}\napi shop {{\n  openapi: \"shop.yaml\"\n  tool one(id: Int) -> Order operation \"getOrder\" \"One.\"\n}}\nmain() -> Text {{ return \"x\" }}\n");
    let p = f.load(&src).unwrap();
    let journal = f.0.join("runs/a.jsonl").display().to_string();
    std::fs::create_dir_all(f.0.join("runs")).unwrap();
    leash::versions::keep(&p, &journal).unwrap();
    std::fs::write(f.0.join("shop.yaml"), SHOP.replace("/orders", "/sales")).unwrap();
    let main = f.0.join("main.leash").display().to_string();
    let now = Program::load(&main).unwrap();
    assert_eq!(now.file.tools[0].apis[0].path, "/sales/{id}");
    assert_ne!(now.plan, p.plan);
    let store = leash::versions::store_of(&journal);
    let old = leash::versions::load(&store, &p.plan, &now).unwrap();
    assert_eq!(old.file.tools[0].apis[0].path, "/orders/{id}");
}
