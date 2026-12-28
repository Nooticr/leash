//! A service that speaks gRPC, by its `.proto`: what the checker holds a tool
//! to, what `leash tools add --from proto` writes, and calls to a small
//! server of this test, whose answers are made by the same file.

use leash::{proto, Program};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ORDERS: &str = r#"syntax = "proto3";
package shop.v1;

import "google/protobuf/empty.proto";
import "google/protobuf/duration.proto";
import "google/protobuf/struct.proto";
import "google/protobuf/timestamp.proto";
import "google/protobuf/wrappers.proto";
import "shop/v1/common.proto";

// What a shop knows of its orders.
service Orders {
  // One order by its id.
  rpc GetOrder(GetOrderRequest) returns (Order) {
    option idempotency_level = NO_SIDE_EFFECTS;
  }
  // Places an order.
  rpc PlaceOrder(PlaceOrderRequest) returns (Order);
  // Every order of a customer.
  rpc ListOrders(GetOrderRequest) returns (stream Order) {
    option idempotency_level = NO_SIDE_EFFECTS;
  }
  // The sum of what a scale read.
  rpc Weigh(stream Reading) returns (Reading);
  rpc Reset(google.protobuf.Empty) returns (google.protobuf.Empty);
}

message GetOrderRequest { string id = 1; }
message PlaceOrderRequest {
  string customer = 1;
  repeated Order.Line lines = 2;
  optional string note = 3;
  map<string, string> tags = 4;
  Address ship_to = 5;
  bytes seal = 6;
}
message Order {
  message Line { string sku = 1; int32 count = 2; int64 price_cents = 3; }
  string id = 1;
  string customer = 2;
  State state = 3;
  repeated Line lines = 4;
  optional string note = 5;
  map<string, string> tags = 6;
  Address ship_to = 7;
  google.protobuf.Timestamp placed_at = 8;
  google.protobuf.Duration took = 9;
  google.protobuf.Int64Value discount_cents = 10;
  google.protobuf.Struct extra = 11;
  // The shop's stamp.
  bytes seal = 12;
  double weight = 13;
  float share = 14;
  uint64 serial = 15;
}
message Reading { double kg = 1; }
"#;

const COMMON: &str = r#"syntax = "proto3";
package shop.v1;
// Where something is sent.
message Address { string street = 1; string city = 2; }
enum State { STATE_UNSPECIFIED = 0; STATE_OPEN = 1; STATE_PAID = 2; }
"#;

const TYPES: &str = r#"
use roles { owner }
type Address { street: Text  city: Text }
type State = "STATE_UNSPECIFIED" | "STATE_OPEN" | "STATE_PAID"
type Line { sku: Text  count: Int  price_cents: Int }
type Order {
  id: Text  customer: Text  state: State  lines: List<Line>  note: Text?
  tags: Map<Text, Text>  ship_to: Address?  placed_at: Text?  took: Text?
  discount_cents: Int?  extra: Json?  seal: Text  weight: Number  share: Number  serial: Int
}
type Reading { kg: Number }
"#;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    /// The `.proto` files, and a program beside them.
    fn new(name: &str, program: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("leash-grpc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("protos/shop/v1")).unwrap();
        let f = Folder(dir);
        f.put("protos/shop/v1/orders.proto", ORDERS);
        f.put("protos/shop/v1/common.proto", COMMON);
        f.put("main.leash", program);
        f
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self) -> proto::Read {
        proto::read("protos/shop/v1/orders.proto", &self.0, &self.0).unwrap()
    }

    fn load(&self) -> Result<Program, Vec<String>> {
        Program::load(self.0.to_str().unwrap())
    }

    fn refused(&self) -> String {
        let all = self.load().err().expect("it was taken");
        all.join("\n")
    }

    fn leash(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&self.0).args(args);
        for k in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "http_proxy",
            "https_proxy",
            "ALL_PROXY",
        ] {
            c.env_remove(k);
        }
        c.envs(env.iter().copied())
            .stdin(std::process::Stdio::null());
        c.output().unwrap()
    }

    /// Plays the program; what it said, and what went wrong.
    fn run(&self, at: &str) -> (String, String) {
        let o = self.leash(
            &["run", "main.leash", "--runs", "runs"],
            &[("SHOP_URL", at), ("SHOP_KEY", "s3cret-key")],
        );
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (text(&o.stdout), text(&o.stderr))
    }
}

/// A program with one tool of the shop.
fn one(tool: &str) -> String {
    format!("{TYPES}\napi shop {{\n  url: \"https://shop.example.com\"\n  proto: \"protos/shop/v1/orders.proto\"\n  {tool}\n}}\nmain {{\n  say \"x\"\n}}\n")
}

// ---- what the checker holds a tool to ----

