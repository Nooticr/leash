//! Requests with a cookie, and bodies and answers in XML (SPEC §4, *XML*, and
//! §3, where the inputs of a tool go).

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

/// What a request said: its first line, the headers looked at, its body.
type Asked = Arc<Mutex<Vec<(String, String, String)>>>;

/// A service that answers by the path it is asked at: `(path, status, type,
/// body)`.
fn service(answers: &'static [(&'static str, u16, &'static str, &'static [u8])]) -> (u16, Asked) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked: Asked = Default::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let (mut first, mut said, mut length) = (String::new(), vec![], 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let line = line.trim().to_string();
                let low = line.to_ascii_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                let looked = ["cookie:", "content-type:", "accept:", "authorization:"];
                if looked.iter().any(|h| low.starts_with(h)) {
                    let (name, value) = line.split_once(':').unwrap();
                    said.push(format!("{}: {}", name.to_lowercase(), value.trim()));
                }
                if line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            said.sort();
            let first = first.trim().trim_end_matches(" HTTP/1.1").to_string();
            let path = first.split(' ').nth(1).unwrap().to_string();
            let accept = said.iter().any(|l| l.contains("xml"));
            // The last of its path that fits what is accepted.
            let (_, status, kind, answer) = (answers.iter())
                .rfind(|(p, status, ..)| path.starts_with(p) && (*status != 406 || !accept))
                .unwrap();
            let body = String::from_utf8_lossy(&body).to_string();
            kept.lock().unwrap().push((first, said.join("\n"), body));
            let mut s = &s;
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                answer.len()
            );
            let _ = s.write_all(answer);
        }
    });
    (port, asked)
}

fn play(src: &str) -> Outcome {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    r.outcome
}

fn gives(src: &str) -> String {
    match play(src) {
        Outcome::Done(v) => v.as_str().map_or(v.to_string(), str::to_string),
        o => panic!("{o:?}\n{src}"),
    }
}

fn fails(src: &str) -> String {
    match play(src) {
        Outcome::Failed(why) => why,
        o => panic!("{o:?}\n{src}"),
    }
}

/// The errors of a tool of an `api`.
fn refused(api: &str, tool: &str) -> String {
    let src = format!(
        "type Line {{ sku: Text }}\ntype Order {{ id: Text  lines: List<Line> }}\napi shop {{\n  url: \"https://shop.example\"\n  {api}\n  tool t{tool}\n}}\nmain() -> Int {{ return 1 }}"
    );
    let why = Program::parse(&src).err().unwrap_or_default();
    assert!(!why.is_empty(), "is taken:\n{src}");
    why.join("\n")
}

const SHOP: &str = r#"
type Line { sku: Text  qty: Int? }
type Order { id: Text  lines: List<Line> }
type Reply { id: Int  who: Text  line: List<Line> }
"#;

const REPLY: &[u8] = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><reply id=\"9\"><who>Andr\xe9</who><line><sku>a</sku><qty>2</qty></line><line><sku>b</sku></line></reply>";

