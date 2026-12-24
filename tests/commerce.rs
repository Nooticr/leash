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
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // What is kept between runs stands beside the journal: with none, it
    // would be written in the folder the tests are run from.
    let dir = std::env::temp_dir().join(format!("leash-commerce-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = parse(src);
    let r = Engine::new(&p, LiveHost::new(&p.file))
        .journal(dir.join("run.jsonl").to_str().unwrap())
        .run(None, &json!({}), &json!({}), "");
    let _ = std::fs::remove_dir_all(&dir);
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

/// What a stand-in was asked, in order.
type Seen = Arc<Mutex<Vec<Asked>>>;

/// A shop of the protocol of 2026-08-25, over MCP. What breaks the protocol
/// is answered with an error that says so, and written in `wrong`.
fn shop(kind: Shop) -> (String, Seen, Arc<Mutex<Vec<String>>>) {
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

// ------------------------------------------------------------- signing in

/// A sign-in address: gives a token to who it knows, in the way it wants the
/// client's name and secret (in a header, or in the form).
fn sign_in(in_form: bool, lasts: u64) -> (String, Arc<Mutex<Vec<Asked>>>) {
    use base64::Engine as _;
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("the-client:the+secret%2F1")
    );
    let mut given = 0;
    serve(move |a| {
        let form: Vec<(String, String)> = url::form_urlencoded::parse(a.body.as_bytes())
            .into_owned()
            .collect();
        let field = |n: &str| form.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        let known = if in_form {
            field("client_id") == Some("the-client")
                && field("client_secret") == Some("the secret/1")
        } else {
            a.header("authorization") == basic
        };
        if !known {
            return Said(401, vec![], json!({"error": "invalid_client"}).to_string());
        }
        let ok = match field("grant_type") {
            Some("refresh_token") => field("refresh_token") == Some("the-refresh"),
            Some("client_credentials") => true,
            _ => false,
        };
        if !ok {
            return Said(
                400,
                vec![],
                json!({"error": "invalid_grant", "error_description": "revoked"}).to_string(),
            );
        }
        given += 1;
        self::ok(
            json!({"access_token": format!("token-number-{given}"), "token_type": "bearer", "expires_in": lasts}),
        )
    })
}

/// A service that lets in who holds one of these tokens.
fn guarded(lets_in: &'static [&'static str]) -> (String, Arc<Mutex<Vec<Asked>>>) {
    serve(move |a| {
        let sent = a
            .header("authorization")
            .trim_start_matches("Bearer ")
            .to_string();
        if !lets_in.contains(&sent.as_str()) {
            return Said(401, vec![], json!({"error": "invalid_token"}).to_string());
        }
        match a.json()["method"].as_str() {
            Some("tools/call") => ok(json!({"jsonrpc": "2.0", "id": a.json()["id"], "result":
                {"content": [], "structuredContent": {"result": format!("let in, {sent}")}}})),
            Some(_) => ok(json!({"jsonrpc": "2.0", "id": a.json()["id"], "result": {}})),
            None => ok(json!("let in")),
        }
    })
}

fn signed(kind: &str, service: &str, at: &str, more: &str) -> String {
    std::env::set_var("COMMERCE_CLIENT_ID", "the-client");
    std::env::set_var("COMMERCE_CLIENT_SECRET", "the secret/1");
    std::env::set_var("COMMERCE_REFRESH_TOKEN", "the-refresh");
    let ask = if kind == "api" { "get \"/stock\"" } else { "" };
    format!(
        r#"
{kind} stock {{
  url: "{service}/s"
  oauth {{ token: "{at}/token"  client: COMMERCE_CLIENT_ID  secret: COMMERCE_CLIENT_SECRET {more} }}
  tool look(item: Text) -> Text reads {ask} "Look."
}}
workflow main() -> Text {{
  call look(item: "a") -> a: Text
  call look(item: "b") -> b: Text
  return "{{a}}; {{b}}"
}}
"#
    )
}

#[test]
fn a_token_is_asked_for_once_and_sent_as_a_key() {
    for in_form in [false, true] {
        let (at, asked) = sign_in(in_form, 3600);
        let (service, seen) = guarded(&["token-number-1"]);
        let src = signed(
            "api",
            &service,
            &at,
            "scopes: [\"stock:read\", \"stock:hold\"]",
        );
        assert_eq!(run(&src), Ok(json!("let in; let in")));
        assert_eq!(seen.lock().unwrap().len(), 2);
        let asked = asked.lock().unwrap();
        let last = asked.last().unwrap();
        assert_eq!(asked.len(), if in_form { 2 } else { 1 }, "{asked:?}");
        assert_eq!(
            (last.method.as_str(), last.path.as_str()),
            ("POST", "/token")
        );
        assert_eq!(
            last.header("content-type"),
            "application/x-www-form-urlencoded"
        );
        assert!(
            last.body
                .contains("grant_type=client_credentials&scope=stock%3Aread+stock%3Ahold"),
            "{}",
            last.body
        );
    }
}

/// A client that keeps no secret (an application anybody can take apart) is
/// known by its name, and by the refresh token it was given.
#[test]
fn a_client_may_have_no_secret() {
    let (at, asked) = serve(|a| {
        assert_eq!(a.header("authorization"), "");
        assert!(!a.body.contains("secret"), "{}", a.body);
        ok(json!({"access_token": "token-number-1", "expires_in": 3600}))
    });
    let (service, _) = guarded(&["token-number-1"]);
    let src = signed("api", &service, &at, "refresh: COMMERCE_REFRESH_TOKEN");
    let src = src.replace("secret: COMMERCE_CLIENT_SECRET", "");
    assert_eq!(run(&src), Ok(json!("let in; let in")));
    let asked = asked.lock().unwrap();
    let form = "grant_type=refresh_token&refresh_token=the-refresh&client_id=the-client";
    assert_eq!((asked.len(), asked[0].body.as_str()), (1, form));
}

#[test]
fn a_token_that_is_refused_or_ran_out_is_asked_for_again() {
    // Taken back: the service only knows the second one.
    for kind in ["api", "tools"] {
        let (at, asked) = sign_in(false, 3600);
        let (service, _) = guarded(&["token-number-2"]);
        let src = signed(kind, &service, &at, "refresh: COMMERCE_REFRESH_TOKEN");
        let said = run(&src).unwrap();
        assert!(said.as_str().unwrap().contains("let in"), "{said}");
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(asked[1].body.contains("refresh_token=the-refresh"));
        // An MCP server's token is for that server alone.
        assert_eq!(
            asked[0].body.contains("resource=http"),
            kind == "tools",
            "{}",
            asked[0].body
        );
    }
    // Good for no time at all: one is asked for at each call.
    let (at, asked) = sign_in(false, 0);
    let (service, _) = guarded(&["token-number-1", "token-number-2"]);
    assert!(run(&signed("api", &service, &at, "")).is_ok());
    assert_eq!(asked.lock().unwrap().len(), 2);
    // Never let in: it does not ask for ever.
    let (at, asked) = sign_in(false, 3600);
    let (service, _) = guarded(&[]);
    let why = run(&signed("api", &service, &at, "")).unwrap_err();
    assert!(why.contains("HTTP 401"), "{why}");
    assert!(asked.lock().unwrap().len() < 10);
}

#[test]
fn a_sign_in_that_fails_says_why_and_shows_no_secret() {
    let (at, _) = sign_in(false, 3600);
    let (service, seen) = guarded(&["token-number-1"]);
    let src = signed("api", &service, &at, "");
    std::env::set_var("COMMERCE_WRONG_SECRET", "another-secret-value");
    let why = run(&src.replace(
        "secret: COMMERCE_CLIENT_SECRET",
        "secret: COMMERCE_WRONG_SECRET",
    ))
    .unwrap_err();
    assert!(
        why.contains("from the sign-in at") && why.contains("invalid_client"),
        "{why}"
    );
    assert!(!why.contains("another-secret-value"), "{why}");
    let why = run(&src.replace(
        "secret: COMMERCE_CLIENT_SECRET",
        "secret: COMMERCE_NO_SUCH_SECRET",
    ))
    .unwrap_err();
    assert!(
        why.contains("signs in with COMMERCE_NO_SUCH_SECRET, which is not set"),
        "{why}"
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_sign_in_is_written_whole_and_goes_where_the_policy_lets_it() {
    let said = |what: &str| {
        let src = format!("{what}\nworkflow main() -> Text {{ return \"x\" }}\n");
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    let api = |oauth: &str| {
        said(&format!("api a {{\n  url: \"https://a.example\"\n  {oauth}\n  tool t() -> Text get \"/t\" \"T.\"\n}}"))
    };
    let whole = "oauth { token: \"https://auth.example/t\" client: C_ID secret: C_SECRET }";
    assert_eq!(api(whole), "");
    for (oauth, says) in [
        (
            "oauth { client: C_ID secret: C_SECRET }".to_string(),
            "has no `token: ",
        ),
        (
            "oauth { token: \"https://auth.example/t\" client: C_ID }".into(),
            "has no `secret: ",
        ),
        (
            "oauth { token: \"http://auth.example/t\" client: C_ID secret: C_SECRET }".into(),
            "on `https://`",
        ),
        (
            "oauth { token: \"https://auth.example/t\" client: C_ID secret: \"s3cret\" }".into(),
            "never written in a program",
        ),
        ("oauth { login: \"x\" }".into(), "`oauth` holds `token`"),
        (format!("key: K {whole}"), "has both `key` and `oauth`"),
        (format!("{whole} {whole}"), "has two `oauth`"),
    ] {
        let said = api(&oauth);
        assert!(said.contains(says), "{oauth}\n{said}");
    }
    let fenced = said(&format!("policy {{ egress allow [a.example] }}\napi a {{\n  url: \"https://a.example\"\n  {whole}\n  tool t() -> Text get \"/t\" \"T.\"\n}}"));
    assert!(fenced.contains("auth.example"), "{fenced}");
}

// -------------------------------------------------------- paid by the call

/// The key of the example of EIP-155, published for anyone: never a wallet.
const KNOWN_KEY: &str = "0x4646464646464646464646464646464646464646464646464646464646464646";
const KNOWN_ADDRESS: &str = "0x9d8A62f656a8d1615C1294fd71e9CFb3E4855A4F";
const TOKEN: &str = "0x036CbD53842c5426634e7929541eC2318f3dCF7e";
const SELLER: &str = "0x209693Bc6afc0C5328bA36FaF03C514EF312287C";

fn b64(v: &Value) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(v.to_string())
}

fn unb64(s: &str) -> Value {
    use base64::Engine as _;
    let b = base64::engine::general_purpose::STANDARD.decode(s).unwrap();
    serde_json::from_slice(&b).unwrap()
}

fn price(amount: &str) -> Value {
    json!({"x402Version": 2, "error": "pay first", "resource": {"url": "https://a.example/quote"}, "accepts": [{
        "scheme": "exact", "network": "eip155:84532", "amount": amount, "asset": TOKEN, "payTo": SELLER,
        "maxTimeoutSeconds": 60, "extra": {"name": "USDC", "version": "2"}}]})
}

/// What a payment must be, past its signature, which is checked by another
/// library outside this suite.
fn fault(p: &Value, amount: &str, used: &mut Vec<Value>) -> Option<&'static str> {
    let a = &p["payload"]["authorization"];
    let sig = p["payload"]["signature"].as_str().unwrap_or("");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let at = |k: &str| {
        a[k].as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    };
    if used.contains(&a["nonce"]) {
        return Some("invalid_transaction_state");
    }
    let good = p["x402Version"] == 2
        && p["accepted"] == price(amount)["accepts"][0]
        && a["from"] == KNOWN_ADDRESS
        && a["to"] == SELLER
        && a["value"] == amount
        && at("validAfter") < now
        && at("validBefore") > now
        && at("validBefore") <= now + 60
        && sig.len() == 132
        && (sig.ends_with("1b") || sig.ends_with("1c"));
    if !good {
        return Some("invalid_payload");
    }
    used.push(a["nonce"].clone());
    None
}

/// A service paid by the call, over plain requests or MCP. `loses` answers
/// are lost after the payment was taken.
fn paid_service(amount: &'static str, mut loses: usize) -> (String, Arc<Mutex<Vec<Asked>>>) {
    let mut used = vec![];
    serve(move |a| {
        let req = a.json();
        if req["jsonrpc"].is_string() {
            let answer = |v: Value| ok(json!({"jsonrpc": "2.0", "id": req["id"], "result": v}));
            if req["method"] != "tools/call" {
                return answer(json!({}));
            }
            let p = &req["params"]["_meta"]["x402/payment"];
            let why = if p.is_null() {
                Some("pay first")
            } else {
                fault(p, amount, &mut used)
            };
            return match why {
                Some(_) => answer(json!({"isError": true, "structuredContent": price(amount),
                    "content": [{"type": "text", "text": price(amount).to_string()}]})),
                None => answer(
                    json!({"content": [], "structuredContent": {"result": "42 for ACME"},
                    "_meta": {"x402/payment-response": {"success": true, "transaction": "0xabc1", "network": "eip155:84532"}}}),
                ),
            };
        }
        let sent = a.header("payment-signature");
        if sent.is_empty() {
            return Said(
                402,
                vec![("PAYMENT-REQUIRED".into(), b64(&price(amount)))],
                "{}".into(),
            );
        }
        match fault(&unb64(sent), amount, &mut used) {
            Some(why) => Said(
                402,
                vec![
                    ("PAYMENT-REQUIRED".into(), b64(&price(amount))),
                    (
                        "PAYMENT-RESPONSE".into(),
                        b64(
                            &json!({"success": false, "errorReason": why, "transaction": "", "network": "eip155:84532"}),
                        ),
                    ),
                ],
                "{}".into(),
            ),
            None if loses > 0 => {
                loses -= 1;
                Said(500, vec![], "{}".into())
            }
            None => Said(
                200,
                vec![(
                    "PAYMENT-RESPONSE".into(),
                    b64(
                        &json!({"success": true, "transaction": "0xabc1", "network": "eip155:84532"}),
                    ),
                )],
                json!("42 for ACME").to_string(),
            ),
        }
    })
}

fn paying(kind: &str, url: &str, most: &str) -> String {
    std::env::set_var("COMMERCE_WALLET_KEY", KNOWN_KEY);
    let ask = if kind == "api" {
        "get \"/quote/{symbol}\""
    } else {
        ""
    };
    format!(
        r#"
{kind} data {{
  url: "{url}"
  x402 {{ wallet: COMMERCE_WALLET_KEY  network: "eip155:84532"  asset: "{TOKEN}"  currency: USD }}
  tool quote(symbol: Text, pay: Money) -> Text  reads {ask}  "A quote."
}}
policy {{
  rule spending for data.quote {{
    auto   when pay <= 0.05 USD
    never  otherwise
  }}
  limit total data.quote.pay to 1.00 USD per day
}}
workflow main() -> Text {{
  call quote(symbol: "ACME", pay: {most}) -> q: Text
  return q
}}
"#
    )
}

/// The journal of a program run for real, and how it ended.
fn journal(src: &str) -> (Vec<Value>, Outcome) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("leash-commerce-{}-{n}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let p = parse(src);
    let r = Engine::new(&p, LiveHost::new(&p.file))
        .journal(path.to_str().unwrap())
        .run(None, &json!({}), &json!({}), "")
        .unwrap();
    let events = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let _ = std::fs::remove_file(&path);
    (events, r.outcome)
}

#[test]
fn a_service_is_paid_what_it_asks_once_and_the_journal_says_so() {
    for kind in ["api", "tools"] {
        let (url, seen) = paid_service("10000", 0);
        let (events, end) = journal(&paying(kind, &url, "0.02 USD"));
        assert!(
            matches!(&end, Outcome::Done(v) if v == "42 for ACME"),
            "{kind}: {end:?}"
        );
        let paid: Vec<&Value> = events
            .iter()
            .filter(|e| e["kind"] == "payment.signed")
            .collect();
        assert_eq!(paid.len(), 1, "{kind}");
        let d = &paid[0]["data"];
        assert_eq!(
            (&d["paid"], &d["most"], &d["state"]),
            (&json!("0.01 USD"), &json!("0.02 USD"), &json!("settled"))
        );
        assert_eq!(
            (&d["to"], &d["from"], &d["transaction"]),
            (&json!(SELLER), &json!(KNOWN_ADDRESS), &json!("0xabc1"))
        );
        let all = json!(events).to_string();
        assert!(!all.contains(&KNOWN_KEY[2..]) && !all.contains("\"signature\""));
        // What it may cost is the program's, and is not sent.
        for a in seen.lock().unwrap().iter() {
            assert!(
                !a.path.contains("pay") && a.json()["params"]["arguments"]["pay"].is_null(),
                "{a:?}"
            );
        }
    }
}

#[test]
fn an_answer_lost_after_it_was_paid_for_is_not_paid_for_again() {
    let (url, seen) = paid_service("10000", 1);
    let (events, end) = journal(&paying("api", &url, "0.02 USD"));
    assert!(
        matches!(&end, Outcome::Failed(why) if why.contains("the payment was not taken")),
        "{end:?}"
    );
    let nonces: std::collections::HashSet<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|a| !a.header("payment-signature").is_empty())
        .map(|a| {
            unb64(a.header("payment-signature"))["payload"]["authorization"]["nonce"].to_string()
        })
        .collect();
    assert_eq!(nonces.len(), 1, "one call, one payment");
    assert!(events.iter().any(|e| e["kind"] == "payment.signed"));
}

#[test]
fn more_than_the_call_may_cost_is_not_paid() {
    let sent = |src: &str| {
        let (events, end) = journal(src);
        let why = match end {
            Outcome::Failed(why) => why,
            other => format!("{other:?}"),
        };
        (why, events.iter().any(|e| e["kind"] == "payment.signed"))
    };
    let (url, seen) = paid_service("30000", 0);
    let (why, paid) = sent(&paying("api", &url, "0.02 USD"));
    assert!(
        why.contains("that is 0.03 USD, and this call may cost 0.02 USD at most"),
        "{why}"
    );
    assert!(!paid);
    // The policy weighs the most a call may cost, before anything is sent.
    let before = seen.lock().unwrap().len();
    let (why, paid) = sent(&paying("api", &url, "0.50 USD"));
    assert!(!paid && seen.lock().unwrap().len() == before, "{why}");
    // Another currency, a program that does not say with what it pays.
    let (why, paid) =
        sent(&paying("api", &url, "0.02 USD").replace("currency: USD }", "currency: EUR }"));
    assert!(
        why.contains("`pay` is 0.02 USD, and this service is paid in EUR") && !paid,
        "{why}"
    );
    let src = paying("api", &url, "0.02 USD");
    let bare: String = src
        .lines()
        .filter(|l| !l.contains("x402 {"))
        .collect::<Vec<_>>()
        .join("\n");
    let (why, paid) = sent(&bare);
    assert!(
        why.contains("asks to be paid (30000 of 0x036CbD")
            && why.contains("does not say with what")
            && !paid,
        "{why}"
    );
}

#[test]
fn what_pays_by_the_call_is_written_whole() {
    let said = |x402: &str, tool: &str| {
        let src = format!("api a {{\n  url: \"https://a.example\"\n  x402 {{ {x402} }}\n  tool t({tool}) -> Text get \"/t\" \"T.\"\n}}\nworkflow main() -> Text {{ return \"x\" }}\n");
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    let whole = format!("wallet: W_KEY network: \"eip155:8453\" asset: \"{TOKEN}\" currency: USD");
    assert_eq!(said(&whole, "pay: Money"), "");
    for (x402, tool, says) in [
        (
            whole.clone(),
            "",
            "none of its tools says what a call may cost",
        ),
        (whole.clone(), "pay: Int", "so it is a Money"),
        (
            whole.replace("eip155:8453", "base"),
            "pay: Money",
            "an EVM network by its number",
        ),
        (
            whole.replace(TOKEN, "0x12"),
            "pay: Money",
            "the address of the token's contract",
        ),
        (whole.replace("USD", "USDC"), "pay: Money", "USDC"),
        (
            format!("{whole} decimals: 1"),
            "pay: Money",
            "cannot count USD",
        ),
        (
            whole.replace("wallet: W_KEY", ""),
            "pay: Money",
            "has no `wallet: ",
        ),
        (
            whole.replace("W_KEY", &format!("\"{KNOWN_KEY}\"")),
            "pay: Money",
            "never written in a program",
        ),
    ] {
        let why = said(&x402, tool);
        assert!(why.contains(says), "{x402}\n{why}");
        assert!(!why.contains(KNOWN_KEY), "{why}");
    }
}

// ---------------------------------------------------- signed for by a person

/// A P-256 key made for one test, and its public half as a profile lists it.
fn new_key(kid: &str) -> (Vec<u8>, Value) {
    use base64::Engine as _;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING as ES256};
    let rng = ring::rand::SystemRandom::new();
    let der = EcdsaKeyPair::generate_pkcs8(&ES256, &rng).unwrap();
    let pair = EcdsaKeyPair::from_pkcs8(&ES256, der.as_ref(), &rng).unwrap();
    let p = pair.public_key().as_ref();
    let part = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
    let public =
        json!({"kid": kid, "kty": "EC", "crv": "P-256", "x": part(&p[1..33]), "y": part(&p[33..])});
    (der.as_ref().to_vec(), public)
}

/// A checkout signed as a shop signs it.
fn by_the_shop(der: &[u8], mut c: Value) -> Value {
    use base64::Engine as _;
    use ring::signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING as ES256};
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let rng = ring::rand::SystemRandom::new();
    let pair = EcdsaKeyPair::from_pkcs8(&ES256, der, &rng).unwrap();
    let head = b64.encode(json!({"alg": "ES256", "kid": "shop-1"}).to_string());
    let input = format!("{head}.{}", b64.encode(leash::ap2::jcs(&c)));
    let sig = pair.sign(&rng, input.as_bytes()).unwrap();
    c["ap2"] = json!({"merchant_authorization": format!("{head}..{}", b64.encode(sig.as_ref()))});
    c
}

