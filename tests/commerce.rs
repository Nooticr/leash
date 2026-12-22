//! An agent that buys (SPEC §3, *A shop*): the program is run for real
//! against stand-ins on this machine that hold every request to what the
//! published protocols ask of it. No money moves and no shop is called.

use leash::live::LiveHost;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

/// One request a stand-in got.
#[derive(Clone, Debug)]
struct Asked {
    method: String,
    path: String,
    /// `name: value`, the name in lower case.
    headers: Vec<(String, String)>,
    body: String,
}

impl Asked {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

/// What a stand-in answers: a status, headers and a body.
struct Said(u16, Vec<(String, String)>, String);

fn ok(v: Value) -> Said {
    Said(200, vec![], v.to_string())
}

/// A server of this machine that answers with `reply`, one request at a time.
fn serve(
    mut reply: impl FnMut(&Asked) -> Said + Send + 'static,
) -> (String, Arc<Mutex<Vec<Asked>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            let mut words = first.split_whitespace().map(str::to_string);
            let (method, path) = (words.next().unwrap(), words.next().unwrap());
            let mut headers = vec![];
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some((n, v)) = line.split_once(':') {
                    headers.push((n.to_ascii_lowercase(), v.trim().to_string()));
                }
            }
            let long = headers
                .iter()
                .find(|(n, _)| n == "content-length")
                .and_then(|(_, v)| v.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; long];
            reader.read_exact(&mut body).unwrap();
            let asked = Asked {
                method,
                path,
                headers,
                body: String::from_utf8(body).unwrap(),
            };
            sink.lock().unwrap().push(asked.clone());
            let Said(status, more, text) = reply(&asked);
            let more: String = more.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (url, seen)
}

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

/// What a program gives, run for real: its result, or why it failed.
fn run(src: &str) -> Result<Value, String> {
    let p = parse(src);
    let r = Engine::new(&p, LiveHost::new(&p.file)).run(None, &json!({}), &json!({}), "");
    match r.map(|r| r.outcome) {
        Ok(Outcome::Done(v)) => Ok(v),
        other => Err(format!("{other:?}")),
    }
}

// ---------------------------------------------------------------- the shop

const PROFILE: &str = "https://buyer.example/ucp.json";

fn has_null(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(xs) => xs.iter().any(has_null),
        Value::Object(m) => m.values().any(has_null),
        _ => false,
    }
}

fn is_uuid(v: &Value) -> bool {
    let s = v.as_str().unwrap_or("");
    s.len() == 36
        && s.split('-').map(str::len).collect::<Vec<_>>() == [8, 4, 4, 4, 12]
        && s.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}

/// How a stand-in shop behaves, past the protocol's rules.
#[derive(Clone, Copy, PartialEq)]
enum Shop {
    Fair,
    /// Asks a cent more once the checkout is open.
    Dearer,
    /// Takes the order, and loses the answer the first time.
    Forgets,
    /// Wants the buyer in person.
    Escalates,
    /// Has not got the item.
    Empty,
}