#[test]
fn an_order_is_sent_and_answered_in_xml() {
    let (port, asked) = service(&[
        ("/", 200, "application/json", b"{\"ok\": true}"),
        ("/orders", 200, "application/xml", REPLY),
    ]);
    let out = gives(&format!(
        r#"{SHOP}
api shop {{
  url: "http://127.0.0.1:{port}"
  tool place(id: Int as "@id", line: List<Line>, note: Text? = none) -> Reply  post "/orders" as xml "order"  "Places it."
  tool send(order: Order, dry: Bool) -> Reply  post "/orders" body order as xml "o:order"
  tool raw(doc: Text) -> Reply?  post "/orders" body doc as "text/xml; charset=utf-8"
  tool loose() -> Json  get "/orders/1"
  tool words() -> Text  get "/orders/1"
  tool patch_it(a: Int) -> Json  patch "/x" as "application/merge-patch+json"
}}
main() -> Text {{
  let l = [Line {{ sku: "a&b", qty: 2 }}, Line {{ sku: "c", qty: none }}]
  call place(id: 7, line: l) -> r: Reply
  call send(order: Order {{ id: "A-1", lines: l }}, dry: true) -> s: Reply
  call raw(doc: Order {{ id: "z", lines: [] }}.to_xml("order")) -> t: Reply?
  call loose() -> k: Json
  call words() -> w: Text
  call patch_it(a: 1) -> p: Json
  return "{{r.who}} {{r.id}} {{r.line.len}} {{s.line.len}} {{t?.who ?? "-"}} {{k.at("reply.@id") ?? "-"}} {{k.at("reply.line.2.sku") ?? "-"}} {{w.element("who") ?? "-"}}"
}}"#
    ));
    assert_eq!(out, "André 9 2 2 André 9 b André");
    let asked = asked.lock().unwrap();
    let head = |n: usize| (asked[n].0.as_str(), asked[n].1.as_str());
    const FIRST: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    const TAKES: &str =
        "accept: application/xml, text/xml;q=0.9, application/json;q=0.8, */*;q=0.5";
    assert_eq!(
        head(0),
        (
            "POST /orders",
            &*format!("{TAKES}\ncontent-type: application/xml")
        )
    );
    assert_eq!(
        asked[0].2,
        format!("{FIRST}<order id=\"7\"><line><sku>a&amp;b</sku><qty>2</qty></line><line><sku>c</sku></line></order>")
    );
    assert_eq!(asked[1].0, "POST /orders?dry=true");
    assert_eq!(
        asked[1].2,
        format!("{FIRST}<o:order><id>A-1</id><lines><sku>a&amp;b</sku><qty>2</qty></lines><lines><sku>c</sku></lines></o:order>")
    );
    assert_eq!(
        head(2),
        (
            "POST /orders",
            &*format!("{TAKES}\ncontent-type: text/xml; charset=utf-8")
        )
    );
    assert_eq!(asked[2].2, "<order><id>z</id></order>");
    assert_eq!(head(3), ("GET /orders/1", "accept: application/json"));
    assert_eq!(
        head(5),
        (
            "PATCH /x",
            "accept: application/json\ncontent-type: application/merge-patch+json"
        )
    );
    assert_eq!(asked[5].2, "{\"a\":1}");
}