#[derive(Clone, Copy, PartialEq)]
enum Signs {
    Fair,
    /// Says nothing of who it is.
    Not,
    /// Signs with a key its profile does not list.
    Another,
    /// Puts another item in the cart, at the same price, once it is open.
    Swaps,
    /// Fails the first time it is asked to complete, before it does.
    Stumbles,
}

/// A shop that takes mandates, and what it was asked.
fn signing_shop(kind: Signs) -> (String, Seen) {
    let (der, public) = new_key("shop-1");
    let (other, _) = new_key("shop-1");
    let (mut opened, mut stumbled) = (false, false);
    serve(move |a| {
        if a.path == "/.well-known/ucp" {
            return ok(json!({"ucp": {"version": "2026-08-25"}, "keys": [public]}));
        }
        let req = a.json();
        let answer = |v: Value| ok(json!({"jsonrpc": "2.0", "id": req["id"], "result": v}));
        if req["method"] != "tools/call" {
            return answer(json!({}));
        }
        let done = req["params"]["name"] == "complete_checkout";
        if done && kind == Signs::Stumbles && !stumbled {
            stumbled = true;
            return Said(503, vec![], "{}".into());
        }
        let item = if kind == Signs::Swaps && opened {
            "gravel"
        } else {
            "grinder"
        };
        opened = true;
        let c = json!({"ucp": {"version": "2026-08-25", "status": "success"}, "id": "chk_1", "currency": "EUR", "links": [],
            "status": if done { "completed" } else { "ready_for_complete" },
            "line_items": [{"id": "li_1", "item": {"id": item, "title": item, "price": 4990}, "quantity": 1}],
            "totals": [{"type": "total", "amount": 4990}]});
        let c = match kind {
            Signs::Not => c,
            Signs::Another => by_the_shop(&other, c),
            _ => by_the_shop(&der, c),
        };
        answer(json!({"structuredContent": c, "content": []}))
    })
}

