//! A tool of an MCP server whose address, headers and arguments differ from
//! call to call (SPEC §3): the parts of its `url`, `as header "X-Run"`,
//! `body args`, and an address the server gave, read as it is.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

fn why(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => String::new(),
        Err(all) => all.join("\n"),
    }
}

/// Each request: its path, its headers in small letters, its body.
type Heard = Arc<Mutex<Vec<(String, String, Value)>>>;

/// Two generations of servers at one door: whatever is under `/old/` is
/// greeted and gives a session for each path, the rest keeps nothing.
fn servers() -> (String, Heard) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", door.local_addr().unwrap().port());
    let heard: Heard = Arc::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        for mut stream in door.incoming().flatten() {
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let (mut path, mut heads, mut size) = (String::new(), String::new(), 0);
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) < 3 {
                    break;
                }
                if path.is_empty() {
                    path = h.split(' ').nth(1).unwrap_or("").to_string();
                    continue;
                }
                let h = h.to_ascii_lowercase();
                if let Some(v) = h.strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap_or(0);
                }
                heads.push_str(&h);
            }
            let mut body = vec![0; size];
            let _ = r.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock()
                .unwrap()
                .push((path.clone(), heads.clone(), body.clone()));
            let of = path.rsplit('/').next().unwrap_or("").to_string();
            let old = path.starts_with("/old/");
            let mut session = String::new();
            let (code, mut v) = match body["method"].as_str().unwrap_or("") {
                "server/discover" if old => {
                    (400, json!({"error": {"code": -32600, "message": "no"}}))
                }
                "server/discover" => (
                    200,
                    json!({"result": {"supportedVersions": ["2026-07-28"]}}),
                ),
                "initialize" => {
                    session = format!("mcp-session-id: s-{of}\r\n");
                    (
                        200,
                        json!({"result": {"protocolVersion": "2025-06-18", "capabilities": {}}}),
                    )
                }
                "notifications/initialized" => (202, json!({})),
                _ if old && !heads.contains(&format!("mcp-session-id: s-{of}\r\n")) => (
                    404,
                    json!({"error": {"code": -32001, "message": "no such session"}}),
                ),
                "resources/list" => (
                    200,
                    json!({"result": {"resources": [
                    {"uri": "docs://team a/plan?x=1#top", "name": "bad"},
                    {"uri": "docs://team/plan%20B.md?v=2", "name": "plan"}]}}),
                ),
                "resources/read" => (
                    200,
                    json!({"result": {"contents": [
                    {"uri": body["params"]["uri"], "text": format!("at {}", body["params"]["uri"].as_str().unwrap())}]}}),
                ),
                "prompts/get" => (
                    200,
                    json!({"result": {"messages": [
                    {"role": "user", "content": {"type": "text", "text": format!("{of} {}", body["params"]["arguments"])}}]}}),
                ),
                _ => (
                    200,
                    json!({"result": {"content": [
                    {"type": "text", "text": format!("{of} {}", body["params"]["arguments"])}]}}),
                ),
            };
            v["jsonrpc"] = json!("2.0");
            v["id"] = body["id"].clone();
            let text = v.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {code} X\r\n{session}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (url, heard)
}