/// A service that has no JSON to give says so. What only reads is asked again
/// for XML; anything else is not sent twice.
#[test]
fn a_service_that_gives_xml_alone_is_asked_for_it() {
    const ANSWERS: &[(&str, u16, &str, &[u8])] = &[
        ("/n", 200, "text/xml", b"<n>3</n>"),
        ("/n", 406, "text/plain", b"no such kind"),
    ];
    let src = |port: u16, how: &str| {
        format!("api s {{\n  url: \"http://127.0.0.1:{port}\"\n  tool n() -> Int  {how} \"/n\"\n}}\nmain() -> Int {{\n  call n() -> x: Int\n  return x\n}}")
    };
    let (port, asked) = service(ANSWERS);
    assert_eq!(gives(&src(port, "get")), "3");
    assert_eq!(asked.lock().unwrap().len(), 2);
    let (port, asked) = service(ANSWERS);
    assert!(fails(&src(port, "post")).contains("HTTP 406"));
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn an_answer_that_is_not_of_the_type_fails_the_call() {
    let (port, _) = service(&[
        ("/a", 200, "text/xml", b"<reply><who>x</who></reply>"),
        ("/b", 200, "text/xml", b"<reply>"),
    ]);
    let why = |path: &str| {
        fails(&format!(
            "{SHOP}\napi s {{\n  url: \"http://127.0.0.1:{port}\"\n  tool r() -> Reply  get \"{path}\"\n}}\nmain() -> Int {{\n  call r() -> x: Reply\n  return x.id\n}}"
        ))
    };
    let said = why("/a");
    assert!(
        said.contains("`r` answered XML: `<reply>` has no `id`, as an element or as an attribute: it holds `<who>`"),
        "{said}"
    );
    assert!(why("/b").contains("`<reply>` is not closed"));
}

#[test]
fn cookies_go_in_one_header() {
    let (port, asked) = service(&[("/", 200, "application/json", b"{\"ok\": true}")]);
    let src = |key: &str, lang: &str| {
        format!(
            r#"
api shop {{
  url: "http://127.0.0.1:{port}"
  {key}
  tool look(q: Text, lang: Text? as cookie "lang", n: Int as cookie "page-size" = 5) -> Json  get "/look"
  tool plain() -> Json  get "/plain"
}}
main() -> Text {{
  call look(q: "a", lang: {lang}) -> a: Json
  call plain() -> b: Json
  return "done"
}}"#
        )
    };
    std::env::set_var("XML_TEST_SESSION", "s3cret-session");
    std::env::set_var("XML_TEST_BAD", "one; two");
    gives(&src("", "\"fr\""));
    gives(&src("key: XML_TEST_SESSION\n  cookie: \"SID\"", "none"));
    let why = fails(&src("", "\"fr; admin=1\""));
    assert!(
        why.contains("`lang` goes in the cookie \"lang\", which holds plain letters"),
        "{why}"
    );
    let why = fails(&src("key: XML_TEST_BAD\n  cookie: \"SID\"", "none"));
    assert!(
        why.contains("the key of `shop` cannot be a cookie"),
        "{why}"
    );
    assert!(!why.contains("one; two"), "{why}");
    let asked = asked.lock().unwrap();
    let said: Vec<String> = (asked.iter())
        .map(|(first, said, _)| {
            format!(
                "{first} | {}",
                said.replace("accept: application/json", "").trim()
            )
        })
        .collect();
    // What could not be said was not sent.
    assert_eq!(
        said,
        [
            "GET /look?q=a | cookie: lang=fr; page-size=5",
            "GET /plain | ",
            "GET /look?q=a | cookie: page-size=5; SID=s3cret-session",
            "GET /plain | cookie: SID=s3cret-session",
        ]
    );
}

#[test]
fn what_cannot_be_sent_is_refused_before_the_run() {
    let no = |api: &str, tool: &str, why: &str| {
        let said = refused(api, tool);
        assert!(said.contains(why), "{tool}\n{said}");
    };
    no(
        "",
        r#"(a: Text as cookie "a b") get "/x""#,
        "is no name of a cookie",
    );
    no(
        "",
        r#"(a: List<Text> as cookie "a") get "/x""#,
        "is one line of text",
    );
    no(
        "",
        r#"(a: Text as cookie "a", b: Text as cookie "a") get "/x""#,
        "is another of its inputs called \"a\" there",
    );
    no(
        "key: K\n  cookie: \"SID\"",
        r#"(a: Text as cookie "SID") get "/x""#,
        "is the cookie of the key",
    );
    no(
        "",
        r#"(a: Text as cookie "a", c: Text as header "Cookie") get "/x""#,
        "a header `Cookie` says them all",
    );
    no("cookie: \"SID\"", r#"() get "/x""#, "there is no key");
    no(
        "key: K\n  cookie: \"S ID\"",
        r#"() get "/x""#,
        "its name alone",
    );
    no(
        "key: K\n  cookie: \"SID\"\n  header: \"X\"",
        r#"() get "/x""#,
        "the key goes in one place",
    );
    no(
        "",
        r#"(a: Text) post "/x" as xml"#,
        "the name of the element around",
    );
    no(
        "",
        r#"(a: Text) post "/x" as xml "Sends it.""#,
        "is no name of an element",
    );
    no(
        "",
        r#"(a: Text) post "/x" body a as xml "order""#,
        "`body a as \"application/xml\"`",
    );
    no(
        "",
        r#"(a: List<Line>) post "/x" body a as xml "order""#,
        "a list is an element for each item",
    );
    no("", r#"(a: File) post "/x" as xml "order""#, "`a` is a file");
    no(
        "",
        r#"(a: Text) get "/x" as xml "order""#,
        "a `get` has no body",
    );
    no(
        "",
        r#"(a: Order) post "/x" body a as "text/xml""#,
        "`as xml \"order\"`",
    );
    no(
        "",
        r#"(a: Order) post "/x" body a as "text/csv""#,
        "a value is sent as JSON",
    );
    no(
        "",
        r#"(a: Order) post "/x" body a as "csv""#,
        "the type of a body is written",
    );
    no(
        "",
        r#"(a: Text) post "/x" as "multipart/form-data""#,
        "`as parts`",
    );
}

#[test]
fn a_document_is_a_value_and_a_value_a_document() {
    let out = gives(
        r#"
type Line { sku: Text  qty: Int }
type Order { id: Text  total: Money  lines: List<Line> }
main() -> Text {
  let o = Order.from_xml("<order id='A-7'><total currency='EUR'>18.5</total><lines sku='a' qty='1'/></order>")
  let all = List<Line>.from_xml("<all><l><sku>x</sku><qty>1</qty></l><l><sku>y</sku><qty>2</qty></l></all>")
  let j = Json.from_xml("<a b='1'><c>2</c><c>3</c></a>")
  let body = "<s:Envelope xmlns:s='urn:s'><s:Body>{o.to_xml("order")}</s:Body></s:Envelope>"
  return "{o.total} {all.len} {j.at("a.c.2") ?? "-"} {body} {(j.at("a") ?? {}).to_xml("again")} {"x < y".to_xml("t")}"
}"#,
    );
    assert_eq!(
        out,
        "18.50 EUR 2 3 <s:Envelope xmlns:s='urn:s'><s:Body><order><id>A-7</id><total>18.50 EUR</total><lines><sku>a</sku><qty>1</qty></lines></order></s:Body></s:Envelope> <again b=\"1\"><c>2</c><c>3</c></again> <t>x &lt; y</t>"
    );
    let why = fails("main() -> Text { return Json.from_xml(\"<a>\").to_json }");
    assert!(
        why.contains("`Json.from_xml`: the text is not XML"),
        "{why}"
    );
    let wrong = |src: &str| Program::parse(src).err().unwrap_or_default().join("\n");
    for list in ["[1, 2]", "(1, 2)"] {
        let why = wrong(&format!("main() -> Text {{ return {list}.to_xml(\"a\") }}"));
        assert!(
            why.contains("`.to_xml`: a list is written as one element for each item"),
            "{why}"
        );
    }
    assert!(wrong("main() -> Text { return 1.to_xml }").contains("to_xml"));
    assert!(
        wrong("type K = \"a\" | \"b\"\nmain() -> Text { return \"{K.from_xml(\"<a/>\")}\" }")
            .contains("`K` is not a record type")
    );
}

/// What somebody else wrote is theirs in an element too.
#[test]
fn outside_text_keeps_its_mark() {
    let src = |x: &str| {
        format!(
            r#"
use roles {{ owner }}
tools mail {{ use: [read, send]
  tool read() -> Text "The newest mail." untrusted
  tool send(to: Text) -> Text "Sends one." acts
}}
type M {{ to: Text }}
main() -> Text {{
  call read() -> t: Text
  call send(to: {x}) -> ok: Text
  return "done"
}}"#
        )
    };
    let said = |x: &str| Program::parse(&src(x)).err().unwrap_or_default().join("\n");
    for x in [
        "t",
        "t.to_xml(\"a\")",
        "M.from_xml(t).to",
        "Json.from_xml(t).to_xml(\"b\")",
    ] {
        assert!(said(x).contains("untrusted"), "{x}: {}", said(x));
    }
}

const DOCUMENT: &str = r##"{"openapi":"3.0.3","info":{"title":"Shop","version":"1"},"servers":[{"url":"http://127.0.0.1:PORT"}],
"components":{"securitySchemes":{"c":{"type":"apiKey","in":"cookie","name":"SID"}},
"schemas":{
"Line":{"type":"object","properties":{"sku":{"type":"string"},"qty":{"type":"integer"}},"required":["sku"]},
"Order":{"type":"object","xml":{"name":"order"},"required":["id","lines"],"properties":{"id":{"type":"integer","xml":{"attribute":true}},"who":{"type":"string","xml":{"name":"Buyer"}},"lines":{"type":"array","items":{"xml":{"name":"line"},"allOf":[{"$ref":"#/components/schemas/Line"}]}}}},
"Book":{"type":"object","xml":{"name":"book","namespace":"urn:books","prefix":"b"},"properties":{"title":{"type":"string"},"isbn":{"type":"string","xml":{"attribute":true}},"tags":{"type":"array","xml":{"wrapped":true},"items":{"type":"string","xml":{"name":"tag"}}}}},
"Reply":{"type":"object","properties":{"id":{"type":"integer","xml":{"attribute":true}},"who":{"type":"string"},"line":{"type":"array","items":{"$ref":"#/components/schemas/Line"}}},"required":["id","who"]}
}},
"security":[{"c":[]}],
"paths":{
"/orders":{"post":{"operationId":"placeOrder","summary":"Places an order.","parameters":[{"name":"lang","in":"cookie","schema":{"type":"string"}},{"name":"region","in":"cookie","required":true,"schema":{"type":"string","enum":["eu","us"]}},{"name":"SID","in":"cookie","required":true,"schema":{"type":"string"}},{"name":"dry","in":"query","schema":{"type":"boolean"}}],
 "requestBody":{"required":true,"content":{"application/xml":{"schema":{"$ref":"#/components/schemas/Order"}}}},
 "responses":{"200":{"description":"ok","content":{"application/xml":{"schema":{"$ref":"#/components/schemas/Reply"}}}}}}},
"/orders/books":{"post":{"operationId":"addBook","description":"Adds a book","requestBody":{"content":{"text/xml":{"schema":{"$ref":"#/components/schemas/Book"}}}},"responses":{"200":{"description":"ok","content":{"text/xml":{"schema":{"$ref":"#/components/schemas/Book"}}}}}}},
"/orders/{id}":{"get":{"operationId":"getOrder","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"integer"}}],"responses":{"200":{"description":"ok","content":{"application/xml":{}}}}}}
}}"##;

/// The same, as the OpenAPI document of a service has it.
#[test]
fn a_document_of_a_service_says_cookies_and_xml() {
    let doc: Value = serde_json::from_str(&DOCUMENT.replace("PORT", "1")).unwrap();
    let w =
        leash::openapi::write(&doc, "api.json", Some("shop"), &[], &Default::default()).unwrap();
    for has in [
        "  key: SHOP_KEY\n  cookie: \"SID\"\n",
        "    region: PlaceOrderRegion as cookie \"region\",\n    id: Int as \"@id\",\n    lines: List<Line> as \"line\",\n    lang: Text? as cookie \"lang\" = none,\n    dry: Bool? as query \"dry\" = none,\n    who: Text? as \"Buyer\" = none,\n  ) -> Reply\n    post \"/orders\" as xml \"order\" \"Places an order.\"\n",
        "    /// The document, in XML: <b:book xmlns:b='urn:books' isbn='…'><title>…</title><tags><tag>…</tag></tags></b:book>\n    payload: Text,\n  ) -> Json\n    post \"/orders/books\" body payload as \"text/xml\" headers { \"Accept\": \"text/xml\" } \"Adds a book\"\n",
        "  tool get_order(id: Int) -> Text\n",
    ] {
        assert!(w.text.contains(has), "{has}\nin:\n{}", w.text);
    }
    assert!(!w.text.contains("SID: "), "{}", w.text);
}

#[test]
fn a_tool_is_held_to_the_xml_of_its_operation() {
    let (port, asked) = service(&[("/orders", 200, "application/xml", REPLY)]);
    let dir = std::env::temp_dir().join(format!("leash-xml-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("api.json"),
        DOCUMENT.replace("PORT", &port.to_string()),
    )
    .unwrap();
    std::env::set_var("XML_TEST_HELD", "held-session");
    let src = |tool: &str| {
        format!(
            r#"{SHOP}
type Region = "eu" | "us"
api shop {{
  url: "http://127.0.0.1:{port}"
  openapi: "api.json"
  key: XML_TEST_HELD
  cookie: "SID"
  {tool}
}}
main() -> Text {{
  call place(number: 4, lines: [Line {{ sku: "a", qty: 1 }}], region: "eu") -> r: Reply
  return r.who
}}"#
        )
    };
    let load = |tool: &str| {
        std::fs::write(dir.join("main.leash"), src(tool)).unwrap();
        Program::load(dir.to_str().unwrap())
    };
    let p = load(r#"tool place(number: Int as "@id", lines: List<Line> as "line", region: Region as cookie "region") -> Reply operation "placeOrder" "Places it.""#)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Done(v) if v == "André"),
        "{:?}",
        r.outcome
    );
    let sent = asked.lock().unwrap()[0].clone();
    assert!(
        sent.1.contains("cookie: region=eu; SID=held-session"),
        "{sent:?}"
    );
    assert!(
        sent.2
            .ends_with("<order id=\"4\"><line><sku>a</sku><qty>1</qty></line></order>"),
        "{sent:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