fn signed_purchase(url: &str, policy: &str) -> String {
    format!(
        r#"
use roles {{ buyer, owner }}
type Item {{ id: Text, title: Text? }}
type Line {{ item: Item, quantity: Int }}
type Cart {{ line_items: List<Line> }}
type Total {{ type: Text, amount: Int }}
type Checkout {{ id: Text, status: Text, currency: Text, line_items: List<Line>, totals: List<Total> }}
type Credential {{ type: Text, token: Text? }}
type Instrument {{ id: Text, handler_id: Text, type: Text, credential: Credential }}
type Instruments {{ instruments: List<Instrument> }}
type Payment {{ payment: Instruments }}
tools shop {{
  url: "{url}/mcp"
  ucp: "{PROFILE}"
  mandate {{ key: COMMERCE_MANDATE_KEY  kid: "buyer-1"  shop: "{url}/.well-known/ucp"  payee: "The Mill" }}
  tool create_checkout(checkout: Cart) -> Checkout  acts  "Open a checkout."
  tool complete_checkout(id: Text, total: Money, terms: Checkout, checkout: Payment) -> Checkout  acts  "Pay."
}}
policy {{ {policy} }}
workflow main() -> Text {{
  call create_checkout(checkout: {{ line_items: [{{ item: {{ id: "grinder" }}, quantity: 1 }}] }}) -> open: Checkout
  let how = Payment {{ payment: {{ instruments: [{{ id: "i1", handler_id: "w", type: "card", credential: {{ type: "AP2" }} }}] }} }}
  call complete_checkout(id: open.id, total: 49.90 EUR, terms: open, checkout: how) -> done: Checkout
  return done.status
}}
"#
    )
}