/// A shop of the protocol of 2026-08-25, over MCP. What breaks the protocol
/// is answered with an error that says so, and written in `wrong`.
fn shop(kind: Shop) -> (String, Arc<Mutex<Vec<Asked>>>, Arc<Mutex<Vec<String>>>) {
    let wrong = Arc::new(Mutex::new(vec![]));
    let told = wrong.clone();
    let mut status = "ready_for_complete";
    let mut paid: Vec<Value> = vec![];
    let (url, seen) = serve(move |asked| {
        let req = asked.json();
        let answer = |v: Value| ok(json!({"jsonrpc": "2.0", "id": req["id"], "result": v}));
        if req["method"] != "tools/call" {
            return answer(
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "shop", "version": "0"}, "tools": []}),
            );
        }
        let (tool, args) = (&req["params"]["name"], &req["params"]["arguments"]);
        let fault = |what: &str| told.lock().unwrap().push(format!("{tool}: {what}: {args}"));
        if args["meta"]["ucp-agent"]["profile"] != PROFILE {
            fault("no profile");
        }
        if has_null(args) {
            fault("a null");
        }
        let keys: Vec<&str> = args
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let want: &[&str] = match tool.as_str().unwrap() {
            "create_checkout" => &["meta", "checkout"],
            "get_checkout" | "cancel_checkout" => &["meta", "id"],
            _ => &["meta", "id", "checkout"],
        };
        if keys != want {
            fault("not the protocol's arguments");
        }
        let checkout = |status: &str, amount: i64| {
            let mut c = json!({"ucp": {"version": "2026-08-25", "status": "success"}, "id": "chk_1",
                "status": status, "currency": "EUR", "links": [], "line_items": [],
                "totals": [{"type": "subtotal", "amount": 4500}, {"type": "total", "amount": amount}]});
            if status == "completed" {
                c["order"] = json!({"id": "ord_1", "permalink_url": "https://shop.example/o/1"});
            }
            if status == "requires_escalation" {
                c["continue_url"] = json!("https://shop.example/continue");
                c["messages"] = json!([{"type": "error", "code": "requires_buyer_review", "content": "Confirm your age", "severity": "requires_buyer_review"}]);
            }
            answer(json!({"structuredContent": c, "content": []}))
        };
        match tool.as_str().unwrap() {
            "create_checkout" if kind == Shop::Empty => {
                answer(json!({"content": [], "structuredContent": {
                "ucp": {"version": "2026-08-25", "status": "error"},
                "messages": [{"type": "error", "code": "item_unavailable", "content": "Out of stock", "severity": "unrecoverable"}]}}))
            }
            "create_checkout" => checkout(status, 4990),
            "get_checkout" => match kind {
                Shop::Dearer => checkout(status, 4991),
                Shop::Escalates => checkout("requires_escalation", 4990),
                _ => checkout(status, 4990),
            },
            "complete_checkout" => {
                let key = &args["meta"]["idempotency-key"];
                if !is_uuid(key) {
                    fault("no UUID for a key");
                }
                if status == "completed" && !paid.contains(key) {
                    fault("paid twice");
                }
                paid.push(key.clone());
                status = "completed";
                if kind == Shop::Forgets && paid.len() == 1 {
                    return Said(503, vec![], "{}".into());
                }
                checkout(status, 4990)
            }
            _ => {
                fault("not a tool of the shop");
                answer(json!({}))
            }
        }
    });
    (url, seen, wrong)
}

fn purchase(url: &str) -> String {
    format!(
        r#"
type Item {{ id: Text }}
type Line {{ item: Item, quantity: Int }}
type Buyer {{ email: Text, first_name: Text? }}
type Cart {{ line_items: List<Line>, buyer: Buyer }}
type Total {{ type: Text, amount: Int }}
type Placed {{ id: Text }}
type Checkout {{ id: Text, status: Text, currency: Text, totals: List<Total>, order: Placed? }}
type Credential {{ type: Text, token: Text }}
type Instrument {{ id: Text, handler_id: Text, type: Text, credential: Credential }}
type Instruments {{ instruments: List<Instrument> }}
type Payment {{ payment: Instruments }}

tools shop {{
  url: "{url}/mcp"
  ucp: "{PROFILE}"
  tool create_checkout(checkout: Cart) -> Checkout  acts  "Open a checkout."
  tool complete_checkout(id: Text, total: Money, checkout: Payment) -> Checkout  once by id  "Pay."
}}

policy {{
  rule spending for shop.complete_checkout {{
    auto   when total <= 100 EUR
    never  otherwise
  }}
  limit total shop.complete_checkout.total to 500 EUR per day
}}

workflow main() -> Text {{
  let cart = Cart {{ line_items: [{{ item: {{ id: "grinder" }}, quantity: 1 }}], buyer: {{ email: "a@b.example" }} }}
  call create_checkout(checkout: cart) -> open: Checkout
  let total = money(open.totals.filter(t => t.type == "total").map(t => t.amount).sum, open.currency)
  let how = Payment {{ payment: {{ instruments: [{{ id: "i1", handler_id: "w", type: "card", credential: {{ type: "TOKEN", token: "t" }} }}] }} }}
  call complete_checkout(id: open.id, total: total, checkout: how) -> done: Checkout
  return "{{done.status}} {{done.order?.id ?? "-"}} for {{total}}"
}}
"#
    )
}