fn runs(src: &str, inputs: Value) -> Outcome {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let dir = std::env::temp_dir().join(format!("leash-places-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    static NTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NTH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let journal = dir.join(format!("{nth}.jsonl"));
    Engine::live(&p)
        .journal(&journal.to_string_lossy())
        .run(None, &inputs, &json!({}), "owner")
        .unwrap()
        .outcome
}

fn said(o: Outcome) -> String {
    match o {
        Outcome::Done(v) => v.as_str().unwrap().to_string(),
        other => panic!("{other:?}"),
    }
}

fn failed(o: Outcome) -> String {
    match o {
        Outcome::Failed(why) => why,
        other => panic!("{other:?}"),
    }
}

const DESK: &str = r#"use roles { owner }
type Lang = "en" | "fr"
type Hello { name: Text  loud: Bool? }
tools desk {
  url: "AT/{team}/mcp-{lang}"
  headers { "X-App": "leash" }
  tool greet(team: Text, lang: Lang, name: Text, note: Text? = none, trace: Text? as header "X-Trace" = none) -> Text reads "Greets."
  tool whole(team: Text, lang: Lang, given: Hello, more: Map<Text, Text> as headers) -> Text reads body given "Greets."
  tool ask(team: Text, lang: Lang, topic: Text, trace: Text as header "X-Trace") -> Text prompt "ask" "A prompt."
  tool any(team: Text, lang: Lang, given: Map<Text, Int>) -> Text prompt "any" body given "Another."
}
"#;

#[test]
fn the_call_says_at_which_address_and_with_which_headers() {
    let (url, heard) = servers();
    let src = DESK.replace("AT", &url)
        + r#"main(nth: Text = "r-7") -> Text { access { run: [owner] }
  call greet(team: "a b", lang: "fr", name: "Ann", trace: nth) -> a: Text
  call greet(team: "north", lang: "en", name: "Bo") -> b: Text
  call whole(team: "north", lang: "en", given: Hello { name: "Cy" }, more: { "X-Run": nth }) -> c: Text
  call ask(team: "south", lang: "en", topic: "tax", trace: "t") -> d: Text
  call any(team: "south", lang: "fr", given: { n: 3 }) -> e: Text
  return "{a}|{b}|{c}|{d}|{e}"
}"#;
    assert_eq!(
        said(runs(&src, json!({}))),
        r#"mcp-fr {"name":"Ann"}|mcp-en {"name":"Bo"}|mcp-en {"name":"Cy"}|mcp-en {"topic":"tax"}|mcp-fr {"n":"3"}"#
    );
    let heard = heard.lock().unwrap();
    let calls: Vec<_> = (heard.iter())
        .filter(|(_, _, b)| b["method"] != "server/discover")
        .collect();
    let paths: Vec<&str> = calls.iter().map(|(p, _, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/a%20b/mcp-fr",
            "/north/mcp-en",
            "/north/mcp-en",
            "/south/mcp-en",
            "/south/mcp-fr"
        ]
    );
    assert!(calls.iter().all(|(_, h, _)| h.contains("x-app: leash")));
    assert!(calls[0].1.contains("x-trace: r-7\r\n"), "{}", calls[0].1);
    assert!(!calls[1].1.contains("x-trace"), "{}", calls[1].1);
    assert!(calls[2].1.contains("x-run: r-7\r\n"), "{}", calls[2].1);
    assert!(calls[3].1.contains("x-trace: t\r\n"), "{}", calls[3].1);
}

/// A server that greets keeps a session: each address has its own, and it is
/// gone on with when the program comes back to it.
#[test]
fn each_address_is_a_server_of_its_own() {
    let (url, heard) = servers();
    let src = format!(
        r#"use roles {{ owner }}
tools old {{ url: "{url}/old/{{shop}}"  tool hey(shop: Text, n: Int as header "X-N") -> Text reads "Hey." }}
main() -> Text {{ access {{ run: [owner] }}
  let all = for s in ["a", "b", "a", "b", "a"] {{ call hey(shop: s, n: 1) -> t: Text  yield t }}
  parallel {{ call hey(shop: "a", n: 2) -> x: Text  call hey(shop: "c", n: 2) -> y: Text }}
  return all.join(",") + x + y
}}"#
    );
    assert_eq!(
        said(runs(&src, json!({}))),
        "a {},b {},a {},b {},a {}a {}c {}"
    );
    let heard = heard.lock().unwrap();
    let greeted = |shop: &str| {
        let one = |(p, _, b): &&(String, String, Value)| {
            p == &format!("/old/{shop}") && b["method"] == "initialize"
        };
        heard.iter().filter(one).count()
    };
    assert_eq!((greeted("a"), greeted("b"), greeted("c")), (1, 1, 1));
}

#[test]
fn an_address_a_server_lists_is_read_as_it_is() {
    let (url, heard) = servers();
    let src = format!(
        r#"use roles {{ owner }}
type Entry {{ uri: Text  name: Text }}
tools lib {{ url: "{url}/mcp"
  tool entries() -> List<Entry> list "resources" "What there is."
  tool entry(uri: Text) -> Text resource "{{+uri}}" "One of them."
}}
main(which: Text = "") -> Text {{ access {{ run: [owner] }}
  call entries() -> all: List<Entry>
  let plan = all.find(e => e.name == "plan")?.uri ?? "x"
  call entry(uri: which.or(plan)) -> t: Text
  return t
}}"#
    );
    assert_eq!(
        said(runs(&src, json!({}))),
        "at docs://team/plan%20B.md?v=2"
    );
    let reads = || {
        let all = heard.lock().unwrap();
        all.iter()
            .filter(|(_, _, b)| b["method"] == "resources/read")
            .count()
    };
    let sent = reads();
    for (which, what) in [
        ("docs://team a/plan", "holds a space or a line break"),
        ("no address", "begins with no scheme"),
        ("docs://a/../../secret", "climbs with `..`"),
    ] {
        let why = failed(runs(&src, json!({"which": which})));
        assert!(why.contains(what), "{which}: {why}");
    }
    assert_eq!(reads(), sent, "nothing of that is sent");
}

#[test]
fn what_cannot_be_is_said_before_anything_runs() {
    let set = |body: &str| {
        why(&format!(
            "use roles {{ owner }}\ntype P {{ a: Int }}\ntools s {{\n{body}\n}}\nmain() {{ say \"x\" }}\n"
        ))
    };
    let at = "url: \"https://{shop}.desk.example/mcp\"";
    let one = "url: \"https://desk.example/mcp\"";
    for (body, what) in [
        (format!("{at}\ntool hey(name: Text) -> Text reads \"x\""), "`{shop}` is in the address of its server, and it has no such input"),
        (format!("{at}\nuse: [hey]"), "`{shop}` in its `url` is an input of each of its tools"),
        (format!("{at}\nuse: all"), "there is no one server to ask"),
        ("url: \"https://{shop}.com/mcp\"\ntool hey(shop: Text) -> Text reads \"x\"".into(), "goes on with a domain"),
        (format!("{at}\ntool hey(shop: Text as header \"X-Shop\") -> Text reads \"x\""), "and nowhere else"),
        (format!("{at}\ntool hey(shop: Text) -> Text resource \"docs://{{shop}}\" \"x\""), "in the address of its server already"),
        (format!("{one}\ntool hey(a: Text as query \"a\") -> Text reads \"x\""), "is sent to its server under its own name"),
        (format!("{one}\ntool hey(a: Text as \"b\") -> Text reads \"x\""), "is sent to its server under its own name"),
        (format!("{one}\ntool hey(a: Text as header \"Mcp-Session-Id\") -> Text reads \"x\""), "is a header the engine writes"),
        (format!("{one}\nheaders {{ \"X-A\": \"1\" }}\ntool hey(a: Text as header \"x-a\") -> Text reads \"x\""), "says in every request already"),
        (format!("{one}\ntool hey(a: P as header \"x-a\") -> Text reads \"x\""), "is one line of text"),
        ("command: \"npx\"\ntool hey(a: Text as header \"x-a\") -> Text reads \"x\"".into(), "has no `url`"),
        (format!("{one}\ntool hey(a: P) -> Text reads body b \"x\""), "it has no input `b`"),
        (format!("{one}\ntool hey(a: Text) -> Text reads body a \"x\""), "`a` has no fields"),
        (format!("{one}\ntool hey(a: P, b: Int) -> Text reads body a \"x\""), "`b` has no place beside it"),
        (format!("{one}\ntool hey(a: P) -> Text resource \"docs://x\" body a \"x\""), "is given nothing"),
        (format!("{one}\ntool hey(a: Text) -> Text resource \"{{a}}\" \"x\""), "is one input whole (`{+uri}`)"),
        ("url: \"desk/{shop}\"\ntool hey(shop: Text) -> Text reads \"x\"".into(), "or a part of the address"),
    ] {
        let got = set(&body);
        assert!(got.contains(what), "{body}\n--- not `{what}`, but\n{got}");
    }
    let good = "tool hey(a: P, b: Int as header \"x-b\") -> Text reads body a \"x\"";
    assert_eq!(set(&format!("{one}\n{good}")), "");
    assert_eq!(
        set("command: \"npx\"\ntool hey(a: P) -> Text reads body a \"x\""),
        ""
    );
}

/// Where a key goes along, the program says to which host: not an agent, nor
/// a text from outside.
#[test]
fn the_program_says_to_which_host_the_key_goes() {
    let src = |tools: &str, main: &str| {
        why(&format!(
            "use roles {{ owner }}\ntools desk {{\n  url: \"https://{{shop}}.desk.example/mcp\"\n  key: DESK_KEY\n  \
             tool find(shop: Text, name: Text) -> Text reads \"Finds.\"\n}}\n\
             agent a {{ provider: anthropic  model: \"claude-haiku-5-5\" }}\n\
             main(shop: Text, said: Text untrusted) -> Text {{\n  \
             task look -> t: Text {{ by: a  tools: [{tools}]  goal: \"Who?\"  ensure t.words < 20 else \"short\" }}\n  {main}\n  return t\n}}\n"
        ))
    };
    assert_eq!(src("find(shop: shop)", ""), "");
    let got = src("find", "");
    assert!(
        got.contains("offers `find`, whose `shop` says to which host"),
        "{got}"
    );
    for (tools, main) in [
        ("find(shop: said)", ""),
        (
            "find(shop: shop)",
            "call find(shop: said, name: \"x\") -> o: Text",
        ),
    ] {
        let got = src(tools, main);
        assert!(
            got.contains("says to which host the key of its server goes"),
            "{got}"
        );
    }
}

/// The policy's `egress` is held to at each call.
#[test]
fn the_policy_says_where_the_calls_may_go() {
    let (url, heard) = servers();
    let port = url.rsplit(':').next().unwrap();
    let src = format!(
        "use roles {{ owner }}\npolicy {{ egress allow [\"a.localhost\"] }}\n\
         tools desk {{ url: \"http://{{shop}}.localhost:{port}/mcp\"  tool hey(shop: Text) -> Text reads \"Hey.\" }}\n\
         main(shop: Text) -> Text {{ access {{ run: [owner] }} call hey(shop: shop) -> t: Text return t }}"
    );
    let why = failed(runs(&src, json!({"shop": "b"})));
    assert!(
        why.contains("egress") && why.contains("b.localhost"),
        "{why}"
    );
    let why = failed(runs(&src, json!({"shop": "a.evil"})));
    assert!(why.contains("egress"), "{why}");
    let any = src.replace("a.localhost\"]", "*.localhost\"]");
    let why = failed(runs(&any, json!({"shop": "a.evil"})));
    assert!(why.contains("`shop` is a part of the host"), "{why}");
    assert!(heard.lock().unwrap().is_empty());
}