const ASKS: &str = "approve tool_call shop.complete_checkout by buyer";

/// The key the buyer signs with in these tests, one for them all.
fn buyers_key() -> &'static Value {
    static KEY: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        use base64::Engine as _;
        let (der, public) = new_key("buyer-1");
        let body = base64::engine::general_purpose::STANDARD.encode(der);
        let pem = format!("-----BEGIN PRIVATE KEY-----\\n{body}\\n-----END PRIVATE KEY-----");
        std::env::set_var("COMMERCE_MANDATE_KEY", pem);
        public
    })
}

/// Plays a purchase, answers its question if there is one, and plays on:
/// the questions that were put, the journal, and how it ended.
fn signs(src: &str, says: &str) -> (usize, Vec<Value>, Outcome) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    buyers_key();
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("leash-mandate-{}-{n}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let journal = path.to_str().unwrap();
    let p = parse(src);
    let play = || {
        Engine::new(&p, LiveHost::new(&p.file))
            .without_sleeping()
            .journal(journal)
            .run(None, &json!({}), &json!({}), "")
            .unwrap()
            .outcome
    };
    let mut end = play();
    let asked = leash::pending(journal).unwrap();
    for q in &asked {
        let id = q["data"]["id"].as_str().unwrap();
        leash::answer_as(journal, id, says, None, "buyer", Some("ada")).unwrap();
        end = play();
    }
    let events = std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let _ = std::fs::remove_file(&path);
    (asked.len(), events, end)
}

