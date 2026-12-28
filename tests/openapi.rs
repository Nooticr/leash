//! `leash tools add ... --from openapi`: a service's own document, written as
//! an `api` of the program. What is written is held to the compiler here, and
//! its requests to a stand-in of the service.

use leash::openapi::{parse, write, Written};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

const SHOP: &str = r##"
openapi: 3.1.0
info: { title: "Corner Shop API - v2", version: 2.4.0 }
servers: [{ url: "https://{region}.shop.example/v2/", variables: { region: { default: eu } } }]
security: [{ token: [] }]
tags: [{ name: orders }]
paths:
  /orders/{order-id}:
    parameters:
      - { name: order-id, in: path, required: true, schema: { type: integer } }
    get:
      operationId: getOrder
      tags: [orders]
      summary: One order
      responses:
        "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Order" } } } }
        default: { content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } } }
    patch:
      operationId: changeOrder
      tags: [orders]
      parameters:
        - { name: If-Match, in: header, required: true, schema: { type: string }, description: "The {etag} it was read with" }
        - { name: dry_run, in: query, schema: { type: boolean, default: false } }
      requestBody:
        required: true
        content:
          application/merge-patch+json:
            schema: { $ref: "#/components/schemas/Order" }
      responses: { "204": { description: Done } }
  /orders:
    get:
      operationId: orders.list
      tags: [orders]
      description: |
        Orders, newest first.
        <p>A page at a time.</p>
      parameters:
        - { name: status, in: query, schema: { type: array, items: { $ref: "#/components/schemas/Status" } } }
        - { name: ids, in: query, explode: false, schema: { type: array, items: { type: integer } } }
        - { name: filter, in: query, style: deepObject, schema: { type: object, properties: { city: { type: string }, min-total: { type: number } } } }
        - { name: "page[size]", in: query, schema: { type: integer, default: 20 }, description: How many }
        - { name: X-Shop-Key, in: header, schema: { type: string } }
        - { name: Accept, in: header, schema: { type: string } }
      responses:
        "200": { content: { application/json: { schema: { type: object, required: [items], properties: { items: { type: array, items: { $ref: "#/components/schemas/Order" } }, next: { type: [string, "null"] } } } } } }
  /photos:
    post:
      requestBody: { content: { multipart/form-data: { schema: { type: object, required: [file], properties: { file: { type: string, format: binary }, note: { type: string } } } } } }
      responses: { "201": { content: { text/plain: {} } } }
  /notes:
    post:
      operationId: note
      requestBody: { content: { application/x-www-form-urlencoded: { schema: { type: object, required: [body], properties: { body: { type: string } } } } } }
      responses: { "200": { content: { application/json: {} } } }
  /xml:
    post:
      requestBody: { content: { application/x-protobuf: { schema: {} } } }
      responses: { "200": {} }
  /session:
    get:
      parameters: [{ name: my sid, in: cookie, required: true, schema: { type: string } }]
      responses: { "200": {} }
components:
  securitySchemes: { token: { type: http, scheme: bearer } }
  schemas:
    Status: { type: string, enum: [open, "on hold", closed] }
    Money: { type: object, required: [cents], properties: { cents: { type: integer }, currency: { type: string, const: EUR } } }
    Problem: { type: object, properties: { detail: { type: string } } }
    Named: { type: object, required: [name], properties: { name: { type: string, description: 'Who ordered: "Ana"' } } }
    Order:
      allOf:
        - { $ref: "#/components/schemas/Named" }
        - type: object
          required: [id, total, status]
          properties:
            id: { type: integer, readOnly: true }
            status: { $ref: "#/components/schemas/Status" }
            total: { $ref: "#/components/schemas/Money" }
            secret: { type: string, writeOnly: true }
            parts: { type: array, items: { $ref: "#/components/schemas/Order" } }
            labels: { type: object, additionalProperties: { type: string } }
            more: { oneOf: [{ type: string }, { type: object }] }
            "x-rate": { type: number }
"##;

fn written(doc: &str, only: &[&str]) -> Written {
    let doc = parse(doc).unwrap();
    let only: Vec<String> = only.iter().map(|s| s.to_string()).collect();
    write(
        &doc,
        "https://shop.example/openapi.yaml",
        None,
        &only,
        &HashSet::new(),
    )
    .unwrap()
}

/// What is written is a file of a program: the compiler takes it.
fn passes(text: &str) {
    let src = format!("use roles {{ owner }}\nmain() -> Text {{ return \"x\" }}\n{text}");
    if let Err(e) = Program::parse(&src) {
        panic!("{}\n{text}", e.join("\n"));
    }
}

fn has(text: &str, all: &[&str]) {
    for a in all {
        assert!(text.contains(a), "no {a:?} in:\n{text}");
    }
}

#[test]
fn a_document_is_an_api_of_the_program() {
    let w = written(SHOP, &[]);
    passes(&w.text);
    assert_eq!(w.set, "corner_shop");
    assert_eq!(w.keys, ["CORNER_SHOP_KEY"]);
    assert_eq!(
        w.tools,
        [
            "get_order",
            "change_order",
            "orders_list",
            "post_photos",
            "note"
        ]
    );
    has(
        &w.text,
        &[
            "url: \"https://eu.shop.example/v2\"\n  key: CORNER_SHOP_KEY\n",
            // The path keeps its hole, under a name a program can say.
            "tool get_order(order_id: Int) -> Order\n",
            "get \"/orders/{order_id}\" \"One order\"",
            // A header is an input of the call; braces are no part of a text.
            "    order_id: Int,\n    /// The (etag) it was read with\n    if_match: Text as header \"If-Match\",\n",
            // What the service fills in is not sent, and what only it is
            // sent is not read.
            "    secret: Text? = none",
            "x_rate: Number? as \"x-rate\" = none",
            "type OrderInput {\n  /// Who ordered: \"Ana\"\n  name: Text,\n  status: StatusInput,\n",
            "patch \"/orders/{order_id}\" \"PATCH /orders/order-id\"",
            // Lists once for each value, or in one text; a field of its own.
            "status: List<StatusInput>? = none",
            "/// Several, with commas between them\n    ids: Text? = none",
            "filter_city: Text? as \"filter[city]\" = none",
            "filter_min_total: Number? as \"filter[min-total]\" = none",
            "/// How many. Default: 20\n    page_size: Int? as \"page[size]\" = none",
            "\"Orders, newest first. A page at a time.\"",
            "-> OrdersListAnswer\n",
            "tool post_photos(file: File, note: Text? = none) -> Text\n    post \"/photos\" as parts headers { \"Accept\": \"text/plain\" } \"POST /photos\"",
            "tool note(body: Text) -> Json?\n    post \"/notes\" as form",
            // The service may have one more tomorrow.
            "type Status = \"open\" | \"on hold\" | \"closed\" | Text\n",
            // A shape may hold itself, and one under the name of a type of
            // the language is the program's own.
            "  parts: List<Order>?,\n",
            "  labels: Map<Text, Text>?,\n",
            "  more: Json?,\n",
            "  /// Who ordered: \"Ana\"\n  name: Text,\n",
            "  id: Int,\n",
            // One whose name is no name of the language's, in quotes.
            "  \"x-rate\": Number?,\n",
            "  next: Text?,\n",
            // What has no request the engine makes, and why.
            "// - POST /xml: its body is application/x-protobuf",
            "// - GET /session: it wants a cookie of no name that one can have, `my sid`",
        ],
    );
    let order = w.text.split("type Order {").nth(1).unwrap();
    let order = order.split('}').next().unwrap();
    assert!(!order.contains("secret"), "{order}");
    // The key is the engine's to give, as what it accepts.
    for no in ["header \"Accept\"", "{etag}", "Problem"] {
        assert!(!w.text.contains(no), "{no} in:\n{}", w.text);
    }
    let change = w.text.split("tool change_order(").nth(1).unwrap();
    let change = change.split("tool ").next().unwrap();
    assert!(!change.contains("id: Int?"), "{change}");
    has(
        change,
        &[
            "dry_run: Bool? as query \"dry_run\" = none",
            "Default: false",
        ],
    );
}

