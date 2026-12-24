//! The web, as the engine's own tools: `fetch_page`, `web_search` and
//! `download_file`. Pages come from a server each test starts on this
//! machine, which the program's `egress allow` names; nothing else is
//! reached.

use leash::host::Host;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- helpers

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("the program was accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

/// What a request was: its method, its path (with its query), its headers in
/// lower case, its body.
#[derive(Clone, Debug)]
struct Asked {
    method: String,
    path: String,
    headers: String,
    body: String,
}

type Seen = Arc<Mutex<Vec<Asked>>>;
type Reply = (u16, Vec<(&'static str, String)>, Vec<u8>);

/// A server on this machine that answers each request as `answer` says, and
/// keeps what it was asked. Its address is `http://127.0.0.1:<port>`.
fn server(answer: impl Fn(&Asked, &str) -> Reply + Send + 'static) -> (String, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    let me = base.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let (mut length, mut headers) = (0, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                if line.trim().is_empty() {
                    break;
                }
                headers.push_str(&lower);
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let asked = Asked {
                method,
                path,
                headers,
                body: String::from_utf8_lossy(&body).into_owned(),
            };
            let (status, head, bytes) = answer(&asked, &me);
            sink.lock().unwrap().push(asked);
            let mut out = &stream;
            let mut text = format!(
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n",
                bytes.len()
            );
            for (k, v) in head {
                text.push_str(&format!("{k}: {v}\r\n"));
            }
            text.push_str("\r\n");
            let _ = out.write_all(text.as_bytes());
            let _ = out.write_all(&bytes);
        }
    });
    (base, seen)
}

fn html(body: &str) -> Reply {
    (
        200,
        vec![("content-type", "text/html; charset=utf-8".into())],
        body.as_bytes().to_vec(),
    )
}

/// A site: a page, a page that sends the request on, one that sends it on
/// forever, a JSON answer, a text, a picture, a page too large.
fn site() -> (String, Seen) {
    server(|a, me| match a.path.as_str() {
        "/page" => html(
            "<html><head><title>Docs</title><script>steal()</script></head><body>\
             <h2>Install</h2><p>Read <a href=\"/guide\">the guide</a> first.</p>\
             <ul><li>fast</li><li>small</li></ul>\
             <pre><code>leash test main.leash</code></pre></body></html>",
        ),
        "/moved" => (301, vec![("location", "/page".into())], vec![]),
        "/away" => (
            302,
            vec![("location", "http://localhost:9/x".into())],
            vec![],
        ),
        "/loop" => (302, vec![("location", format!("{me}/loop"))], vec![]),
        "/data.json" => (
            200,
            vec![("content-type", "application/json".into())],
            br#"{"a": [1, 2]}"#.to_vec(),
        ),
        "/notes.txt" => (
            200,
            vec![("content-type", "text/plain".into())],
            b"line one\nline two".to_vec(),
        ),
        "/cat.png" => (
            200,
            vec![("content-type", "image/png".into())],
            b"\x89PNG\r\n\x1a\n....".to_vec(),
        ),
        "/huge" => (
            200,
            vec![("content-type", "text/plain".into())],
            vec![b'x'; 10_000_001],
        ),
        "/gone" => (404, vec![], b"no".to_vec()),
        _ => (404, vec![], vec![]),
    })
}

/// A program that may reach this machine's 127.0.0.1, and no other host.
fn allowed(extra: &str) -> Program {
    parse(&format!(
        r#"
use tools {{ fetch_page, web_search, download_file }}
{extra}
policy {{ egress allow ["127.0.0.1"] }}
workflow main() -> Text {{ return "x" }}
"#
    ))
}

fn fetch(p: &Program, url: &str) -> Result<Value, String> {
    let mut host = leash::live::LiveHost::new(&p.file);
    host.tool("leash.fetch_page", &json!({ "url": url }))
}

// ---------------------------------------------------------------- fetch_page

#[test]
fn a_page_is_read_as_text_with_its_headings_lists_links_and_code() {
    let (base, seen) = site();
    let p = allowed("");
    let t = fetch(&p, &format!("{base}/page")).unwrap();
    let t = t.as_str().unwrap();
    assert!(t.contains("## Install"), "{t}");
    assert!(t.contains(&format!("the guide ({base}/guide)")), "{t}");
    assert!(t.contains("- fast\n- small"), "{t}");
    assert!(t.contains("```\nleash test main.leash\n```"), "{t}");
    assert!(!t.contains("steal"), "a script is no text: {t}");
    let asked = &seen.lock().unwrap()[0];
    assert_eq!(asked.method, "GET");
    assert!(
        asked.headers.contains("user-agent: leash/"),
        "{}",
        asked.headers
    );
}