fn why(end: &Outcome) -> String {
    match end {
        Outcome::Failed(why) => why.clone(),
        other => format!("{other:?}"),
    }
}

/// The bodies of the calls that complete a checkout.
fn completed(seen: &Seen) -> Vec<Value> {
    let all = seen.lock().unwrap();
    all.iter()
        .map(Asked::json)
        .filter(|r| r["params"]["name"] == "complete_checkout")
        .map(|r| r["params"]["arguments"].clone())
        .collect()
}

/// What an SD-JWT of one mandate says, its signature checked with `key`.
fn opened(token: &str, key: &Value) -> (Value, Value) {
    use base64::Engine as _;
    use sha2::Digest as _;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let json_of = |s: &str| -> Value { serde_json::from_slice(&b64.decode(s).unwrap()).unwrap() };
    let mut parts = token.split('~');
    let jwt = parts.next().unwrap();
    let (input, sig) = jwt.rsplit_once('.').unwrap();
    let point = [
        vec![4u8],
        b64.decode(key["x"].as_str().unwrap()).unwrap(),
        b64.decode(key["y"].as_str().unwrap()).unwrap(),
    ]
    .concat();
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, point)
        .verify(input.as_bytes(), &b64.decode(sig).unwrap())
        .expect("signed by the buyer");
    let body = json_of(input.split_once('.').unwrap().1);
    let first = parts.next().unwrap();
    assert_eq!(
        body["delegate_payload"][0]["..."],
        b64.encode(sha2::Sha256::digest(first.as_bytes()))
    );
    (body, json_of(first)[1].clone())
}