#[test]
fn a_part_of_a_document_is_chosen() {
    let just = |only: &[&str]| written(SHOP, only).tools.join(" ");
    assert_eq!(just(&["orders"]), "get_order change_order orders_list");
    assert_eq!(just(&["getOrder", "note"]), "get_order note");
    assert_eq!(just(&["/orders"]), "get_order change_order orders_list");
    assert_eq!(just(&["GET /orders"]), "orders_list");
    assert_eq!(just(&["orders_list"]), "orders_list");
    // Only what the chosen ones take and give is written.
    let w = written(SHOP, &["note"]);
    assert!(!w.text.contains("type "), "{}", w.text);
    let doc = parse(SHOP).unwrap();
    let said = |only: &str| {
        let only = [only.to_string()];
        write(&doc, "x.yaml", None, &only, &HashSet::new()).unwrap_err()
    };
    assert!(
        said("getOrdr").contains("no such request, tag or path"),
        "{}",
        said("getOrdr")
    );
    assert!(said("getOrdr").contains("getOrder"), "{}", said("getOrdr"));
    assert!(
        said("/session").contains("none of its requests can be a tool"),
        "{}",
        said("/session")
    );
    // More than a person reads is not written unasked.
    let mut paths = json!({});
    for i in 0..70 {
        paths[format!("/a{i}/x")] =
            json!({"get": {"tags": [if i % 3 == 0 { "cats" } else { "dogs" }], "responses": {}}});
    }
    let big = json!({"openapi": "3.0.0", "info": {"title": "Big"}, "servers": [{"url": "https://b.example"}], "paths": paths});
    let why = write(&big, "x.json", None, &[], &HashSet::new()).unwrap_err();
    has(&why, &["70 requests", "--only", "dogs (46), cats (24)"]);
    let all = ["all".to_string()];
    let w = write(&big, "x.json", None, &all, &HashSet::new()).unwrap();
    assert_eq!(w.tools.len(), 70);
    passes(&w.text);
}

#[test]
fn an_older_document_says_the_same() {
    let doc = json!({
        "swagger": "2.0", "info": {"title": "Old", "version": "1"},
        "host": "old.example", "basePath": "/api", "schemes": ["http", "https"],
        "consumes": ["application/json"], "produces": ["application/json"],
        "securityDefinitions": {"k": {"type": "apiKey", "in": "header", "name": "X-Key"}, "a": {"type": "apiKey", "in": "header", "name": "X-App"}},
        "security": [{"k": [], "a": []}],
        "parameters": {"page": {"name": "page", "in": "query", "type": "integer"}},
        "paths": {
            "/things/{id}/photo": {"get": {"operationId": "photo", "responses": {"200": {"schema": {"type": "file"}}}}},
            "/things/{id}/thumb": {"get": {"operationId": "thumb", "produces": ["image/png"], "responses": {"200": {"schema": {"type": "file"}}}}},
            "/things/{id}": {"parameters": [{"name": "id", "in": "path", "type": "string", "required": true}],
                "put": {"operationId": "PutThing", "parameters": [{"in": "body", "name": "thing", "required": true, "schema": {"$ref": "#/definitions/List"}}, {"$ref": "#/parameters/page"}],
                    "responses": {"200": {"schema": {"type": "array", "items": {"$ref": "#/definitions/List"}}}}},
                "post": {"operationId": "upload", "consumes": ["multipart/form-data"], "parameters": [{"in": "formData", "name": "f", "type": "file", "required": true}, {"in": "formData", "name": "tags", "type": "array", "items": {"type": "string"}, "collectionFormat": "multi"}], "responses": {"default": {"description": "ok"}}}}},
        "definitions": {"List": {"type": "object", "properties": {"id": {"type": "string"}, "when": {"type": "string", "format": "date-time"}}}}
    });
    let w = written(&doc.to_string(), &[]);
    passes(&w.text);
    assert_eq!(w.keys, ["OLD_KEY", "OLD_X_APP"]);
    has(
        &w.text,
        &[
            "url: \"https://old.example/api\"",
            "key: OLD_KEY\n  header: \"X-Key\"\n  headers { \"X-App\": OLD_X_APP }\n",
            // `List` is a type of the language: the service's has another name.
            "-> List<OldList>",
            "page: Int? as query \"page\" = none",
            "body_id: Text? as \"id\" = none",
            "f: File,",
            "as parts",
            "tool photo(id: Text) -> File",
            "tool thumb(id: Text) -> Image",
        ],
    );
}