/// The tools a shop was asked for, in order.
fn calls(seen: &Mutex<Vec<Asked>>) -> Vec<String> {
    seen.lock()
        .unwrap()
        .iter()
        .map(Asked::json)
        .filter(|r| r["method"] == "tools/call")
        .map(|r| r["params"]["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_shop_is_spoken_to_as_its_protocol_says() {
    let (url, seen, wrong) = shop(Shop::Fair);
    assert_eq!(
        run(&purchase(&url)),
        Ok(json!("completed ord_1 for 49.90 EUR"))
    );
    assert_eq!(
        calls(&seen),
        ["create_checkout", "get_checkout", "complete_checkout"]
    );
    assert_eq!(*wrong.lock().unwrap(), Vec::<String>::new());
}

#[test]
fn a_price_that_moved_is_not_paid() {
    for (kind, why) in [
        (
            Shop::Dearer,
            "asks 49.91 EUR, and what was agreed is 49.90 EUR",
        ),
        (
            Shop::Escalates,
            "Confirm your age (requires_buyer_review), at https://shop.example/continue",
        ),
    ] {
        let (url, seen, wrong) = shop(kind);
        let said = run(&purchase(&url)).unwrap_err();
        assert!(said.contains(why), "{said}");
        assert!(!calls(&seen).contains(&"complete_checkout".to_string()));
        assert_eq!(*wrong.lock().unwrap(), Vec::<String>::new());
    }
}

#[test]
fn an_order_whose_answer_was_lost_is_not_paid_twice() {
    let (url, seen, wrong) = shop(Shop::Forgets);
    assert_eq!(
        run(&purchase(&url)),
        Ok(json!("completed ord_1 for 49.90 EUR"))
    );
    assert_eq!(*wrong.lock().unwrap(), Vec::<String>::new());
    let keys: std::collections::HashSet<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.json()["params"]["arguments"]["meta"]["idempotency-key"].clone())
        .filter(|k| !k.is_null())
        .map(|k| k.to_string())
        .collect();
    assert!(!keys.is_empty());
}

#[test]
fn what_a_shop_refuses_is_said_in_its_words() {
    let (url, _, _) = shop(Shop::Empty);
    let said = run(&purchase(&url)).unwrap_err();
    assert!(
        said.contains("the shop refused: Out of stock (item_unavailable)"),
        "{said}"
    );
}

#[test]
fn a_shop_that_pays_says_what_it_pays() {
    let with = |tools: &str| {
        let src = format!(
            "type C {{ id: Text }}\ntools shop {{\n  url: \"https://s.example/mcp\"\n  {tools}\n}}\nworkflow main() -> Text {{ return \"x\" }}\n"
        );
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    let profile = "ucp: \"https://me.example/p.json\"";
    for (tools, says) in [
        (
            format!("{profile}\n tool complete_checkout(id: Text) -> C once \"Pay.\""),
            "with `total: Money` among it",
        ),
        (
            format!("{profile}\n tool complete_checkout(id: Text, total: Int) -> C once \"Pay.\""),
            "with `total: Money` among it",
        ),
        (
            format!("{profile}\n use: [complete_checkout]"),
            "with `total: Money` among it",
        ),
        (
            format!("{profile}\n use: [complete_checkout as pay]"),
            "with `total: Money` among it",
        ),
        (
            format!("{profile}\n tool get_checkout(id: Text, meta: Text) -> C reads \"Look.\""),
            "the engine writes it for a shop",
        ),
        (
            "ucp: \"http://me.example/p.json\"\n use: [get_checkout]".into(),
            "on `https://`",
        ),
    ] {
        let said = with(&tools);
        assert!(said.contains(says), "{tools}\n{said}");
    }
    assert_eq!(
        with(&format!(
            "{profile}\n tool complete_checkout(id: Text, total: Money) -> C once \"Pay.\""
        )),
        ""
    );
}