#[test]
fn a_purchase_a_person_agreed_to_is_signed_for() {
    let (url, seen) = signing_shop(Signs::Fair);
    let (asked, events, end) = signs(&signed_purchase(&url, ASKS), "approve");
    assert!(
        matches!(&end, Outcome::Done(v) if v == "completed"),
        "{end:?}"
    );
    assert_eq!(asked, 1);
    let sent = completed(&seen);
    assert_eq!(sent.len(), 1);
    let keys: Vec<&String> = sent[0].as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["meta", "id", "checkout"],
        "neither `total` nor `terms`"
    );
    let mandate = sent[0]["checkout"]["ap2"]["checkout_mandate"]
        .as_str()
        .unwrap();
    let (body, m) = opened(mandate, buyers_key());
    assert_eq!(
        (&body["iss"], &m["vct"]),
        (&json!(PROFILE), &json!("mandate.checkout.1"))
    );
    let paid = &sent[0]["checkout"]["payment"]["instruments"][0]["credential"]["token"];
    let (_, pay) = opened(paid.as_str().unwrap(), buyers_key());
    assert_eq!(pay["transaction_id"], m["checkout_hash"]);
    assert_eq!(
        pay["payment_amount"],
        json!({"amount": 4990, "currency": "EUR"})
    );
    let of: Vec<&Value> = events
        .iter()
        .filter(|e| e["kind"] == "mandate.signed")
        .collect();
    assert_eq!(of.len(), 1);
    let d = &of[0]["data"];
    assert_eq!(
        (&d["approved"][0]["who"], &d["approved"][0]["role"]),
        (&json!("ada"), &json!("buyer"))
    );
    assert_eq!(
        (&d["state"], &d["checkout_hash"]),
        (&json!("taken"), &m["checkout_hash"])
    );
    // The line of the signature has its hash; the shop's answer, as any
    // answer of a tool, is on the journal whole, which is the evidence.
    assert!(!d.to_string().contains(&mandate[..60]));
    let all = json!(events).to_string();
    assert!(all.contains(mandate) && !all.contains("PRIVATE KEY"));
}