#[test]
fn a_caller_is_let_in_as_the_document_says() {
    let with = |way: Value, base: &str| {
        let doc = json!({"openapi": "3.0.0", "info": {"title": "D"}, "servers": [{"url": base}],
            "security": [{"w": ["read", "write"]}],
            "components": {"securitySchemes": {"w": way}},
            "paths": {"/x": {"get": {"parameters": [{"name": "api_key", "in": "query", "schema": {"type": "string"}}], "responses": {}}}}});
        let w = written(&doc.to_string(), &[]);
        passes(&w.text);
        w
    };
    let at = "https://d.example";
    let w = with(json!({"type": "http", "scheme": "basic"}), at);
    has(
        &w.text,
        &["// D_KEY holds `Basic ` and the base64 of `name:password`.\n  key: D_KEY\n  header: \"Authorization\"\n"],
    );
    let w = with(json!({"type": "apiKey", "in": "query", "name": "x"}), at);
    has(&w.text, &["query: \"x\"", "api_key: Text? = none"]);
    let w = with(
        json!({"type": "apiKey", "in": "query", "name": "api_key"}),
        at,
    );
    has(&w.text, &["query: \"api_key\"", "tool get_x() -> Text"]);
    let flow = json!({"type": "oauth2", "flows": {"clientCredentials": {"tokenUrl": "/oauth/token", "scopes": {}}}});
    let w = with(flow, at);
    has(
        &w.text,
        &["oauth { token: \"https://d.example/oauth/token\" client: D_CLIENT secret: D_SECRET scopes: [\"read\", \"write\"] }"],
    );
    assert_eq!(w.keys, ["D_CLIENT", "D_SECRET"]);
    let flow = json!({"type": "oauth2", "flows": {"authorizationCode": {"tokenUrl": "https://d.example/t", "scopes": {}}}});
    has(
        &with(flow, at).text,
        &["// D_KEY holds an access token", "key: D_KEY"],
    );
    // Where the document does not say where the service is, the machine does.
    let doc = r#"{"openapi": "3.0.0", "info": {"title": "D"}, "paths": {"/x": {"get": {"responses": {}}}}}"#;
    let w = write(&parse(doc).unwrap(), "d.json", None, &[], &HashSet::new()).unwrap();
    assert_eq!(w.keys, ["D_URL"]);
    has(&w.text, &["url: D_URL\n"]);
    // Or it is where the document was read.
    has(&written(doc, &[]).text, &["url: \"https://shop.example\""]);
}

#[test]
fn what_is_no_such_document_is_said() {
    for (doc, why) in [
        ("[1, 2]", "no OpenAPI document"),
        (
            "openapi: 4.0.0\n",
            "OpenAPI 4.0.0: 3.0, 3.1 and Swagger 2.0 are read",
        ),
        ("asyncapi: 3.0.0\n", "an AsyncAPI document"),
        ("{\"openapi\": ", "not JSON"),
        ("a: [", "neither JSON nor YAML"),
    ] {
        let said = parse(doc).unwrap_err();
        assert!(said.contains(why), "{said}");
    }
    let none = parse("openapi: 3.0.0\n").unwrap();
    let said = write(&none, "x", None, &[], &HashSet::new()).unwrap_err();
    assert!(said.contains("describes no request"), "{said}");
    // A shape that goes round is no reason to go on for ever.
    let round = r##"{"openapi": "3.0.0", "info": {"title": "R"}, "servers": [{"url": "https://r.example"}],
        "paths": {"/x": {"get": {"responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/A"}}}}}}}},
        "components": {"schemas": {"A": {"$ref": "#/components/schemas/B"}, "B": {"$ref": "#/components/schemas/A"}}}}"##;
    passes(&written(round, &[]).text);
    let round = r##"{"openapi": "3.0.0", "info": {"title": "R"}, "servers": [{"url": "https://r.example"}],
        "paths": {"/x": {"get": {"responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/A"}}}}}}}},
        "components": {"schemas": {"A": {"allOf": [{"$ref": "#/components/schemas/A"}, {"type": "object", "properties": {"a": {"type": "string"}}}]}, "C": {"type": "array", "items": {"$ref": "#/components/schemas/C"}}}}}"##;
    passes(&written(round, &[]).text);
}

type Asked = Arc<Mutex<Vec<String>>>;

/// A stand-in of the shop: it keeps what it was asked, and answers an order.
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
                if low.starts_with("if-match:") || low.starts_with("authorization:") {
                    said += &format!(" [{}]", line.trim());
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            let first = first.trim().trim_end_matches(" HTTP/1.1");
            let line = format!("{first}{said} {}", String::from_utf8_lossy(&body));
            let one = json!({"id": 7, "name": "Ana", "status": "on hold", "total": {"cents": 450}, "x-rate": 2});
            let answer = match first {
                f if f.starts_with("GET /v2/orders?") => {
                    json!({"items": [one], "next": null}).to_string()
                }
                f if f.starts_with("GET") => one.to_string(),
                _ => String::new(),
            };
            kept.lock().unwrap().push(line);
            let code = if answer.is_empty() {
                "204 No Content"
            } else {
                "200 OK"
            };
            let mut out = &s;
            let _ = write!(
                out,
                "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (port, asked)
}

#[test]
fn what_is_written_calls_the_service() {
    let (port, asked) = shop();
    let w = written(SHOP, &["orders"]);
    let api = w
        .text
        .replace(
            "https://eu.shop.example",
            &format!("http://127.0.0.1:{port}"),
        )
        .replace("  key: CORNER_SHOP_KEY\n", "");
    let src = format!(
        r#"use roles {{ owner }}
main() -> Text {{
  call orders_list(status: ["open", "on hold"], filter_city: "Lyon", page_size: 2) -> found: OrdersListAnswer
  let first = found.items.at(1)
  call get_order(order_id: first.id) -> one: Order
  call change_order(order_id: one.id, if_match: "\"v1\"", name: "Ana", status: "closed", total: one.total, dry_run: true) -> done: Text
  return "{{first.name}} {{one.total.cents}} {{found.next == none}} [{{done}}]"
}}
{api}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Done(v) if v == "Ana 450 true []"),
        "{:?}",
        r.outcome
    );
    let sent = asked.lock().unwrap().clone();
    assert_eq!(
        sent[0].trim(),
        "GET /v2/orders?status=open&status=on%20hold&filter%5Bcity%5D=Lyon&page%5Bsize%5D=2"
    );
    assert_eq!(sent[1].trim(), "GET /v2/orders/7");
    let (head, body) = sent[2].split_once('{').unwrap();
    assert_eq!(
        head.trim(),
        "PATCH /v2/orders/7?dry_run=true [If-Match: \"v1\"]"
    );
    let body: Value = serde_json::from_str(&format!("{{{body}")).unwrap();
    assert_eq!(
        body,
        json!({"name": "Ana", "status": "closed", "total": {"cents": 450}})
    );
}