#[test]
fn json_and_text_come_as_they_are_and_a_picture_is_refused() {
    let (base, _) = site();
    let p = allowed("");
    assert_eq!(
        fetch(&p, &format!("{base}/data.json")).unwrap(),
        json!(r#"{"a": [1, 2]}"#)
    );
    assert_eq!(
        fetch(&p, &format!("{base}/notes.txt")).unwrap(),
        json!("line one\nline two")
    );
    let why = fetch(&p, &format!("{base}/cat.png")).unwrap_err();
    assert!(
        why.contains("image/png") && why.contains("download_file"),
        "{why}"
    );
    let why = fetch(&p, &format!("{base}/gone")).unwrap_err();
    assert!(why.contains("404"), "{why}");
}

#[test]
fn a_redirect_is_followed_a_few_times_each_hop_held_to_the_policy() {
    let (base, seen) = site();
    let p = allowed("");
    let t = fetch(&p, &format!("{base}/moved")).unwrap();
    let t = t.as_str().unwrap();
    assert!(t.starts_with(&format!("(from {base}/page)")), "{t}");
    assert!(t.contains("## Install"), "{t}");
    // Sent on to a host the policy does not name: not followed.
    let why = fetch(&p, &format!("{base}/away")).unwrap_err();
    assert!(why.contains("egress") && why.contains("localhost"), "{why}");
    // Sent on forever: given up after a few.
    seen.lock().unwrap().clear();
    let why = fetch(&p, &format!("{base}/loop")).unwrap_err();
    assert!(why.contains("more than 5 times"), "{why}");
    assert_eq!(seen.lock().unwrap().len(), 6);
}

#[test]
fn a_page_too_large_is_refused() {
    let (base, _) = site();
    let why = fetch(&allowed(""), &format!("{base}/huge")).unwrap_err();
    assert!(why.contains("bytes"), "{why}");
}

#[test]
fn this_machine_is_reached_only_where_the_policy_names_it() {
    let (base, seen) = site();
    // No egress line at all: the open web, but not this machine.
    let open = parse(
        "use tools { fetch_page }\nagent a { provider: http url: \"http://a.invalid\" }\nworkflow main() -> Text { return \"x\" }\n",
    );
    let why = fetch(&open, &format!("{base}/page")).unwrap_err();
    assert!(why.contains("egress"), "{why}");
    // `*` is any host, and names none: still not this machine.
    let star = parse(
        "use tools { fetch_page }\npolicy { egress allow [\"*\"] }\nagent a { provider: http url: \"http://a.invalid\" }\nworkflow main() -> Text { return \"x\" }\n",
    );
    let why = fetch(&star, &format!("{base}/page")).unwrap_err();
    assert!(why.contains("egress"), "{why}");
    // Named, but `deny private` is the last word.
    let denied = allowed("policy { egress deny private }");
    let why = fetch(&denied, &format!("{base}/page")).unwrap_err();
    assert!(why.contains("private"), "{why}");
    // Schemes that are not the web.
    for url in ["file:///etc/passwd", "ftp://127.0.0.1/x"] {
        assert!(fetch(&allowed(""), url).is_err(), "{url}");
    }
    assert!(seen.lock().unwrap().is_empty(), "nothing was asked");
}

#[test]
fn a_call_is_on_the_journal_and_a_refused_one_is_denied_for_egress() {
    let (base, _) = site();
    let src = format!(
        r#"
use roles {{ owner }}
use tools {{ fetch_page }}
policy {{ egress allow ["127.0.0.1"] }}
workflow main() -> Text {{
  call fetch_page(url: "{base}/page") -> page: Text
  return page
}}
"#
    );
    let p = parse(&src);
    let j = journal("fetch");
    let out = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(
        matches!(&out, Outcome::Done(v) if v.as_str().unwrap().contains("## Install")),
        "{out:?}"
    );
    assert_eq!(of_kind(&j, "tool.called")[0]["tool"], "leash.fetch_page");
    // The same program, at an address of this machine it does not name.
    let p = parse(&src.replace("127.0.0.1:", "localhost:"));
    let j = journal("fetch-denied");
    let out = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(!matches!(out, Outcome::Done(_)), "{out:?}");
    let denied = of_kind(&j, "tool.denied");
    assert_eq!(denied[0]["reason"], "egress", "{denied:?}");
}

// ---------------------------------------------------------------- in a test

#[test]
fn in_a_test_the_web_answers_only_as_the_test_says() {
    let src = r##"
use roles { owner }
use tools { fetch_page, web_search }
workflow main() -> Text {
  call web_search(query: "leash language") -> found: Text
  call fetch_page(url: "https://leash.example/docs") -> page: Text
  return "{found} / {page}"
}
test "scripted" {
  run main()
  tool web_search returns "1. Leash\n   https://leash.example/docs"
  tool fetch_page returns "# Docs"
  expect result == "1. Leash\n   https://leash.example/docs / # Docs"
}
test "not scripted" {
  run main()
  tool web_search returns "nothing"
  expect done
}
"##;
    let reports = parse(src).test();
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    let why = reports[1].failures.join("\n");
    assert!(why.contains("fetch_page"), "{why}");
}

// ---------------------------------------------------------------- download_file

#[test]
fn a_file_is_downloaded_into_the_programs_directory_and_nowhere_else() {
    let (base, _) = site();
    let dir = std::env::temp_dir().join(format!("leash-web-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.leash");
    std::fs::write(
        &main,
        "use tools { download_file }\npolicy { egress allow [\"127.0.0.1\"] }\nworkflow main() -> Text { return \"x\" }\n",
    )
    .unwrap();
    let p = Program::load(main.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let mut host = leash::live::LiveHost::new(&p.file);
    let mut get = |url: String, path: &str| {
        host.tool("leash.download_file", &json!({"url": url, "path": path}))
    };
    let said = get(format!("{base}/notes.txt"), "in/notes.txt").unwrap();
    assert!(said.as_str().unwrap().contains("wrote 17 bytes"), "{said}");
    assert_eq!(
        std::fs::read_to_string(dir.join("in/notes.txt")).unwrap(),
        "line one\nline two"
    );
    for path in [
        "../x.txt",
        "/tmp/x.txt",
        "main.leash",
        ".env",
        ".git/config",
        "in",
    ] {
        assert!(
            get(format!("{base}/notes.txt"), path).is_err(),
            "{path} was written"
        );
    }
    assert_eq!(std::fs::read_to_string(&main).unwrap().lines().count(), 3);
}

#[test]
fn download_file_acts_and_fetch_page_answers_untrusted_text() {
    let p = allowed("");
    let c = |n: &str| p.file.contract(&format!("leash.{n}")).unwrap().clone();
    assert!(c("download_file").acts && !c("fetch_page").acts && !c("web_search").acts);
    assert!(
        c("fetch_page").untrusted && c("web_search").untrusted && !c("download_file").untrusted
    );
    // A task that reads a page is not handed a tool that acts on its word.
    let why = refused(
        r#"
use roles { owner }
use tools { fetch_page, download_file }
agent a { provider: anthropic model: "m" }
workflow main(topic: Text = "x") -> Text {
  agent: a
  return task "Read about {topic} and keep what it links to" {
    tools: [fetch_page, download_file]
    ensure answer.exists
  }
}
"#,
    );
    assert!(
        why.contains("leash.fetch_page") && why.contains("`leash.download_file`, which acts"),
        "{why}"
    );
}

// ---------------------------------------------------------------- web_search

fn search(p: &Program, q: &str) -> Result<Value, String> {
    let mut host = leash::live::LiveHost::new(&p.file);
    host.tool("leash.web_search", &json!({ "query": q }))
}

#[test]
fn a_searxng_service_is_asked_and_its_results_read() {
    let (base, seen) = server(|_, _| {
        (200, vec![("content-type", "application/json".into())], json!({"results": [
            {"title": "Leash", "url": "https://leash.example", "content": "A <b>workflow</b> language"},
            {"title": "Other", "url": "https://other.example", "content": ""}
        ]}).to_string().into_bytes())
    });
    let p = allowed(&format!(
        "web_search {{ url: \"{base}/search\"  protocol: searxng }}"
    ));
    let t = search(&p, "leash language").unwrap();
    assert_eq!(
        t,
        json!("1. Leash\n   https://leash.example\n   A workflow language\n\n2. Other\n   https://other.example")
    );
    let asked = &seen.lock().unwrap()[0];
    assert_eq!(asked.method, "GET");
    assert!(asked.path.starts_with("/search?"), "{}", asked.path);
    assert!(
        asked.path.contains("q=leash%20language") && asked.path.contains("format=json"),
        "{}",
        asked.path
    );
}

/// The sites a search answers from are asked of the service, and held to
/// whatever it sends back.
#[test]
fn a_search_answers_from_the_sites_the_program_lets_it() {
    let (base, seen) = server(|_, _| {
        (
            200,
            vec![("content-type", "application/json".into())],
            json!({"results": [
                {"title": "In", "url": "https://docs.leash.example/a", "content": ""},
                {"title": "Out", "url": "https://notleash.example/b", "content": ""},
                {"title": "Itself", "url": "https://Leash.example/", "content": ""}
            ]})
            .to_string()
            .into_bytes(),
        )
    });
    let with = |more: &str, protocol: &str| {
        let p = allowed(&format!(
            "web_search {{ url: \"{base}/search\"  protocol: {protocol}  {more} }}"
        ));
        let t = search(&p, "words").unwrap();
        let asked = seen.lock().unwrap().pop().unwrap();
        (t.as_str().unwrap().to_string(), asked)
    };
    let (t, asked) = with("allow: [\"leash.example\"]", "searxng");
    assert_eq!(
        t,
        "1. In\n   https://docs.leash.example/a\n\n2. Itself\n   https://Leash.example/"
    );
    assert!(
        asked.path.contains("q=words%20site%3Aleash.example"),
        "{}",
        asked.path
    );
    let (t, asked) = with("deny: [\"leash.example\"]", "searxng");
    assert_eq!(t, "1. Out\n   https://notleash.example/b");
    assert!(
        asked.path.contains("-site%3Aleash.example"),
        "{}",
        asked.path
    );
    let (t, asked) = with("allow: [\"a.example\", \"b.example\"]", "tavily");
    assert_eq!(t, "no results for \"words\"");
    let body: Value = serde_json::from_str(&asked.body).unwrap();
    assert_eq!(body["include_domains"], json!(["a.example", "b.example"]));
}

#[test]
fn a_brave_service_gets_its_key_in_its_own_header() {
    let (base, seen) = server(|_, _| {
        (
            200,
            vec![("content-type", "application/json".into())],
            json!({"type": "search", "web": {"results": [
                {"title": "Leash", "url": "https://leash.example", "description": "docs"}
            ]}})
            .to_string()
            .into_bytes(),
        )
    });
    std::env::set_var("WEB_TEST_BRAVE_KEY", "brave-s3cret");
    let p = allowed(&format!("web_search {{ url: \"{base}/res/v1/web/search\"  key: WEB_TEST_BRAVE_KEY  protocol: brave }}"));
    assert_eq!(
        search(&p, "leash").unwrap(),
        json!("1. Leash\n   https://leash.example\n   docs")
    );
    let asked = &seen.lock().unwrap()[0];
    assert!(
        asked.headers.contains("x-subscription-token: brave-s3cret"),
        "{}",
        asked.headers
    );
    assert!(asked.path.contains("count=8"), "{}", asked.path);
}

#[test]
fn a_tavily_service_is_sent_the_query_in_a_post() {
    let (base, seen) = server(|_, _| {
        (
            200,
            vec![("content-type", "application/json".into())],
            json!({"results": []}).to_string().into_bytes(),
        )
    });
    std::env::set_var("WEB_TEST_TAVILY_KEY", "tvly-s3cret");
    let p = allowed(&format!(
        "web_search {{ url: \"{base}/search\"  key: WEB_TEST_TAVILY_KEY  protocol: tavily }}"
    ));
    assert_eq!(
        search(&p, "nothing at all").unwrap(),
        json!("no results for \"nothing at all\"")
    );
    let asked = &seen.lock().unwrap()[0];
    assert_eq!(asked.method, "POST");
    assert!(
        asked.headers.contains("authorization: bearer tvly-s3cret"),
        "{}",
        asked.headers
    );
    let body: Value = serde_json::from_str(&asked.body).unwrap();
    assert_eq!(body, json!({"query": "nothing at all", "max_results": 8}));
}

#[test]
fn a_search_with_no_service_says_which_block_to_write() {
    let p = allowed("");
    let why = search(&p, "x").unwrap_err();
    assert!(
        why.contains("web_search {") && why.contains("protocol"),
        "{why}"
    );
}

#[test]
fn the_search_service_is_held_to_the_policy() {
    let (base, seen) = server(|_, _| (200, vec![], b"{}".to_vec()));
    let p = parse(
        r#"
use tools { web_search }
web_search { url: SEARCH_URL_OF_WEB_TEST  protocol: searxng }
policy { egress allow [search.example] }
workflow main() -> Text { return "x" }
"#,
    );
    std::env::set_var("SEARCH_URL_OF_WEB_TEST", format!("{base}/search"));
    let why = search(&p, "x").unwrap_err();
    assert!(why.contains("egress"), "{why}");
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_web_search_block_names_its_address_and_its_protocol() {
    let base = "use tools { web_search }\nworkflow main() -> Text { return \"x\" }\n";
    let none = format!("{base}web_search {{ protocol: brave }}");
    assert!(refused(&none).contains("a search service"));
    let unsaid = format!("{base}web_search {{ url: \"https://s.example\" }}");
    assert!(refused(&unsaid).contains("protocol: brave | searxng | tavily"));
    let odd = format!("{base}web_search {{ url: \"https://s.example\"  protocol: soap }}");
    assert!(refused(&odd).contains("`protocol` is"));
    let plain = format!("{base}web_search {{ url: \"http://s.example\"  protocol: searxng }}");
    assert!(refused(&plain).contains("https"));
    let tool =
        format!("{base}web_search {{ url: \"https://s.example\"  protocol: brave  model: \"m\" }}");
    assert!(refused(&tool).contains("holds `url`"));
    let walled = format!("{base}web_search {{ url: \"https://s.example\"  protocol: brave }}\npolicy {{ egress allow [other.example] }}");
    assert!(refused(&walled).contains("web_search is at https://s.example"));
    parse(&format!(
        "{base}web_search {{ url: \"https://s.example\"  key: K  protocol: brave  timeout: 20s }}"
    ));
}

#[test]
fn a_search_tool_the_program_declares_can_answer_web_search() {
    let (base, seen) = server(|_, _| {
        (
            200,
            vec![("content-type", "application/json".into())],
            json!("1. Leash\n   https://leash.example")
                .to_string()
                .into_bytes(),
        )
    });
    let p = allowed(&format!(
        "api finder {{\n  url: \"{base}\"\n  tool find(query: Text, count: Int?) -> Text  reads  post \"/find\"  \"Search the web.\"\n}}\nweb_search {{ tool: find }}"
    ));
    assert_eq!(
        search(&p, "leash").unwrap(),
        json!("1. Leash\n   https://leash.example")
    );
    let asked = &seen.lock().unwrap()[0];
    assert_eq!(asked.path, "/find");
    assert_eq!(
        serde_json::from_str::<Value>(&asked.body).unwrap(),
        json!({"query": "leash"})
    );
}

#[test]
fn a_search_tool_takes_a_query_and_stands_alone() {
    let base = "use tools { web_search }\napi finder {\n  url: \"https://f.example\"\n  tool find(query: Text) -> Text  reads  post \"/f\"  \"Find.\"\n  tool odd(words: Text) -> Text  reads  post \"/o\"  \"Odd.\"\n}\nworkflow main() -> Text { return \"x\" }\n";
    parse(&format!("{base}web_search {{ tool: find }}"));
    assert!(refused(&format!("{base}web_search {{ tool: odd }}")).contains("takes `query: Text`"));
    assert!(refused(&format!(
        "{base}web_search {{ tool: find  protocol: brave }}"
    ))
    .contains("its results come from one"));
    assert!(refused(&format!("{base}web_search {{ tool: nowhere }}")).contains("not declared"));
}

// ---------------------------------------------------------------- journals

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-web-j-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join(format!("{name}.jsonl"));
    let _ = std::fs::remove_file(&f);
    f.to_string_lossy().to_string()
}

fn of_kind(j: &str, kind: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["kind"] == kind)
        .map(|e| e["data"].clone())
        .collect()
}