#[test]
fn a_tool_is_held_to_the_call_it_names() {
    let f = Folder::new("held", &one(""));
    let good = r#"tool order(id: Text) -> Order? reads rpc "shop.v1.Orders/GetOrder" "One order.""#;
    f.put("main.leash", &one(good));
    f.load().unwrap();
    for (tool, why) in [
        (
            r#"tool order(id: Int) -> Order rpc "shop.v1.Orders/GetOrder" "x""#,
            "tool `order`: `id`: is `Text`, not `Int`",
        ),
        (
            r#"tool order(ident: Text) -> Order rpc "shop.v1.Orders/GetOrder" "x""#,
            "`shop.v1.GetOrderRequest` has no field `ident`",
        ),
        (
            r#"tool order(id: Text) -> Reading rpc "shop.v1.Orders/GetOrder" "x""#,
            "what it answers: `shop.v1.Order` has no field `kg`",
        ),
        (
            r#"tool order(id: Text) -> Order rpc "shop.v1.Orders/GetOrdr" "x""#,
            "it has no such call (did you mean `shop.v1.Orders/GetOrder`?)",
        ),
        (
            r#"tool order(id: Text) -> Order rpc "GetOrder" "x""#,
            "the call is \"shop.v1.Orders/GetOrder\", with its package and its service",
        ),
        (
            r#"tool order(id: Text) -> Order get "/orders/{id}" "x""#,
            "each of its tools is a call, `rpc \"shop.v1.Orders/GetOrder\"`, not `get`",
        ),
        (
            r#"tool orders(id: Text) -> Order rpc "shop.v1.Orders/ListOrders" "x""#,
            "the call answers several `shop.v1.Order`, one after another: `-> List<...>`",
        ),
        (
            r#"tool weigh(kg: Number) -> Reading rpc "shop.v1.Orders/Weigh" "x""#,
            "the call is given several `shop.v1.Reading`, one after another: `body NAME`",
        ),
        (
            r#"tool place(customer: Text, lines: List<Text>) -> Order rpc "shop.v1.Orders/PlaceOrder" "x""#,
            "`lines`: each of the list is a `shop.v1.Order.Line`",
        ),
    ] {
        f.put("main.leash", &one(tool));
        let said = f.refused();
        assert!(said.contains(why), "{tool}\n{said}");
    }
}

#[test]
fn a_duration_of_a_message_is_one_of_the_language() {
    let f = Folder::new("spans", &one(""));
    let tool = r#"tool order(id: Text) -> Order? reads rpc "shop.v1.Orders/GetOrder" "One order.""#;
    f.put(
        "main.leash",
        &one(tool).replace("took: Text?", "took: Duration?"),
    );
    f.load().unwrap();
    // Sent in seconds, however it is written, and read back as one.
    let call = f.read().method("shop.v1.Orders/GetOrder").unwrap();
    for (written, sent) in [("1m30s", "90s"), ("PT0.5S", "0.500s"), ("1.5s", "1.500s")] {
        let bytes = proto::encoded(&call.output(), &json!({"took": written})).unwrap();
        let back = proto::decoded(&call.output(), &bytes).unwrap();
        assert_eq!(back["took"], sent, "{written}");
    }
    let odd = proto::encoded(&call.output(), &json!({"took": "soon"}));
    assert!(odd.unwrap_err().contains("shop.v1.Order"));
}