/// The document is fetched the way the environment says: through the proxy,
/// or past it, where `NO_PROXY` names the host or the variable is empty. The
/// name is one that no machine has, so that only the way tells.
#[test]
fn the_document_is_fetched_by_the_way_the_environment_says() {
    use std::io::{Read, Write};
    let dir = std::env::temp_dir().join(format!("leash-openapi-way-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), "main() -> Text { return \"x\" }\n").unwrap();
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", proxy.local_addr().unwrap());
    let asked = std::thread::spawn(move || {
        let (mut s, _) = proxy.accept().unwrap();
        let mut buf = [0; 2000];
        let n = s.read(&mut buf).unwrap();
        s.write_all(b"HTTP/1.1 502 No\r\ncontent-length: 0\r\n\r\n")
            .unwrap();
        String::from_utf8_lossy(&buf[..n]).to_string()
    });
    let run = |vars: &[(&str, &str)]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
        for v in ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY"] {
            c.env_remove(v).env_remove(v.to_lowercase());
        }
        let out = (c.args(["tools", "add"]).arg(&dir))
            .args([
                "http://docs.invalid/shop.json",
                "--from",
                "openapi",
                "--as",
                "shop",
            ])
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stderr).to_string()
    };
    let shut = "http://127.0.0.1:9";
    let past = run(&[("HTTP_PROXY", shut), ("NO_PROXY", "other.example,.invalid")]);
    has(&past, &["docs.invalid"]);
    assert!(!past.contains("proxy"), "{past}");
    let none = run(&[("ALL_PROXY", ""), ("HTTP_PROXY", " ")]);
    assert!(!none.contains("proxy"), "{none}");
    has(
        &run(&[("HTTP_PROXY", shut), ("NO_PROXY", "other.example")]),
        &[
            "it went through the proxy that `HTTP_PROXY` names",
            "`NO_PROXY`",
        ],
    );
    run(&[("HTTPS_PROXY", ""), ("HTTP_PROXY", &at)]);
    let asked = asked.join().unwrap();
    assert!(asked.contains("docs.invalid"), "{asked}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The command writes a file of the program and takes nothing away.
#[test]
fn the_command_writes_a_file_of_the_program() {
    let dir = std::env::temp_dir().join(format!("leash-openapi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        "use roles { owner }\ntype Status { a: Int }\nmain() -> Text { return \"x\" }\n",
    )
    .unwrap();
    let doc = dir.join("shop.yaml");
    std::fs::write(&doc, SHOP).unwrap();
    let run = |more: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(["tools", "add"])
            .args([&dir, &doc])
            .args(["--from", "openapi"])
            .args(more)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), said)
    };
    let (ok, said) = run(&["--as", "shop", "--only", "getOrder,note"]);
    assert!(ok, "{said}");
    has(
        &said,
        &[
            "shop.leash: `api shop` with 2 tool(s)",
            "get_order, note",
            "It needs SHOP_KEY",
        ],
    );
    let text = std::fs::read_to_string(dir.join("shop.leash")).unwrap();
    // The program has a `Status` of its own.
    has(&text, &["type ShopStatus = \"open\""]);
    assert!(!run(&["--as", "shop"]).0);
    has(&run(&["--as", "shop"]).1, &["has a `shop` already", "--as"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("shop.leash")).unwrap(),
        text
    );
    has(&run(&["--as", "a b"]).1, &["is not a name"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_delete_keeps_the_body_its_document_gives_it() {
    let w = written(
        r##"
openapi: 3.2.0
info: { title: Files, version: "1" }
servers: [{ url: "https://files.example" }]
paths:
  /contents/{path}:
    parameters: [{ name: path, in: path, required: true, schema: { type: string } }]
    delete:
      operationId: drop
      parameters: [{ name: dry, in: query, schema: { type: boolean } }]
      requestBody: { required: true, content: { application/json: { schema: { type: object, required: [sha], properties: { sha: { type: string } } } } } }
      responses: { "200": { description: ok, content: { application/json: { schema: { type: object } } } } }
  /rows:
    delete:
      operationId: dropRows
      requestBody: { required: true, content: { application/json: { schema: { type: array, items: { type: integer } } } } }
      responses: { "200": { description: ok, content: { application/json: { schema: { type: object } } } } }
    query:
      operationId: askRows
      requestBody: { required: true, content: { application/json: { schema: { type: object, required: [q], properties: { q: { type: string } } } } } }
      responses: { "200": { description: ok, content: { application/json: { schema: { type: object } } } } }
    additionalOperations:
      PURGE:
        operationId: purgeRows
        responses: { "200": { description: ok, content: { application/json: { schema: { type: object } } } } }
"##,
        &[],
    );
    passes(&w.text);
    has(
        &w.text,
        &[
            "tool drop(path: Text, sha: Text, dry: Bool? as query \"dry\" = none)",
            "delete \"/contents/{path}\" as json",
            "tool drop_rows(payload: List<Int>) -> Json\n    delete \"/rows\" body payload",
            "tool ask_rows(q: Text) -> Json\n    method \"QUERY\" \"/rows\"",
            "tool purge_rows() -> Json\n    method \"PURGE\" \"/rows\"",
        ],
    );
}

/// As a payment service writes its own: lists and ranges in brackets, a field
/// that an empty text clears, a request at a server of its own.
const PAY: &str = r##"
openapi: 3.0.0
info: { title: Pay, version: "1" }
servers: [{ url: "https://api.pay.example/" }]
security: [{ key: [] }]
paths:
  /charges:
    get:
      operationId: listCharges
      parameters:
        - { name: created, in: query, style: deepObject, explode: true, description: "When", schema: { anyOf: [{ type: object, properties: { gte: { type: integer }, lt: { type: integer } } }, { type: integer }] } }
        - { name: expand, in: query, style: deepObject, explode: true, schema: { type: array, items: { type: string } } }
        - { name: moved, in: query, style: deepObject, explode: true, schema: { type: object, properties: { paid_at: { type: object, properties: { gt: { type: integer } } }, way: { type: string, enum: [in, out] } } } }
      responses: { "200": { content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Charge" } } } } } }
    post:
      operationId: charge
      requestBody:
        content:
          application/x-www-form-urlencoded:
            encoding: { expand: { style: deepObject, explode: true }, lines: { style: deepObject, explode: true } }
            schema:
              type: object
              required: [cents, way]
              properties:
                cents: { type: integer }
                way: { type: string, enum: [card, bank] }
                expand: { type: array, items: { type: string } }
                lines: { type: array, items: { type: object, required: [sku], properties: { sku: { type: string } } } }
                note: { anyOf: [{ type: string }, { type: string, enum: [""] }] }
                ship: { anyOf: [{ $ref: "#/components/schemas/Ship" }, { type: string, enum: [""] }] }
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Charge" } } } } }
  /files:
    post:
      operationId: upload
      servers: [{ url: "https://files.pay.example/" }]
      requestBody:
        content:
          multipart/form-data:
            encoding: { expand: { style: deepObject, explode: true } }
            schema: { type: object, required: [file], properties: { file: { type: string, format: binary }, expand: { type: array, items: { type: string } } } }
      responses: { "200": { content: { application/json: { schema: { type: object, required: [id], properties: { id: { type: string } } } } } } }
components:
  securitySchemes: { key: { type: http, scheme: bearer } }
  schemas:
    Ship: { type: object, required: [city], properties: { city: { type: string }, by: { anyOf: [{ type: integer }, { type: string, enum: [""] }] } } }
    Charge:
      type: object
      required: [id, status]
      properties:
        id: { type: string }
        status: { type: string, enum: [paid, open] }
        ship: { $ref: "#/components/schemas/Ship" }
"##;

#[test]
fn a_payment_service_is_written_as_it_reads_its_requests() {
    let w = written(PAY, &[]);
    passes(&w.text);
    assert_eq!(
        w.others,
        [("pay_files".into(), "https://files.pay.example".into())]
    );
    assert_eq!(w.tools, ["list_charges", "charge", "upload"]);
    assert_eq!(w.keys, ["PAY_KEY"]);
    has(
        &w.text,
        &[
            // One of two: the moment itself, or from when to when.
            "/// When\n    created: Int? = none,\n",
            "created_gte: Int? as \"created[gte]\" = none,\n    created_lt: Int? as \"created[lt]\" = none,",
            "expand: List<Text>? as \"expand[]\" = none,\n",
            "moved_paid_at_gt: Int? as \"moved[paid_at][gt]\" = none,",
            "as \"moved[way]\" = none,",
            "post \"/charges\" as form[] ",
            "    note: Text? = none,\n",
            "    ship: ShipInput? = none,\n",
            "// Where the service also takes an empty text, to clear a value",
            // What it says is open, what it is told is not.
            "type ChargeStatus = \"paid\" | \"open\" | Text\n",
            "\"card\" | \"bank\"\n",
            "\"in\" | \"out\"\n",
            "api pay {\n  url: \"https://api.pay.example\"\n  key: PAY_KEY\n",
            "api pay_files {\n  url: \"https://files.pay.example\"\n  key: PAY_KEY\n",
            "post \"/files\" as form[] ",
        ],
    );
    // One address, though the request says it again: one `api`.
    let same = PAY.replace("https://files.pay.example/", "https://api.pay.example");
    let w = written(&same, &[]);
    assert!(
        w.others.is_empty() && w.text.matches("\napi ").count() == 1,
        "{}",
        w.text
    );
    let only = written(PAY, &["upload"]);
    has(
        &only.text,
        &["api pay {\n  url: \"https://files.pay.example\"\n"],
    );
    assert!(only.others.is_empty());
}

/// A word that the service has since, and a card it will not take.
#[test]
fn a_new_word_of_the_service_is_an_answer() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let keep = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut long) = (String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    long = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; long];
            r.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            let body: String = url::form_urlencoded::parse(body.as_bytes())
                .map(|(k, v)| format!("{k}={v} "))
                .collect();
            keep.lock()
                .unwrap()
                .push(format!("{} {body}", first.trim()));
            let (code, says) = match body.contains("cents=13") {
                true => (
                    402,
                    json!({"error": {"type": "card_error", "code": "card_declined", "message": "Your card was declined."}}),
                ),
                false => (200, json!({"id": "c1", "status": "awaiting_bank"})),
            };
            let says = says.to_string();
            write!(
                s,
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{says}",
                says.len()
            )
            .unwrap();
        }
    });
    let w = written(PAY, &["charge"]);
    let text = (w.text.replace("https://api.pay.example", &at)).replace("  key: PAY_KEY\n", "");
    let src = format!(
        r#"use roles {{ owner }}
{text}
main(cents: Int) -> Text {{
  got = try {{
    call charge(cents: cents, way: "card", expand: ["who", "tax"], lines: [ChargeLine {{ sku: "a" }}, ChargeLine {{ sku: "b" }}]) -> c: Charge
    yield c
  }} on fail quota {{ wait 1h  retry 1 }} on fail validation {{ skip }}
  if got == none {{ return "another card" }}
  return match got.status {{ "paid" => "thanks"  "open" => "wait"  _ => "it says {{got.status}}" }}
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    for (nth, (cents, says)) in [(12, "it says awaiting_bank"), (13, "another card")]
        .into_iter()
        .enumerate()
    {
        let j = std::env::temp_dir().join(format!("leash-pay-{}-{nth}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&j);
        let done = Engine::live(&p)
            .journal(&j.to_string_lossy())
            .run(None, &json!({ "cents": cents }), &json!({}), "owner")
            .unwrap();
        let _ = std::fs::remove_file(&j);
        assert!(
            matches!(&done.outcome, Outcome::Done(v) if v == says),
            "{cents}: {:?}",
            done.outcome
        );
    }
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[0].contains("expand[]=who expand[]=tax lines[0][sku]=a lines[1][sku]=b"),
        "{asked:?}"
    );
}

/// What the documents of many services say, and a request has to keep to.
const DESK: &str = r##"
openapi: 3.0.0
info: { title: Desk, version: "1" }
servers: [{ url: "http://desk.example/v1" }, { url: "https://desk.example/v1" }]
paths:
  /tickets:
    get:
      operationId: list
      parameters:
        - { name: X-Api-Version, in: header, required: true, schema: { type: string, enum: ["2026-01"] } }
        - { name: view, in: query, required: true, schema: { type: string, enum: [full] } }
        - { name: status, in: query, schema: { $ref: "#/components/schemas/Status" } }
        - { name: since, in: query, schema: { type: string, format: date-time } }
        - { name: day, in: query, description: "The day, as 2026-01-31", schema: { type: string, format: date } }
        - { name: limit, in: query, description: "How many", schema: { type: integer, minimum: 1, maximum: 100, default: 20 } }
        - { name: with, in: query, style: form, explode: false, schema: { type: array, items: { type: string, enum: [notes, people] } } }
      responses: { "200": { content: { application/vnd.desk.v2+json: { schema: { type: array, items: { $ref: "#/components/schemas/Ticket" } } } } } }
    post:
      operationId: open
      requestBody:
        content:
          application/json:
            schema:
              type: object
              required: [title, currency]
              properties:
                title: { type: string, minLength: 1, maxLength: 80 }
                currency: { allOf: [{ $ref: "#/components/schemas/Currency" }, { description: "What it is paid in" }] }
                people: { type: array, maxItems: 5, items: { type: string, format: uuid } }
                price: { type: number, minimum: 0, exclusiveMinimum: true }
                code: { type: string, pattern: "^[A-Z]{2}[0-9]+$" }
                free: { type: string, pattern: "^.*$" }
                far: { type: integer, minimum: -2147483648, maximum: 2147483647 }
                status: { $ref: "#/components/schemas/Status" }
                first: { $ref: "#/components/schemas/Note" }
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Ticket" } } } } }
  /tickets/{id}/close:
    post:
      operationId: close
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }, { name: why, in: query, schema: { type: string } }]
      responses: { "200": { content: { text/plain: { schema: { type: string } } } } }
  /search:
    post:
      operationId: search
      requestBody: { required: false, content: { application/json: { schema: { type: object, required: [words], properties: { words: { type: string } } } } } }
      responses: { "200": { content: { "application/json; charset=utf-8": { schema: { type: object } }, text/html: { schema: { type: string } } } } }
  /rows:
    post:
      operationId: rows
      requestBody: { content: { text/csv: { schema: { type: string } } } }
      responses: { "200": { content: { application/json: {} } } }
  /note:
    post:
      operationId: note
      requestBody: { content: { application/json: { schema: { type: string } } } }
      responses: { "200": { content: { application/json: { schema: { type: object, required: [any, all], properties: { any: { description: "Whatever it is" }, all: { type: array, items: {} } } } } } } }
  /scan:
    post:
      operationId: scan
      requestBody: { content: { application/octet-stream: { schema: { type: string, format: binary } } } }
      responses: { "204": { description: Done } }
components:
  securitySchemes: { basic: { type: http, scheme: basic }, token: { type: apiKey, in: header, name: X-Token } }
  schemas:
    Status: { type: string, enum: [open, closed] }
    Currency: { type: string, minLength: 3, maxLength: 3 }
    Kind: { type: string, enum: [remark, answer] }
    Note: { type: object, required: [kind], properties: { kind: { $ref: "#/components/schemas/Kind" }, by: { type: string } } }
    Ticket: { type: object, required: [id, status], properties: { id: { type: string }, status: { $ref: "#/components/schemas/Status" }, last: { $ref: "#/components/schemas/Kind" } } }
"##;

/// The media type of an answer, as an older document says it.
#[test]
fn an_older_document_says_which_json_it_gives() {
    let doc = r#"
swagger: "2.0"
info: { title: Air, version: "1" }
host: air.example
produces: [application/vnd.air+json]
paths:
  /lines: { get: { operationId: lines, responses: { "200": { schema: { type: object } } } } }
  /ports: { get: { operationId: ports, produces: [text/html, application/json], responses: { "200": { schema: { type: object } } } } }
"#;
    let w = written(doc, &[]);
    passes(&w.text);
    has(
        &w.text,
        &[
            "get \"/lines\" headers { \"Accept\": \"application/vnd.air+json\" } ",
            "get \"/ports\" \"",
        ],
    );
}

#[test]
fn a_request_keeps_to_what_its_document_says() {
    let w = written(DESK, &[]);
    passes(&w.text);
    has(
        &w.text,
        &[
            // The same server in private, and the way in that no request names.
            "  url: \"https://desk.example/v1\"\n  // The document names this way in, and not which requests ask for it: leave it out if none does.\n  key: DESK_KEY\n  header: \"X-Token\"\n",
            // What may be one thing only is no input.
            "    get \"/tickets?view=full\" headers { \"X-Api-Version\": \"2026-01\"  \"Accept\": \"application/vnd.desk.v2+json\" } ",
            "    /// As 2026-03-04T05:06:07Z\n    since: Text? = none,",
            "    /// The day, as 2026-01-31\n    day: Text? = none,",
            "    /// How many. Default: 20. 1 to 100\n    limit: Int? = none,",
            "    /// Several, with commas between them: notes, people\n    with: Text? = none,",
            // A body that has to hold something, though nobody says that it
            // has to be there.
            "    /// At most 80 characters\n    title: Text,",
            "    /// What it is paid in. 3 characters\n    currency: Text,",
            "    /// At most 5 of them. Each a UUID\n    people: List<Text>? = none,",
            "    /// Above 0\n    price: Number? = none,",
            "    /// Of the form `^[A-Z]{2}[0-9]+$`\n    code: Text? = none,",
            "    free: Text? = none,\n    far: Int? = none,",
            // No body, and one that may be left out.
            "    post \"/tickets/{id}/close\" body none headers { \"Accept\": \"text/plain\" } ",
            "  tool search(words: Text? = none) -> Json\n    post \"/search\" \"",
            // What is sent keeps to the words, in a record of its own too.
            "    status: StatusInput? = none,",
            "type Status = \"open\" | \"closed\" | Text\n\ntype StatusInput = \"open\" | \"closed\"\n",
            "  kind: KindInput,",
            "type Kind = \"remark\" | \"answer\" | Text\n\ntype KindInput = \"remark\" | \"answer\"\n",
            "  status: Status,\n",
            // A text under its own type, and in quotes where it is JSON.
            "post \"/rows\" body payload as \"text/csv\" ",
            "tool note(payload: Json) -> NoteAnswer\n    post \"/note\" body payload \"",
            "post \"/scan\" body payload as \"application/octet-stream\" ",
            // Of what nobody says what it is, `null` is one too.
            "tool rows(payload: Text) -> Json?\n",
            "  /// Whatever it is\n  any: Json?,\n  all: List<Json?>,\n",
            "// One that is sent too has the words alone, under a name in `Input`.\n",
        ],
    );
    assert!(!w.text.contains("why: Text? as query"), "{}", w.text);

    // The header itself among what each takes, and no word on signing in.
    let open = DESK
        .replace("components:\n  securitySchemes: { basic: { type: http, scheme: basic }, token: { type: apiKey, in: header, name: X-Token } }", "components:")
        .replace("{ name: X-Api-Version, in: header, required: true, schema: { type: string, enum: [\"2026-01\"] } }", "{ name: Authorization, in: header, required: true, schema: { type: string } }");
    let w = written(&open, &["list"]);
    passes(&w.text);
    has(
        &w.text,
        &["  // DESK_KEY holds the whole header: `Bearer …`.\n  key: DESK_KEY\n  header: \"Authorization\"\n"],
    );
    let none = open.replace("name: Authorization", "name: X-Trace");
    assert!(!written(&none, &["list"]).text.contains("key:"));

    // Requests that are signed one by one, told apart by what follows a `#`.
    let signed = r##"
openapi: 3.0.0
info: { title: Fleet, version: "1" }
servers: [{ url: "http://fleet.{region}.amazonaws.com", variables: { region: { default: eu-west-1 } } }, { url: "https://fleet.{region}.amazonaws.com", variables: { region: { default: eu-west-1 } } }]
security: [{ hmac: [] }]
paths:
  /#X-Amz-Target=Fleet.Stop:
    post:
      operationId: Stop
      parameters:
        - { name: X-Amz-Target, in: header, required: true, schema: { type: string, enum: [Fleet.Stop] } }
        - { name: X-Amz-Signature, in: header, schema: { type: string } }
        - { name: X-Amz-Date, in: header, schema: { type: string } }
      requestBody: { required: true, content: { application/json: { schema: { type: object, required: [Id], properties: { Id: { type: string } } } } } }
      responses: { "200": { content: { application/json: { schema: { type: object } } } } }
components:
  securitySchemes: { hmac: { type: apiKey, name: Authorization, in: header, x-amazon-apigateway-authtype: awsSigv4 } }
"##;
    let w = written(signed, &[]);
    passes(&w.text);
    assert_eq!(w.keys, ["FLEET_ID", "FLEET_SECRET"]);
    has(
        &w.text,
        &[
            "  url: \"https://fleet.eu-west-1.amazonaws.com\"\n  aws { id: FLEET_ID  secret: FLEET_SECRET }\n",
            "  tool stop(Id: Text) -> Json\n    post \"/\" headers { \"X-Amz-Target\": \"Fleet.Stop\" } ",
        ],
    );
}

/// What has a name in the document and no type: any JSON where it is sent,
/// and any JSON or `null` in an answer, whichever of the two is met first.
#[test]
fn a_named_value_of_no_type_may_be_null_in_an_answer() {
    let doc = r##"
openapi: 3.0.0
info: { title: Bench, version: "1" }
servers: [{ url: "https://bench.example" }]
paths:
  /marks:
    get:
      operationId: marks
      responses: { "200": { content: { application/json: { schema: { type: object, additionalProperties: { $ref: "#/components/schemas/Any" } } } } } }
    post:
      operationId: mark
      requestBody: { required: true, content: { application/json: { schema: { $ref: "#/components/schemas/Mark" } } } }
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Any" } } } } }
  /sheets:
    post:
      operationId: sheet
      requestBody: { required: true, content: { application/json: { schema: { type: object, required: [first, only], properties: { first: { $ref: "#/components/schemas/Mark" }, only: { $ref: "#/components/schemas/Only" } } } } } }
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Mark" } } } } }
components:
  schemas:
    Any: { description: "Text, number, list or nothing" }
    Mark: { type: object, required: [value, either], properties: { value: { $ref: "#/components/schemas/Any" }, either: { oneOf: [{ type: string }, { type: integer }] } } }
    Only: { type: object, required: [value], properties: { value: { $ref: "#/components/schemas/Any" } } }
"##;
    let turned = {
        // The answers first.
        let (a, rest) = doc.split_once("  /marks:\n").unwrap();
        let (marks, rest) = rest.split_once("  /sheets:\n").unwrap();
        let (sheets, rest) = rest.split_once("components:\n").unwrap();
        format!("{a}  /sheets:\n{sheets}  /marks:\n{marks}components:\n{rest}")
    };
    for doc in [doc, &turned] {
        let w = written(doc, &[]);
        passes(&w.text);
        has(
            &w.text,
            &[
                "  tool marks() -> Map<Text, Json?>\n",
                "    value: Json,\n    /// Of the shape `string | integer`\n    either: Json,\n  ) -> Json?\n",
                "type Mark {\n  /// Text, number, list or nothing\n  value: Json?,\n  /// Of the shape `string | integer`\n  either: Json,\n}\n",
                "type Only {\n  /// Text, number, list or nothing\n  value: Json,\n}\n",
            ],
        );
    }
}

/// What the document says of a value whose type is any JSON stands beside it;
/// "or nothing", a rule between fields and a format alone are read as what
/// they mean.
#[test]
fn what_is_no_type_says_its_shape() {
    let doc = r##"
openapi: 3.0.0
info: { title: Desk, version: "1" }
servers: [{ url: "https://desk.example" }]
paths:
  /at/{lat}/{deep}:
    get:
      operationId: spot
      parameters:
        - { name: lat, in: path, required: true, schema: { type: number } }
        - { name: deep, in: path, required: true, schema: { type: boolean } }
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Spot" } } } } }
  /checks/{branch}:
    put:
      operationId: setChecks
      parameters: [{ name: branch, in: path, required: true, schema: { type: string } }]
      requestBody:
        required: true
        content:
          application/json:
            schema:
              oneOf:
                - { type: object, required: [contexts], properties: { strict: { type: boolean }, contexts: { type: array, items: { type: string } } } }
                - { type: array, items: { type: string } }
      responses: { "204": { description: Done } }
  /tickets:
    post:
      operationId: open
      requestBody:
        required: true
        content:
          application/json:
            schema:
              type: object
              properties: { title: { type: string }, body: { type: string }, due: { format: date }, size: { format: int32 }, rows: { type: array, items: { oneOf: [{ type: object, required: [a], properties: { a: { type: string } } }, { type: integer }] } } }
              anyOf: [{ required: [title] }, { required: [body] }]
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Spot" } } } } }
components:
  schemas:
    Spot:
      type: object
      required: [id, "@odata.type"]
      properties:
        id: { type: string }
        "@odata.type": { type: string }
        owner: { anyOf: [{ $ref: "#/components/schemas/Person" }, { type: object, nullable: true }] }
        height: { oneOf: [{ type: number, format: double, nullable: true }, { type: string, nullable: true }, { enum: ["-INF", INF, NaN] }] }
    Person: { type: object, required: [name], properties: { name: { type: string } } }
"##;
    let w = written(doc, &[]);
    passes(&w.text);
    has(
        &w.text,
        &[
            "  tool spot(lat: Number, deep: Bool) -> Spot\n    get \"/at/{lat}/{deep}\"",
            "    /// Of the shape `{ contexts: string[], strict?: boolean } | string[]`\n    payload: Json,\n",
            "  tool open(\n    title: Text? = none,\n    body: Text? = none,\n    /// As 2026-03-04\n    due: Text? = none,\n    size: Int? = none,\n    /// Of the shape `({ a: string } | integer)[]`\n    rows: List<Json>? = none,\n  ) -> Spot\n",
            "type Spot {\n  id: Text,\n  \"@odata.type\": Text?,\n  owner: Person?,\n  /// Of the shape `number | string | \"-INF\" | \"INF\" | \"NaN\"`\n  height: Json?,\n}\n",
        ],
    );
}

/// One request that reaches hundreds of records, each in another, keeps those
/// near it; and with the document's others asked for as well, more.
#[test]
fn what_stands_very_deep_is_left_as_json() {
    let mut doc = String::from(
        "openapi: 3.0.0\ninfo: { title: Deep, version: \"1\" }\nservers: [{ url: \"https://deep.example\" }]\npaths:\n  /top:\n    get:\n      operationId: top\n      responses: { \"200\": { content: { application/json: { schema: { $ref: \"#/components/schemas/L\" } } } } }\ncomponents:\n  schemas:\n",
    );
    // Six of each, four deep: 1 + 6 + 36 + 216 records.
    let mut level = vec!["L".to_string()];
    for deep in 0..4 {
        let mut next = vec![];
        for n in &level {
            let of = |i: &str| format!("{n}{i}");
            let fields = ["a", "b", "c", "d", "e", "f"].map(|i| {
                next.push(of(i));
                match deep {
                    3 => format!("{i}: {{ type: string }}"),
                    _ => format!("{i}: {{ $ref: \"#/components/schemas/{}\" }}", of(i)),
                }
            });
            let kind = "kind: { type: string, enum: [near, far] }";
            doc.push_str(&format!(
                "    {n}: {{ type: object, required: [kind], properties: {{ {kind}, {} }} }}\n",
                fields.join(", ")
            ));
        }
        level = next;
    }
    let w = written(&doc, &[]);
    passes(&w.text);
    let records = w.text.matches("\ntype ").count();
    assert!((43..=46).contains(&records), "{records}: {}", w.text);
    has(
        &w.text,
        &[
            "// What stands inside more than 2 others is `Json`: the document has 216 more types for\n// that. Give one a type where the program reads it.\n",
            "\ntype Lab {\n",
            "  a: Json?,\n",
        ],
    );
    assert!(!w.text.contains("Laba"), "{}", w.text);
}

/// A shape that stands in itself ends somewhere, whichever way it does so;
/// and a document that is wrong in a small thing gives tools that compile.
#[test]
fn what_contains_itself_is_imported() {
    let doc = r##"
openapi: 3.0.0
info: { title: Odd, version: "1" }
servers: [{ url: "https://odd.example" }]
paths:
  /trees/{id}:
    get:
      operationId: tree
      parameters:
        - { name: id, in: path, required: true, schema: { type: string } }
        - { name: id, in: query, schema: { type: string } }
        - { name: gone, in: path, required: true, schema: { type: string } }
        - { name: " ", in: query, schema: { type: string } }
        - { name: near, in: query, style: deepObject, explode: true, schema: { $ref: "#/components/schemas/Near" } }
        - { name: when, in: query, schema: { type: string } }
        - { name: more, in: query, schema: { type: object, properties: { when: { type: string }, size: { type: integer } } } }
      responses: { "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Answer" } } } } }
  /search?query={query}&q={word}&{odd}:
    get:
      operationId: search
      parameters: [{ name: query, in: query, required: true, schema: { type: string } }, { name: word, in: query, required: true, schema: { type: string } }]
      responses: { "200": { content: { text/plain: { schema: { type: string } } } } }
  /values:
    post:
      operationId: keep
      requestBody:
        required: true
        content: { application/json: { schema: { type: object, required: [value], properties: { value: { $ref: "#/components/schemas/Value" }, "": { type: string }, page: { type: object, properties: { scan: { type: string, format: binary } } } } } } }
      responses: { "204": { description: Done } }