#[test]
fn nothing_is_signed_without_a_yes_to_that_very_purchase() {
    // No.
    let (url, seen) = signing_shop(Signs::Fair);
    let (_, events, end) = signs(&signed_purchase(&url, ASKS), "reject");
    assert!(why(&end).contains("a person refused it"), "{end:?}");
    assert!(completed(&seen).is_empty());
    assert!(!events.iter().any(|e| e["kind"] == "mandate.signed"));
    // Another item than the one that was shown, for the same price.
    let (url, seen) = signing_shop(Signs::Swaps);
    let (_, events, end) = signs(&signed_purchase(&url, ASKS), "approve");
    let said = why(&end);
    assert!(said.contains("nothing was paid: what was approved is not what the shop sells now: `line_items[0].item.id`"), "{said}");
    assert!(completed(&seen).is_empty());
    assert!(!events.iter().any(|e| e["kind"] == "mandate.signed"));
    // An answer that lets later calls go alone is no yes to them.
    let rule = "rule purchases for shop.complete_checkout { ask buyer when total <= 100 EUR  never otherwise }";
    let (url, seen) = signing_shop(Signs::Fair);
    let src = signed_purchase(&url, rule);
    let p = parse(&src);
    let mut host = LiveHost::new(&p.file);
    buyers_key();
    use leash::host::Host as _;
    let args = json!({"id": "chk_1", "total": {"money": "49.90", "currency": "EUR"}, "terms": {"line_items": []}, "checkout": {}});
    for yes in [None, Some(json!([]))] {
        if let Some(yes) = yes {
            host.agreed(yes);
        }
        let no = host
            .tool_keyed("shop.complete_checkout", &args, "k")
            .unwrap_err();
        assert!(no.contains("nobody was asked about it"), "{no}");
    }
    assert!(completed(&seen).is_empty());
}

#[test]
fn a_checkout_the_shop_did_not_sign_is_shown_to_nobody() {
    for (kind, says) in [
        (Signs::Not, "it is not signed"),
        (Signs::Another, "its signature is not the shop's"),
    ] {
        let (url, seen) = signing_shop(kind);
        let (asked, _, end) = signs(&signed_purchase(&url, ASKS), "approve");
        assert_eq!(asked, 0);
        assert!(why(&end).contains(says), "{end:?}");
        assert!(completed(&seen).is_empty());
    }
}

#[test]
fn a_signed_purchase_sent_again_is_the_same_to_the_last_byte() {
    let (url, seen) = signing_shop(Signs::Stumbles);
    let (_, events, end) = signs(&signed_purchase(&url, ASKS), "approve");
    assert!(matches!(&end, Outcome::Done(_)), "{end:?}");
    let sent = completed(&seen);
    assert!(sent.len() > 1);
    assert!(sent.windows(2).all(|w| w[0] == w[1]));
    let taken = |e: &&Value| e["kind"] == "mandate.signed" && e["data"]["state"] == "taken";
    assert_eq!(events.iter().filter(taken).count(), 1);
}