/// A service whose `.proto` is newer has a state that this one has no name
/// for: it is a text as the others are, and goes back as it came.
#[test]
fn a_word_the_file_has_no_name_for_is_its_number() {
    let program = one(r#"tool order(id: Text) -> Order rpc "shop.v1.Orders/GetOrder" "x""#);
    let f = Folder::new("newer", &program);
    let order = f.read().method("shop.v1.Orders/GetOrder").unwrap().output();
    // `state`, by its number in the message, said to be 7.
    let state = order.get_field_by_name("state").unwrap().number();
    let bytes = [(state << 3) as u8, 7];
    let got = proto::decoded(&order, &bytes).unwrap();
    assert_eq!(got["state"], "7");
    let back = proto::encoded(&order, &json!({"state": "7"})).unwrap();
    assert_eq!(back, bytes);
    let paid = proto::encoded(&order, &json!({"state": "STATE_PAID"})).unwrap();
    assert_eq!(paid, [(state << 3) as u8, 2]);
    // Its words are held to the file, whether or not others may come.
    let open = program.replace("\"STATE_PAID\"", "\"STATE_PAID\" | Text");
    f.put("main.leash", &open);
    f.load().unwrap();
    f.put("main.leash", &open.replace("STATE_PAID\"", "PAID\""));
    let said = f.refused();
    assert!(
        said.contains("\"PAID\" is no word of `shop.v1.State`"),
        "{said}"
    );
}

#[test]
fn a_word_that_is_none_of_the_enum_is_refused() {
    let program = one(r#"tool order(id: Text) -> Order rpc "shop.v1.Orders/GetOrder" "x""#);
    let f = Folder::new("words", &program.replace("STATE_PAID\"", "PAID\""));
    let said = f.refused();
    assert!(
        said.contains("\"PAID\" is no word of `shop.v1.State`"),
        "{said}"
    );
}

#[test]
fn the_file_is_the_programs_own_and_whole() {
    let f = Folder::new("whole", &one(""));
    let named = |p: &str| one("").replace("protos/shop/v1/orders.proto", p);
    f.put("main.leash", &named("../orders.proto"));
    let out = std::env::temp_dir().join("orders.proto");
    let _ = std::fs::write(&out, COMMON);
    let said = f.refused();
    assert!(
        said.contains("is outside the program's directory"),
        "{said}"
    );

    f.put("main.leash", &named("https://shop.example/orders.proto"));
    let said = f.refused();
    assert!(
        said.contains("orders.proto is not fetched: `leash fetch` reads it"),
        "{said}"
    );

    f.put("main.leash", &one(""));
    std::fs::remove_file(f.0.join("protos/shop/v1/common.proto")).unwrap();
    let said = f.refused();
    assert!(
        said.contains("it imports \"shop/v1/common.proto\", which is not in the program's folder"),
        "{said}"
    );

    f.put(
        "protos/shop/v1/common.proto",
        "syntax = \"proto3\";\nmessage A { strin x = 1; }\n",
    );
    let said = f.refused();
    assert!(said.contains("shop/v1/common.proto:2:"), "{said}");
}

/// Of a file somebody else wrote, none ends the compiler.
#[test]
fn a_deeply_nested_file_is_an_error_and_no_crash() {
    let f = Folder::new("deep", &one(""));
    let n = 20_000;
    let many: String = (0..n).map(|i| format!("message M{i} {{ ")).collect();
    let deep = format!("syntax = \"proto3\";\n{many}{}\n", "}".repeat(n));
    f.put("protos/shop/v1/common.proto", &deep);
    let said = f.refused();
    assert!(said.contains("recursion limit"), "{said}");

    let opt = format!(
        "syntax = \"proto3\";\nmessage A {{ int32 x = 1 [json_name = {}1{}]; }}\n",
        "{a:".repeat(n),
        "}".repeat(n)
    );
    f.put("protos/shop/v1/common.proto", &opt);
    let said = f.refused();
    assert!(said.len() < 2_000, "{} characters", said.len());
}

#[test]
fn a_service_is_no_other_thing_that_a_program_may_call_it() {
    for (program, why) in [
        ("grpc shop { url: SHOP_URL }", "`grpc` is written `api`"),
        (
            "service shop { url: SHOP_URL }",
            "`service` is written `api`",
        ),
        (
            "tools shop { url: SHOP_URL  proto: \"o.proto\" }",
            "a service that speaks gRPC is an `api`, not a set of `tools`",
        ),
        (
            "api shop { url: \"grpc://localhost:50051\" }",
            "One that speaks gRPC is too: its `proto: \"orders.proto\"` says that it does",
        ),
        (
            "api shop { url: SHOP_URL  tool a() rpc \"x.Y/Z\" \"Z\" }",
            "api `shop` names that file, `proto: \"orders.proto\"`",
        ),
        (
            "api shop { url: SHOP_URL  tool a() grpc \"x.Y/Z\" \"Z\" }",
            "a call of a gRPC service is written `rpc \"shop.v1.Orders/GetOrder\"`",
        ),
    ] {
        let all = Program::parse(&format!("{program}\nmain {{ say \"x\" }}\n"));
        let said = all.err().expect(program).join("\n");
        assert!(said.contains(why), "{program}\n{said}");
    }
}

#[test]
fn what_the_file_says_is_part_of_the_plan() {
    let tool = r#"tool order(id: Text) -> Order rpc "shop.v1.Orders/GetOrder" "x""#;
    let program = one(tool).replace("say \"x\"", "call order(id: \"1\") -> o: Order\n  say o.id");
    let f = Folder::new("plan", &program);
    let was = f.load().unwrap().plan;
    assert_eq!(was, f.load().unwrap().plan);
    f.put(
        "protos/shop/v1/common.proto",
        &COMMON.replace("STATE_PAID = 2", "STATE_PAID = 3"),
    );
    assert_ne!(was, f.load().unwrap().plan);
}

/// A run goes on with the program it was begun with: its files are kept.
#[test]
fn the_file_and_what_it_imports_are_kept_with_a_version() {
    let tool = r#"tool order(id: Text) -> Order rpc "shop.v1.Orders/GetOrder" "x""#;
    let f = Folder::new("kept", &one(tool));
    let journal = f.0.join("runs/a.jsonl");
    let journal = journal.to_str().unwrap();
    let p = f.load().unwrap();
    leash::versions::keep(&p, journal).unwrap();
    f.put(
        "protos/shop/v1/common.proto",
        &COMMON.replace("STATE_PAID = 2", "STATE_PAID = 3"),
    );
    let now = f.load().unwrap();
    assert_ne!(now.plan, p.plan);
    let store = leash::versions::store_of(journal);
    let was = leash::versions::load(&store, &p.plan, &now).unwrap();
    assert_eq!(was.plan, p.plan);
}

/// A call changes something unless its tool says `reads`.
#[test]
fn a_call_acts_unless_its_tool_reads() {
    let agent =
        "agent clerk { provider: anthropic  model: \"claude-haiku-5-5\"  tools: [order] }\n";
    let ask = r#"tool order(id: Text) -> Order rpc "shop.v1.Orders/GetOrder" "One order.""#;
    let f = Folder::new("acts", &one(ask));
    let doc = |tool: &str| {
        f.put("main.leash", &format!("{}\n{agent}", one(tool)));
        let o = f.leash(&["doc", "main.leash", "--out", "doc"], &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        std::fs::read_to_string(f.0.join("doc/program.md")).unwrap()
    };
    let said = doc(ask);
    assert!(
        said.contains("a gRPC service, as `protos/shop/v1/orders.proto` says"),
        "{said}"
    );
    assert!(said.contains("rpc shop.v1.Orders/GetOrder"), "{said}");
    assert!(said.contains("acts"), "{said}");
    let said = doc(&ask.replace("rpc", "reads rpc"));
    assert!(said.contains("reads"), "{said}");
}

// ---- written from the file ----

#[test]
fn an_api_is_written_from_the_file_and_checks() {
    let f = Folder::new("written", "use roles { owner }\nmain {\n  say \"x\"\n}\n");
    let o = f.leash(
        &[
            "tools",
            "add",
            ".",
            "protos/shop/v1/orders.proto",
            "--as",
            "shop",
        ],
        &[],
    );
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{said}");
    let text = std::fs::read_to_string(f.0.join("shop.leash")).unwrap();
    for line in [
        "  url: SHOP_URL\n  proto: \"protos/shop/v1/orders.proto\"\n",
        "  tool get_order(id: Text) -> Order\n    reads rpc \"shop.v1.Orders/GetOrder\" \"One order by its id.\"\n",
        "    customer: Text,\n    /// In base64.\n    seal: Text,\n    lines: List<OrderLine>? = none,\n    note: Text? = none,\n    tags: Map<Text, Text>? = none,\n    /// Where something is sent.\n    ship_to: Address? = none,\n  ) -> Order\n    rpc \"shop.v1.Orders/PlaceOrder\" \"Places an order.\"\n",
        "  tool list_orders(id: Text) -> List<Order>\n    reads rpc \"shop.v1.Orders/ListOrders\"",
        "  tool weigh(payload: List<Reading>) -> Reading\n    rpc \"shop.v1.Orders/Weigh\" body payload \"The sum of what a scale read.\"\n",
        "  tool reset()\n    rpc \"shop.v1.Orders/Reset\" \"Reset.\"\n",
        "  /// The shop's stamp. In base64.\n  seal: Text,\n",
        "  discount_cents: Int?,\n  extra: Json?,\n",
        "type State = \"STATE_UNSPECIFIED\" | \"STATE_OPEN\" | \"STATE_PAID\" | Text\n",
        "/// Where something is sent.\ntype Address {\n",
        "type OrderLine {\n  sku: Text,\n  count: Int,\n  price_cents: Int,\n}\n",
    ] {
        assert!(text.contains(line), "{line}\n--- is not in ---\n{text}");
    }
    f.load().unwrap();

    // One that is not in the program's folder cannot be read each time.
    let out = std::env::temp_dir().join(format!("leash-grpc-{}-out.proto", std::process::id()));
    std::fs::write(&out, COMMON).unwrap();
    let o = f.leash(&["tools", "add", ".", out.to_str().unwrap()], &[]);
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    let _ = std::fs::remove_file(&out);
    assert!(said.contains("is not in the program's folder"), "{said}");
    let o = f.leash(&["tools", "add", ".", "protos/shop/v1/common.proto"], &[]);
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(said.contains("it has no `service`"), "{said}");
}

#[test]
fn a_type_is_read_from_a_message() {
    let program = |at: &str| {
        format!(
            "use roles {{ owner }}\ntype Order from \"protos/shop/v1/orders.proto#{at}\"\nmain {{\n  let o: Order = Order {{ id: \"1\", customer: \"Ana\", state: \"STATE_OPEN\", lines: [], tags: {{}}, seal: \"\", weight: 1.5, share: 0, serial: 3 }}\n  say \"{{o.state}} {{o.note ?? \\\"-\\\"}}\"\n}}\n"
        )
    };
    let f = Folder::new("types", &program("shop.v1.Order"));
    f.load().unwrap_or_else(|e| panic!("{e:?}"));
    f.put("main.leash", &program("Order"));
    f.load().unwrap_or_else(|e| panic!("{e:?}"));
    f.put("main.leash", &program("Ordr"));
    let said = f.refused();
    assert!(
        said.contains("it has no message `Ordr` (did you mean"),
        "{said}"
    );
    f.put("main.leash", &program("").replace("proto#", "proto"));
    let said = f.refused();
    assert!(
        said.contains("it has several messages: say which after a `#`"),
        "{said}"
    );
}

// ---- calls ----

/// What the server was asked.
#[derive(Clone, Debug, Default)]
struct Asked {
    path: String,
    said: HashMap<String, String>,
    messages: Vec<Value>,
    /// The other side gave it up before it was answered.
    left: bool,
}

struct Shop {
    url: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

fn framed(b: &[u8]) -> bytes::Bytes {
    let mut out = vec![0];
    out.extend((b.len() as u32).to_be_bytes());
    out.extend(b);
    out.into()
}

/// A field of a message that is bytes, or a message.
fn part(n: u8, b: &[u8]) -> Vec<u8> {
    let mut out = vec![n << 3 | 2, b.len() as u8];
    out.extend(b);
    out
}

fn any(url: &str, v: &[u8]) -> Vec<u8> {
    let of = [
        part(1, format!("type.googleapis.com/{url}").as_bytes()),
        part(2, v),
    ]
    .concat();
    part(3, &of)
}

/// How an order's id asks to be answered: `code`, `message`, and a
/// `google.rpc.Status` beside.
fn refusal(id: &str, times: usize) -> Option<(u32, &'static str, Vec<u8>)> {
    let soon = any("google.rpc.RetryInfo", &part(1, &[0x10, 1]));
    Some(match id {
        "nope" => (5, "no such order", vec![]),
        "gone" => (
            9,
            "none%20left",
            any("google.rpc.ErrorInfo", &part(1, b"OUT_OF_STOCK")),
        ),
        "signed out" => (16, "who are you?", vec![]),
        "busy" if times < 3 => (14, "in a moment", soon),
        "broke" => (13, "a bug", vec![]),
        _ => return None,
    })
}

impl Shop {
    fn new(read: proto::Read) -> Shop {
        let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", on.local_addr().unwrap());
        on.set_nonblocking(true).unwrap();
        let asked: Arc<Mutex<Vec<Asked>>> = Arc::default();
        let seen = asked.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let local = tokio::task::LocalSet::new();
            local.block_on(&rt, async move {
                let on = tokio::net::TcpListener::from_std(on).unwrap();
                let read = Arc::new(read);
                while let Ok((s, _)) = on.accept().await {
                    let (read, seen) = (read.clone(), seen.clone());
                    tokio::task::spawn_local(async move {
                        let Ok(mut c) = h2::server::handshake(s).await else {
                            return;
                        };
                        while let Some(Ok((r, back))) = c.accept().await {
                            tokio::task::spawn_local(serve(read.clone(), seen.clone(), r, back));
                        }
                    });
                }
            });
        });
        Shop { url, asked }
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

async fn serve(
    read: Arc<proto::Read>,
    seen: Arc<Mutex<Vec<Asked>>>,
    r: http::Request<h2::RecvStream>,
    mut back: h2::server::SendResponse<bytes::Bytes>,
) {
    let path = r.uri().path().trim_start_matches('/').to_string();
    let m = read.method(&path).unwrap();
    let said: HashMap<String, String> = (r.headers().iter())
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let mut body = r.into_body();
    let mut all = vec![];
    while let Some(Ok(b)) = body.data().await {
        let _ = body.flow_control().release_capacity(b.len());
        all.extend(b);
    }
    let mut messages = vec![];
    let mut rest = &all[..];
    while rest.len() >= 5 {
        let n = u32::from_be_bytes(rest[1..5].try_into().unwrap()) as usize;
        messages.push(proto::decoded(&m.input(), &rest[5..5 + n]).unwrap());
        rest = &rest[5 + n..];
    }
    let first = messages.first().cloned().unwrap_or_default();
    let nth = {
        let mut seen = seen.lock().unwrap();
        seen.push(Asked {
            path: path.clone(),
            said,
            messages: messages.clone(),
            left: false,
        });
        seen.len() - 1
    };
    let head = || {
        let r = http::Response::builder().header("content-type", "application/grpc+proto");
        r.header("grpc-accept-encoding", "gzip")
    };
    let id = first["id"].as_str().unwrap_or("").to_string();
    let times = {
        let seen = seen.lock().unwrap();
        (seen
            .iter()
            .filter(|a| a.path == path && a.messages == messages))
        .count()
    };
    if let Some((code, message, details)) = refusal(&id, times) {
        let mut r = head()
            .header("grpc-status", code)
            .header("grpc-message", message);
        if !details.is_empty() {
            use base64::Engine;
            let b = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&details);
            r = r.header("grpc-status-details-bin", b);
        }
        let _ = back.send_response(r.body(()).unwrap(), true);
        return;
    }
    if id == "slow" {
        // Until the other side gives it up.
        let _ = std::future::poll_fn(|cx| back.poll_reset(cx)).await;
        seen.lock().unwrap()[nth].left = true;
        return;
    }
    let order = |id: &str| {
        json!({"id": id, "customer": "Ana", "state": "STATE_OPEN",
            "lines": [{"sku": "tea", "count": 2, "price_cents": "450"}],
            "tags": {"from": "web"}, "ship_to": {"street": "Hoofdweg 1", "city": "Utrecht"},
            "placed_at": "2026-05-01T09:00:00Z", "took": "1.5s", "discount_cents": "50",
            "extra": {"a": [1, null]}, "seal": "AAH/", "weight": 1.5, "share": 0.1,
            "serial": "9007199254740993"})
    };
    let answers = match path.rsplit('/').next().unwrap() {
        "GetOrder" => vec![order(&id)],
        "PlaceOrder" => {
            let mut o = first.clone();
            o["id"] = "7".into();
            vec![o]
        }
        "ListOrders" => vec![order("1"), order("2"), order("3")],
        "Weigh" => {
            let kg = messages
                .iter()
                .filter_map(|m| m["kg"].as_f64())
                .sum::<f64>();
            vec![json!({"kg": kg})]
        }
        _ => vec![json!({})],
    };
    let zip = id == "zipped";
    let mut r = head();
    if zip {
        r = r.header("grpc-encoding", "gzip");
    }
    let Ok(mut out) = back.send_response(r.body(()).unwrap(), false) else {
        return;
    };
    for a in &answers {
        let bytes = proto::encoded(&m.output(), a).unwrap();
        let mut one = framed(&bytes).to_vec();
        if zip {
            let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
            z.write_all(&bytes).unwrap();
            one = framed(&z.finish().unwrap()).to_vec();
            one[0] = 1;
        }
        if id == "broken" {
            // Half of it, and then no more.
            one.truncate(one.len() / 2);
            let _ = out.send_data(one.into(), false);
            tokio::time::sleep(Duration::from_millis(100)).await;
            out.send_reset(h2::Reason::INTERNAL_ERROR);
            return;
        }
        // (In two pieces: a message is no frame.)
        let half = one.split_off(one.len() / 2);
        let _ = out.send_data(one.into(), false);
        let _ = out.send_data(half.into(), false);
    }
    let mut end = http::HeaderMap::new();
    end.insert("grpc-status", 0.into());
    let _ = out.send_trailers(end);
}

const SHOP: &str = r#"
api shop {
  url: SHOP_URL
  key: SHOP_KEY
  headers { "X-Shop": "north" }
  proto: "protos/shop/v1/orders.proto"
  timeout: 20s
  tool order(id: Text, lang: Text? as header "Accept-Language" = none) -> Order reads rpc "shop.v1.Orders/GetOrder" "One order."
  tool maybe(id: Text) -> Order? reads rpc "shop.v1.Orders/GetOrder" "One order, if there is." fails "OUT_OF_STOCK" as ok
  tool place(customer: Text, lines: List<Line>, note: Text? = none, tags: Map<Text, Text>, ship_to: Address, seal: Text) -> Order rpc "shop.v1.Orders/PlaceOrder" once "Places an order."
  tool orders(whose: Text as "id") -> List<Order> reads rpc "shop.v1.Orders/ListOrders" "Every order."
  tool weigh(readings: List<Reading>) -> Reading reads rpc "shop.v1.Orders/Weigh" body readings "The sum."
  tool reset() rpc "shop.v1.Orders/Reset" "Forgets."
}
"#;

#[test]
fn a_call_goes_and_its_answer_comes_back_whole() {
    let main = r#"
main {
  call reset()
  call place(customer: "Ana", lines: [Line { sku: "tea", count: 2, price_cents: 450 }], tags: {"from": "web"}, ship_to: Address { street: "Hoofdweg 1", city: "Utrecht" }, seal: "AAH/") -> placed: Order
  say "placed {placed.id} {placed.lines.at(1).price_cents} {placed.note == none} {placed.placed_at == none} {placed.state} {placed.seal}"
  call order(id: "1", lang: "nl") -> o: Order
  say "order {o.state} {o.took ?? "-"} {o.discount_cents ?? 0} {o.weight} {o.share} {o.serial} {o.extra?.at("a")}"
  call order(id: "zipped") -> z: Order
  say "zipped {z.customer}"
  call orders(whose: "Ana") -> all: List<Order>
  say "orders {all.map(x => x.id)}"
  call weigh(readings: [Reading { kg: 1.5 }, Reading { kg: 0.25 }]) -> sum: Reading
  say "sum {sum.kg}"
  call maybe(id: "nope") -> none_such: Order?
  say "none {none_such == none}"
  call maybe(id: "gone") -> left: Order?
  say "gone {left == none}"
}
"#;
    let f = Folder::new("whole-calls", &format!("{TYPES}{SHOP}{main}"));
    let shop = Shop::new(f.read());
    let (said, err) = f.run(&shop.url);
    for line in [
        "placed 7 450 true true STATE_UNSPECIFIED AAH/",
        "order STATE_OPEN 1.500s 50 1.5 0.1 9007199254740993 [1,null]",
        "zipped Ana",
        "orders [\"1\",\"2\",\"3\"]",
        "sum 1.75",
        "none true",
        "gone true",
    ] {
        assert!(said.contains(line), "{line}\n{said}\n{err}");
    }
    let asked = shop.asked();
    let place = &asked[1];
    assert_eq!(place.path, "shop.v1.Orders/PlaceOrder");
    assert_eq!(place.said["authorization"], "Bearer s3cret-key");
    assert_eq!(place.said["x-shop"], "north");
    assert_eq!(place.said["te"], "trailers");
    assert!(!place.said["idempotency-key"].is_empty());
    let limit = &place.said["grpc-timeout"];
    assert!(limit.ends_with(['m', 'S', 'u']), "{limit}");
    assert_eq!(place.messages[0]["note"], Value::Null);
    assert_eq!(asked[2].said["accept-language"], "nl");
    assert!(!asked[3].said.contains_key("accept-language"));
    let weighed = asked.iter().find(|a| a.path.ends_with("Weigh")).unwrap();
    assert_eq!(weighed.messages, [json!({"kg": 1.5}), json!({"kg": 0.25})]);
}

#[test]
fn a_failure_says_what_the_service_said() {
    let main = r#"
workflow ask(id: Text) -> Text {
  r = try {
    call order(id: id) -> o: Order
    yield "came {o.id}"
  } on fail {
    notify owner "{failure} | {failure_code} | {failure_status} | {failure_reason}"
    skip
  }
  return r ?? "failed"
}
main {
  for id in ["nope", "gone", "signed out", "broke", "broken"] {
    run ask(id) -> a
    say a
  }
}
"#;
    let f = Folder::new(
        "fails",
        &format!("{TYPES}{SHOP}{main}").replace("timeout: 20s", "timeout: 20s\n  tries: 1"),
    );
    let shop = Shop::new(f.read());
    let (said, err) = f.run(&shop.url);
    let all = format!("{said}\n{err}");
    for line in [
        "NOT_FOUND | 404 | ",
        "validation | OUT_OF_STOCK | 400 | ",
        "none left",
        "auth | UNAUTHENTICATED | 401 | ",
        "transient | INTERNAL | 500 | ",
    ] {
        assert!(all.contains(line), "{line}\n{all}");
    }
    assert!(!all.contains("came"), "{all}");
    // A service that says it broke may have done it: it is not asked again.
    let broke = |a: &&Asked| a.messages[0]["id"] == "broke";
    assert_eq!(shop.asked().iter().filter(broke).count(), 1);
}

#[test]
fn one_that_is_busy_is_asked_again_and_one_that_is_slow_is_left() {
    let main = r#"
main {
  call order(id: "busy") -> o: Order
  say "came {o.id}"
  r = race {
    call order(id: "slow") -> s: Order
    yield s.id
  } or {
    call order(id: "2") -> q: Order
    yield q.id
  }
  say "first {r}"
  call order(id: "slow") -> late: Order { within: 1s }
}
"#;
    let f = Folder::new("busy", &format!("{TYPES}{SHOP}{main}"));
    let shop = Shop::new(f.read());
    let since = Instant::now();
    let (said, err) = f.run(&shop.url);
    assert!(
        said.contains("came busy") && said.contains("first 2"),
        "{said}\n{err}"
    );
    assert!(
        since.elapsed() < Duration::from_secs(18),
        "{:?}",
        since.elapsed()
    );
    let asked = shop.asked();
    let busy: Vec<_> = asked
        .iter()
        .filter(|a| a.messages[0]["id"] == "busy")
        .collect();
    assert_eq!(busy.len(), 3, "{asked:?}");
    // The same call, each time.
    assert_eq!(
        busy[0].said["idempotency-key"],
        busy[2].said["idempotency-key"]
    );
    // The service hears that nobody waits.
    let until = Instant::now() + Duration::from_secs(5);
    let slow = || {
        shop.asked()
            .into_iter()
            .filter(|a| a.messages[0]["id"] == "slow")
    };
    while slow().any(|a| !a.left) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(slow().count(), 2);
    assert!(slow().all(|a| a.left), "{:?}", shop.asked());
}

/// What answers there is a web server, or speaks TLS, or does not.
#[test]
fn what_speaks_no_grpc_is_told_apart() {
    use std::io::Read;
    let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = on.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut s in on.incoming().flatten() {
            // All of it: a connection closed on what was not read is cut, and
            // on Windows what was answered is lost with it.
            let mut b = [0; 4096];
            let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
            while s.read(&mut b).is_ok_and(|n| n > 0) {}
            let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n");
        }
    });
    let main = "main {\n  call order(id: \"1\") -> o: Order\n  say o.id\n}\n";
    let f = Folder::new(
        "other",
        &format!("{TYPES}{SHOP}{main}").replace("timeout: 20s", "timeout: 20s\n  tries: 1"),
    );
    let run = |at: &str| {
        let (said, err) = f.run(at);
        format!("{said}\n{err}")
    };
    let err = run(&format!("http://{at}"));
    assert!(
        err.contains("What answers there speaks no HTTP/2, as a gRPC service does"),
        "{err}"
    );
    let err = run(&format!("https://{at}"));
    assert!(err.contains("what answers there speaks no TLS"), "{err}");
    let err = run("http://shop.example.com:50051");
    assert!(err.contains("https"), "a key goes over plain http: {err}");
    let err = run(&format!("http://{at}/v1"));
    assert!(err.contains("is its host and port alone"), "{err}");
}

/// The tests of a program ask no service.
#[test]
fn a_test_gives_what_a_call_answers() {
    let main = r#"
workflow open(id: Text) -> Text {
  call order(id: id) -> o: Order
  return o.state
}
test "an order" {
  tool order returns Order { id: "1", customer: "Ana", state: "STATE_PAID", lines: [], tags: {}, seal: "", weight: 0, share: 0, serial: 1 }
  run open(id: "1") as owner
  expect result == "STATE_PAID"
  expect called order 1 times
}
"#;
    let f = Folder::new("tested", &format!("{TYPES}{SHOP}{main}"));
    let o = f.leash(&["test", "main.leash"], &[]);
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success() && said.contains("1 test(s), 0 failed"),
        "{said}{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

// ---- a connection that is gone ----

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tls")
        .join(name)
}

/// A service that hung up while it was still being written to over TLS ended
/// the whole program, and with it every run a server was playing.
#[test]
fn a_service_that_hangs_up_in_the_middle_fails_its_call_and_no_more() {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    use std::io::Read;
    let certs = CertificateDer::pem_file_iter(fixture("cert.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(fixture("key.pem")).unwrap();
    #[allow(deprecated)]
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(ring)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs.map(Result::unwrap).collect(), key)
        .unwrap();
    let config = Arc::new(config);
    let on = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = on.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let c = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut t = rustls::StreamOwned::new(c, s);
            let _ = t.read(&mut [0; 100]);
            // What it did not read makes the other side's next write fail.
        }
    });
    let program = r#"