components:
  schemas:
    Answer:
      type: object
      required: [tree, twig]
      properties: { tree: { $ref: "#/components/schemas/Tree" }, twig: { $ref: "#/components/schemas/Twig" }, node: { $ref: "#/components/schemas/Node" } }
    Tree: { type: array, items: { $ref: "#/components/schemas/Tree" } }
    Twig:
      type: object
      properties:
        leaf: { allOf: [{ $ref: "#/components/schemas/Twig" }, { type: object, properties: { size: { type: integer } } }] }
    Node: { type: object, required: [name], properties: { name: { type: string }, under: { type: array, items: { $ref: "#/components/schemas/Node" } } } }
    Near: { type: object, properties: { lat: { type: number }, near: { $ref: "#/components/schemas/Near" } } }
    Value:
      oneOf:
        - { type: string }
        - { type: number }
        - { type: array, items: { $ref: "#/components/schemas/Value" } }
        - { type: object, additionalProperties: { $ref: "#/components/schemas/Value" } }
"##;
    let w = written(doc, &[]);
    passes(&w.text);
    has(
        &w.text,
        &[
            "    /// Of the shape `string | number | any[] | { [name]: any }`\n    value: Json,\n",
            "  scan: Text?,\n",
            "  tree: List<Json?>,\n",
            "  under: List<Node>?,\n",
            "get \"/trees/{id}\"",
            "  tool search(word: Text, odd: Text, query: Text) -> Text\n",
            "get \"/search?q={word}&{odd}\"",
            "near_lat: Number? as \"near[lat]\" = none,\n",
        ],
    );
    for gone in ["gone", "as \"\"", "as \" \""] {
        assert!(!w.text.contains(gone), "{gone}: {}", w.text);
    }
    assert_eq!(w.text.matches("  when: ").count(), 1, "{}", w.text);
}