#[test]
fn a_mandate_goes_with_a_person_who_is_asked_and_shown_what_is_bought() {
    let said = |src: &str| Program::parse(src).err().unwrap_or_default().join("\n");
    let src = signed_purchase("http://127.0.0.1:1", ASKS);
    assert_eq!(said(&src), "");
    let one = |a: &str, b: &str| {
        assert!(src.contains(a), "{a}");
        said(&src.replace(a, b))
    };
    let auto = "rule purchases for shop.complete_checkout { auto when total <= 10 EUR  ask buyer otherwise }";
    for (why, says) in [
        (
            one(ASKS, ""),
            "the policy asks one each time (`approve tool_call shop.complete_checkout by buyer`)",
        ),
        (one(ASKS, auto), "no call of it goes alone"),
        (
            one("terms: Checkout, ", ""),
            "write `terms: Checkout` among what it takes",
        ),
        (
            one("terms: Checkout, ", "terms: Total, "),
            "a type with the shop's `line_items`",
        ),
        (one("  kid: \"buyer-1\"", ""), "has no `kid: "),
        (
            one(
                "shop: \"http://127.0.0.1:1/",
                "shop: \"http://shop.example/",
            ),
            "on https://",
        ),
        (one(&format!("  ucp: \"{PROFILE}\"\n"), ""), "is no shop"),
    ] {
        assert!(why.contains(says), "{says}\n{why}");
    }
    let bare: String = src
        .lines()
        .filter(|l| !l.contains("mandate {"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(said(&bare).contains("it goes with a `mandate { ... }`"));
}

/// Its model asks for one purchase, of the checkout the shop had shown.
struct Clerk;

impl leash::host::Host for Clerk {
    fn turn(&mut self, r: &leash::host::TurnRequest) -> Result<leash::host::Turn, String> {
        let (name, args) = match r.turn {
            0 => (
                "complete_checkout",
                json!({"id": "chk_1", "total": {"money": "49.90", "currency": "EUR"},
                    "terms": {"id": "chk_1", "status": "ready_for_complete", "currency": "EUR",
                        "line_items": [{"item": {"id": "grinder"}, "quantity": 1}],
                        "totals": [{"type": "total", "amount": 4990}]},
                    "checkout": {"payment": {"instruments": [
                        {"id": "i1", "handler_id": "w", "type": "card", "credential": {"type": "AP2"}}]}}}),
            ),
            _ => ("submit", json!({"said": "asked for"})),
        };
        Ok(leash::host::Turn {
            calls: vec![leash::host::ToolCall {
                id: format!("c{}", r.turn),
                name: name.into(),
                args,
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> leash::host::ToolSpec {
        leash::host::open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("{full}: this run only asks")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &leash::host::Call) -> Result<(), String> {
        Ok(())
    }
}

/// A purchase an agent asks for and nobody waits on: the run it is handed to
/// asks the person, takes no change to it, and signs for it.
#[test]
fn a_queued_purchase_is_signed_for_as_it_was_shown() {
    buyers_key();
    let (url, seen) = signing_shop(Signs::Fair);
    let src = signed_purchase(&url, &format!("{ASKS} queued"));
    let src = format!(
        r#"{}
agent clerk {{ provider: http  url: "http://agent.invalid" }}
workflow main() -> Text {{
  agent: clerk
  access {{ run: [buyer]  decide: [buyer] }}
  task buy -> said: Text {{ goal: "Buy the grinder."  tools: [complete_checkout]  ensure said.exists }}
  return said
}}
"#,
        &src[..src.find("workflow main()").unwrap()]
    );
    let p = parse(&src);
    let dir = std::env::temp_dir().join(format!("leash-commerce-queued-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let begun = Arc::new(Mutex::new(vec![]));
    let b = begun.clone();
    let end = Engine::new(&p, Clerk)
        .journal(&at("parent.jsonl"))
        .on_spawn(move |r| {
            b.lock().unwrap().push(r.clone());
            Ok(())
        })
        .run(None, &json!({}), &json!({}), "buyer")
        .unwrap()
        .outcome;
    assert!(matches!(&end, Outcome::Done(_)), "{end:?}");
    let child = begun.lock().unwrap()[0].clone();
    let journal = at("child.jsonl");
    let play = || {
        Engine::new(&p, LiveHost::new(&p.file))
            .without_sleeping()
            .journal(&journal)
            .origin(child.origin.clone())
            .run(
                Some(&child.workflow),
                &child.inputs,
                &json!({}),
                &child.role,
            )
            .unwrap()
            .outcome
    };
    play();
    let open = leash::pending(&journal).unwrap();
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0]["data"]["context"]["edits"].is_null());
    let id = open[0]["data"]["id"].as_str().unwrap();
    leash::answer_as(&journal, id, "approve", None, "buyer", Some("ada")).unwrap();
    let end = play();
    assert!(
        matches!(&end, Outcome::Done(v) if v["decision"] == "made"),
        "{end:?}"
    );
    let sent = completed(&seen);
    assert_eq!(sent.len(), 1);
    let (_, m) = opened(
        sent[0]["checkout"]["ap2"]["checkout_mandate"]
            .as_str()
            .unwrap(),
        buyers_key(),
    );
    assert_eq!(m["vct"], "mandate.checkout.1");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Services that replace the refresh token at each use take each once: the
/// run after this one, and the one beside it, have the last.
#[test]
fn a_refresh_token_that_is_replaced_at_each_use_is_kept_for_the_next_run() {
    let good = Arc::new(Mutex::new(0));
    let (at, asked) = {
        let good = good.clone();
        serve(move |a| {
            let mut n = good.lock().unwrap();
            let sent = format!("refresh_token=turning-{n}");
            if !a.body.split('&').any(|f| f == sent) {
                return Said(400, vec![], json!({"error": "invalid_grant"}).to_string());
            }
            *n += 1;
            let (token, next) = (format!("token-of-turn-{n}"), format!("turning-{n}"));
            ok(json!({"access_token": token, "refresh_token": next,
                "token_type": "bearer", "expires_in": 3600}))
        })
    };
    let (service, _) = serve(|_| ok(json!("let in")));
    let d = std::env::temp_dir().join(format!("leash-turning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let src = signed("api", &service, &at, "refresh: TURNING_REFRESH_TOKEN");
    std::fs::write(d.join("main.leash"), src).unwrap();
    let play = |more: &[&str]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&d).args(["run", "."]).args(more);
        c.env("TURNING_REFRESH_TOKEN", "turning-0");
        c.output().unwrap()
    };
    // Each is another process: kept or not, in a folder of runs or none.
    for more in [
        &[][..],
        &["--journal", "a.jsonl"],
        &[],
        &["--journal", "b.jsonl"],
    ] {
        let out = play(more);
        let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
        assert!(out.status.success(), "{more:?}: {said}");
        assert!(!said.contains("turning-"), "{said}");
    }
    assert_eq!(asked.lock().unwrap().len(), 4);
    // Two at once: one waits for what the other was given.
    std::thread::scope(|s| {
        let both = [s.spawn(|| play(&[])), s.spawn(|| play(&[]))];
        for one in both {
            let out = one.join().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    });
    assert_eq!(*good.lock().unwrap(), 6);
    // For this user alone, and in no journal.
    let kept = d.join(".leash/.signins.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }
    assert!(std::fs::read_to_string(&kept).unwrap().contains("turning-"));
    let journal = std::fs::read_to_string(d.join("b.jsonl")).unwrap();
    assert!(!journal.contains("turning-") && !journal.contains("token-of-turn"));
    let _ = std::fs::remove_dir_all(d);
}