use roles { owner }
api shop {
  url: SHOP_URL
  tries: 1
  tool put_it(text: Text) -> Text acts post "/x" "Puts it."
}
main {
  let big = "0123456789abcdef".repeat(60000)
  r = try {
    call put_it(text: big) -> t: Text
    yield t
  } on fail { skip }
  say "still here: {r ?? "it failed"}"
}
"#;
    let f = Folder::new("hangs-up", program);
    let ca = fixture("ca.pem");
    for _ in 0..3 {
        let o = f.leash(
            &["run", "main.leash", "--runs", "runs"],
            &[
                ("SHOP_URL", &format!("https://localhost:{port}")),
                ("SSL_CERT_FILE", ca.to_str().unwrap()),
            ],
        );
        let said = String::from_utf8_lossy(&o.stdout).into_owned();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(
            said.contains("still here: it failed"),
            "{:?}\n{said}\n{err}",
            o.status
        );
    }
}

/// `leash ... | head`: whoever read enough ends it, without a word.
#[cfg(unix)]
#[test]
fn what_nobody_reads_ends_quietly() {
    let f = Folder::new("unread", "main {\n  for i in range(1, 3000) {\n    say \"a line that is long enough to fill what lies between the two {i}\"\n  }\n}\n");
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(&f.0)
        .args(["run", "main.leash", "--runs", "runs"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(c.stdout.take());
    let o = c.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(141), "{err}");
    assert!(!err.contains("panicked"), "{err}");
}