/// What goes over the wire: one `Accept`, the tool's own where it has one; a
/// `POST` without a body says that it has none.
#[test]
fn a_request_without_a_body_says_so() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let keep = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut head, mut long) = (String::new(), 0);
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(n) = low.strip_prefix("content-length:") {
                    long = n.trim().parse().unwrap();
                }
                let wanted = ["accept:", "content-", "post ", "get "];
                if wanted.iter().any(|w| low.starts_with(w)) {
                    head.push_str(low.trim());
                    head.push('\n');
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; long];
            r.read_exact(&mut body).unwrap();
            head.push_str(&String::from_utf8(body).unwrap());
            // A page, for who takes one.
            let (code, says) = match head.contains("/page") && !head.contains("*/*") {
                true => (406, "{}"),
                false => (200, "\"fine\""),
            };
            keep.lock().unwrap().push(head);
            write!(
                s,
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{says}",
                says.len()
            )
            .unwrap();
        }
    });
    let src = format!(
        r#"use roles {{ owner }}
policy {{ egress allow ["127.0.0.1"] }}
api desk {{
  url: "{at}"
  tool close(id: Text, why: Text? = none) -> Text once post "/{{id}}/close" body none headers {{ "Accept": "text/plain" }} "Closes one."
  tool mark(id: Text) -> Text once post "/{{id}}/mark" "Marks one."
  tool page() -> Text get "/page" "A page."
}}
main() -> Text {{
  call close(id: "a", why: "it is done")
  call mark(id: "a")
  call page() -> p: Text
  return p
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let j = std::env::temp_dir().join(format!("leash-bare-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&j);
    let done = Engine::live(&p)
        .journal(&j.to_string_lossy())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    let _ = std::fs::remove_file(&j);
    assert!(
        matches!(&done.outcome, Outcome::Done(v) if v == "fine"),
        "{:?}",
        done.outcome
    );
    let xml = "accept: application/xml, text/xml;q=0.9, application/json;q=0.8, */*;q=0.5";
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "post /a/close?why=it%20is%20done http/1.1\naccept: text/plain\ncontent-length: 0\n".to_string(),
            "post /a/mark http/1.1\naccept: application/json\ncontent-type: application/json\ncontent-length: 2\n{}".to_string(),
            "get /page http/1.1\naccept: application/json\n".to_string(),
            format!("get /page http/1.1\n{xml}\n"),
        ]
    );
    let refused = |of: &str, by: &str, why: &str| {
        let e = Program::parse(&src.replace(of, by))
            .err()
            .unwrap_or_default();
        assert!(e.join("\n").contains(why), "{by}: {e:?}");
    };
    refused("body none", "body none as json", "leave one of the two out");
    refused(
        "get \"/page\"",
        "get \"/page\" body none",
        "leave `body none` out",
    );
}
