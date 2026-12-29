//! What the seventh outside check found (compare/published): what a service, a
//! model or a browser does that a program has to live with. Each is played
//! against a server of this test's own.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-outside-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    for (at, text) in files {
        let p = d.join(at);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

fn leash(dir: &Path, args: &[&str], vars: &[(&str, &str)]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(dir).env("K", "k");
    c.env_remove("LEASH_TRACE");
    c.envs(vars.iter().copied());
    c.output().unwrap()
}

fn said(o: &Output) -> String {
    let both = [&o.stdout[..], &o.stderr[..]].concat();
    String::from_utf8_lossy(&both).to_string()
}

/// One request, as it came.
#[derive(Clone, Debug)]
struct Asked {
    path: String,
    head: String,
    body: Value,
}

/// What is answered: a status, a type, the text, and whether the connection
/// is closed as if in the middle of it.
type Answer = (u16, &'static str, String);

struct Service {
    url: String,
    got: Arc<Mutex<Vec<Asked>>>,
}

impl Service {
    fn asked(&self) -> Vec<Asked> {
        self.got.lock().unwrap().clone()
    }
}

/// A service of this test's own: `says` is given how many it answered before,
/// and the request.
fn service(says: impl Fn(usize, &Asked) -> Answer + Send + 'static) -> Service {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let got = Arc::new(Mutex::new(vec![]));
    let seen = got.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let mut conn = conn.unwrap();
            let mut r = BufReader::new(conn.try_clone().unwrap());
            let mut head = String::new();
            while r.read_line(&mut head).unwrap_or(0) > 2 {}
            let len = head.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                (k.eq_ignore_ascii_case("content-length")).then(|| v.trim().parse().ok())?
            });
            let mut body = vec![0; len.unwrap_or(0)];
            let _ = r.read_exact(&mut body);
            let asked = Asked {
                path: head.split(' ').nth(1).unwrap_or("").to_string(),
                head: head.to_lowercase(),
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            };
            let before = seen.lock().unwrap().len();
            seen.lock().unwrap().push(asked.clone());
            let (code, kind, text) = says(before, &asked);
            let _ = write!(
                conn,
                "HTTP/1.1 {code} X\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n{text}"
            );
        }
    });
    Service { url, got }
}

/// A turn of a model that speaks as Anthropic's do.
fn turn(content: Value, stop: &str) -> Answer {
    let text = json!({"content": content, "stop_reason": stop,
        "usage": {"input_tokens": 1, "output_tokens": 1}});
    (200, "application/json", text.to_string())
}

fn calls(name: &str, input: Value) -> Answer {
    turn(
        json!([{"type": "tool_use", "id": "t1", "name": name, "input": input}]),
        "tool_use",
    )
}

fn events(all: &[Value], end: &str) -> Answer {
    let mut text = String::new();
    for e in all {
        let kind = e["type"].as_str().unwrap_or("x");
        text.push_str(&format!("event: {kind}\ndata: {e}\n\n"));
    }
    (200, "text/event-stream", text + end)
}

const STORY: &str = r#"
use roles { owner }
agent o { provider: openai    model: "m" key: K url: "@/v1" }
agent a { provider: anthropic model: "m" key: K url: "@" }
workflow by_openai() -> Text {
  agent: o
  task tell -> story: Text { prompt: "Tell a story" ensure story.exists }
  return story
}
workflow by_anthropic() -> Text {
  agent: a
  task tell -> story: Text { prompt: "Tell a story" ensure story.exists }
  return story
}
"#;

/// The connection breaks after the first word. Nobody said that this was
/// all, so half a story is no story: it is asked for again.
#[test]
fn an_answer_that_breaks_off_is_no_answer() {
    let openai = service(|before, _| {
        let piece = |t: &str| json!({"choices": [{"delta": {"content": t}}]});
        match before {
            0 => events(&[piece("Once ")], ""),
            _ => events(&[piece("Once "), piece("upon a time.")], "data: [DONE]\n\n"),
        }
    });
    let anthropic = service(|before, _| {
        let piece = |t: &str| json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}});
        let mut all = vec![
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            piece("Once "),
        ];
        if before > 0 {
            all.push(piece("upon a time."));
            all.push(json!({"type": "content_block_stop", "index": 0}));
            all.push(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}}));
            all.push(json!({"type": "message_stop"}));
        }
        events(&all, "")
    });
    for (w, s) in [("by_openai", &openai), ("by_anthropic", &anthropic)] {
        let dir = folder(w, &[("main.leash", &STORY.replace('@', &s.url))]);
        let out = leash(&dir, &["run", ".", w, "--stream", "yes"], &[]);
        let text = said(&out);
        assert!(text.contains("\"Once upon a time.\""), "{text}");
        assert_eq!(s.asked().len(), 2, "{text}");
    }
    // The words alone, and no list of tools that is `null`.
    let sent = &anthropic.asked()[0].body;
    assert!(sent.get("tools").is_none(), "{sent}");
}

#[test]
fn an_agent_says_how_often_its_model_is_asked_again() {
    let s = service(|_, _| (529, "application/json", "{}".into()));
    let src = STORY
        .replace('@', &s.url)
        .replace("model: \"m\" key: K", "model: \"m\" key: K tries: 1")
        .replace(
            "story.exists }",
            "story.exists on fail { notify owner \"No story\" abort } }",
        );
    let dir = folder("tries", &[("main.leash", &src)]);
    let out = leash(&dir, &["run", ".", "by_anthropic"], &[]);
    assert!(!out.status.success());
    assert_eq!(s.asked().len(), 1, "{}", said(&out));
    refused(
        "use roles { owner }\nagent a { provider: anthropic model: \"m\" key: K tries: 0 }\nmain() -> Int { return 1 }",
        "tries",
    );
}

const FOUND: &str = r#"
use roles { owner }
agent a { provider: anthropic model: "m" key: K url: "@" }
api web {
  url: "@"
  headers { "Accept": "application/vnd.web+json" }
  tool search(query: Text, most: Int = 5, topic: Text?) -> Json reads post "/search" "Searches the web"
  tool comment(body: Text) -> Json once post "/comments" "Comments"
}
workflow look() -> Text {
  agent: a
  task find -> said: Text { goal: "Find it" tools: [search] ensure said.exists }
  return said
}
workflow told() -> Text {
  agent: a
  task say -> said: Text { goal: "Say it" tools: [comment] requires: [comment] ensure said.exists }
  return said
}
workflow direct() -> Json {
  call search(query: "fox", topic: none) -> found: Json
  return found
}
test "a call that leaves out what has a default is that call" {
  run direct()
  tool search returns { ok: true }
  expect called search(query: "fox", most: 5)
}
"#;

/// Models leave out what they have no value for. What may be `none` is, and
/// what has a default is that.
#[test]
fn what_a_model_leaves_out_is_what_the_tool_says_it_is() {
    let s = service(|_, a| match a.path.as_str() {
        "/search" => (200, "application/json", "{\"ok\":true}".into()),
        _ => match a.body["messages"].as_array().map_or(0, Vec::len) {
            0 | 1 => calls("search", json!({"query": "foxes"})),
            _ => calls("submit", json!({"said": "Foxes."})),
        },
    });
    let dir = folder("left_out", &[("main.leash", &FOUND.replace('@', &s.url))]);
    let out = leash(&dir, &["run", ".", "look"], &[]);
    assert!(said(&out).contains("\"Foxes.\""), "{}", said(&out));
    let all = s.asked();
    let sent = all.iter().find(|a| a.path == "/search").unwrap();
    assert_eq!(sent.body["query"], "foxes");
    assert_eq!(sent.body["most"], 5);
    assert!(
        sent.head.contains("accept: application/vnd.web+json"),
        "{}",
        sent.head
    );
    // The model is told which it may leave out, and what they are then.
    let tool = &all[0].body["tools"][0]["input_schema"];
    assert_eq!(tool["properties"]["most"]["default"], 5, "{tool}");
    assert!(!tool["required"].to_string().contains("most"), "{tool}");
    let played = leash(&dir, &["test", "."], &[]);
    assert!(played.status.success(), "{}", said(&played));
    refused(
        &FOUND
            .replace("most: Int = 5", "most: Int = \"five\"")
            .replace('@', "https://web.example.com"),
        "the default of `most`",
    );
}

/// A service that says no did nothing: a call that must not be made twice is
/// not in doubt, and the agent hears why.
#[test]
fn a_call_that_was_refused_is_not_sent_again_and_the_agent_is_told() {
    let s = service(|_, a| match a.path.as_str() {
        "/comments" => (
            403,
            "application/json",
            "{\"message\":\"not yours\"}".into(),
        ),
        _ => calls("comment", json!({"body": "x"})),
    });
    let dir = folder("refused", &[("main.leash", &FOUND.replace('@', &s.url))]);
    leash(&dir, &["run", ".", "told"], &[]);
    let all = s.asked();
    let second = all.iter().filter(|a| a.path != "/comments").nth(1).unwrap();
    let words = second.body["messages"].to_string();
    assert!(words.contains("`comment` failed (HTTP 403)."), "{words}");
    assert!(!words.contains("not yours"), "{words}");
}

/// What an agent gave cannot be sent: no request goes out, and it is told
/// why, for the words are the engine's. The program has a code for it.
#[test]
fn a_call_that_cannot_be_sent_says_why() {
    let s = service(|n, a| match a.path.as_str() {
        "/v1/messages" | "/messages" => match n {
            0 => calls("send", json!({"note": "scan.pdf", "to": "Ana"})),
            1 => calls("tell", json!({"to": "Ana\nBo"})),
            _ => calls("submit", json!({"said": "It was not sent."})),
        },
        _ => (200, "application/json", "{\"ok\":true}".into()),
    });
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "m" key: K url: "@" }
api post {
  url: "@"
  tool send(note: File, to: Text as header "X-To") -> Json once post "/send" as parts "Sends a file"
  tool tell(to: Text as header "X-To") -> Json once post "/send" "Tells somebody"
}
workflow told() -> Text {
  agent: a
  task say -> said: Text { goal: "Send it" tools: [send, tell] ensure said.exists }
  return said
}
workflow direct() -> Text {
  got = try {
    call send(note: "scan.pdf", to: "Ana") -> ok: Json
    yield "sent"
  } on fail { skip }
  return got ?? "no: {work(got).failure?.code}"
}
"#;
    let dir = folder("unsent", &[("main.leash", &src.replace('@', &s.url))]);
    let out = leash(&dir, &["run", ".", "told"], &[]);
    assert!(said(&out).contains("It was not sent."), "{}", said(&out));
    let all = s.asked();
    assert!(all.iter().all(|a| a.path != "/send"), "a request went out");
    let words = all.last().unwrap().body["messages"].to_string();
    for one in [
        "`send` was not sent: scan.pdf is not there: a file that is sent is a file here",
        "`tell` was not sent: `to` goes in the header \\\"X-To\\\"",
    ] {
        assert!(words.contains(one), "no {one:?} in {words}");
    }
    let out = leash(&dir, &["run", ".", "direct"], &[]);
    assert!(said(&out).contains("no: not_sent"), "{}", said(&out));
}

#[test]
fn a_test_says_a_status_as_the_service_would_and_every_answer_is_used() {
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "m" key: K }
api stock { url: "https://stock.example.com" key: K  tool stock(id: Int) -> Int reads get "/{id}" "How many" }
workflow ask() -> Text? {
  agent: a
  task answer -> said: Text? {
    goal: "Answer"
    ensure said.exists
    on fail transient { skip }
  }
  return said
}
workflow count() -> Int {
  call stock(id: 1) -> n: Int
  return n
}
test "a model that is busy" {
  run ask()
  task answer fails "529 busy"
  expect result == none
}
test "one answer too many" {
  run count()
  tool stock returns 3 then returns 2
  expect result == 3
}
"#;
    let dir = folder("scripted", &[("main.leash", src)]);
    let text = said(&leash(&dir, &["test", "."], &[]));
    assert!(text.contains("ok    a model that is busy"), "{text}");
    assert!(text.contains("FAIL  one answer too many"), "{text}");
    assert!(
        text.contains(
            "`tool stock` has 2 answers in turn (`then`), and the last was never asked for"
        ),
        "{text}"
    );
}

#[test]
fn a_program_of_the_machine_is_given_the_variables_it_is_named() {
    let src = r#"
use roles { owner }
tools machine { allow: [python3] env: [OUTSIDE_TOKEN] @ }
fn given(name: Text) -> List<Text> { ["-c", "import os, sys; v = os.environ.get(sys.argv[1]); print(v) if v else sys.exit(1)", name] }
workflow token() -> Text { call python3(args: given("OUTSIDE_TOKEN")) -> t: Text  return t.trim }
workflow secret() -> Text { call python3(args: given("OUTSIDE_OTHER")) -> t: Text  return t }
workflow far(at: Text) -> Text { call python3(args: ["-c", "import sys; print(open(sys.argv[1]).read())", at]) -> t: Text  return t }
"#;
    let far = folder("far_away", &[("note.txt", "over here")]).join("note.txt");
    let far = far.to_string_lossy().to_string();
    let inside = folder("inside", &[("main.leash", &src.replace('@', ""))]);
    let any = folder("any", &[("main.leash", &src.replace('@', "paths: any"))]);
    let vars = [
        ("OUTSIDE_TOKEN", "t0k-of-the-shop"),
        ("OUTSIDE_OTHER", "hidden"),
    ];
    let out = said(&leash(&inside, &["run", ".", "token"], &vars));
    // It reached the program; what it said of it is not shown.
    assert!(out.contains("tool.returned       ok"), "{out}");
    let record = out.split("-- done").next().unwrap();
    assert!(
        !record.contains("t0k-of") && record.contains("[secret:OUTSIDE_TOKEN]"),
        "{out}"
    );
    let none = said(&leash(&inside, &["run", ".", "secret"], &vars));
    assert!(
        !none.contains("hidden") && none.contains("ended with code 1 and printed nothing"),
        "{none}"
    );
    let unset = said(&leash(&inside, &["run", ".", "token"], &[]));
    assert!(unset.contains("OUTSIDE_TOKEN"), "{unset}");
    let at = format!("at={far}");
    let no = said(&leash(&inside, &["run", ".", "far", &at], &vars));
    assert!(
        no.contains("paths: any") && !no.contains("over here"),
        "{no}"
    );
    let yes = said(&leash(&any, &["run", ".", "far", &at], &vars));
    assert!(yes.contains("over here"), "{yes}");
}

#[test]
fn a_folder_that_is_missing_is_said_to_be() {
    let src = "use roles { owner }\ntools machine { allow: [ls] root: \"work\" }\nmain() -> Text { call ls(args: []) -> t: Text  return t }";
    let dir = folder("no_root", &[("main.leash", src)]);
    let text = said(&leash(&dir, &["run", "."], &[]));
    assert!(text.contains("the folder it runs in (`root`)"), "{text}");
}

#[test]
fn a_run_is_begun_with_a_text_alone_and_its_status_lists_its_calls() {
    let src = r#"
use roles { owner }
use tools { make_dir }
main(question: Text) -> Text {
  call make_dir(path: "kept") -> made: Text
  return "You asked: {question}"
}
workflow two(a: Text, b: Text) -> Text { return "{a}{b}" }
"#;
    let dir = folder("alone", &[("main.leash", src)]);
    let out = said(&leash(
        &dir,
        &["run", ".", "why is it red?", "--journal", "r.jsonl"],
        &[],
    ));
    assert!(out.contains("You asked: why is it red?"), "{out}");
    let status = said(&leash(&dir, &["status", "r.jsonl", "."], &[]));
    assert!(status.contains("made"), "{status}");
    let two = leash(&dir, &["run", ".", "two", "why is it red?"], &[]);
    assert!(!two.status.success(), "{}", said(&two));
}

#[test]
fn a_run_with_no_journal_is_traced_and_a_variable_says_where_to() {
    let s = service(|_, _| (200, "application/json", "{}".into()));
    let dir = folder(
        "traced",
        &[(
            "main.leash",
            "use roles { owner }\nmain() -> Int { return 1 }",
        )],
    );
    leash(&dir, &["run", ".", "--trace", &s.url], &[]);
    assert_eq!(s.asked().len(), 1);
    assert_eq!(s.asked()[0].path, "/v1/traces");
    leash(&dir, &["run", "."], &[("LEASH_TRACE", &s.url)]);
    assert_eq!(s.asked().len(), 2);
    leash(
        &dir,
        &["run", ".", "--trace", "no"],
        &[("LEASH_TRACE", &s.url)],
    );
    assert_eq!(s.asked().len(), 2);
}

#[test]
fn what_is_drawn_may_be_missing_and_a_file_of_the_program_has_two_names() {
    let paint = |out: &str, fail: &str| {
        format!(
            "use roles {{ owner }}\nagent p {{ provider: openai does: text_to_image model: \"m\" key: K }}\nmain() -> Text {{\n  agent: p\n  task paint -> picture: {out} {{ prompt: \"a fox\" ensure picture.exists {fail} }}\n  return \"x\"\n}}"
        )
    };
    Program::parse(&paint("Image?", "on fail { skip }")).unwrap();
    refused(&paint("Image?", ""), "it hands in a picture");
    let src = "use roles { owner }\nuse tools { move_file, make_dir }\nworkflow put(at: Text) -> Text {\n  call move_file(from: at, to: \"kept.txt\") -> moved: Text\n  return moved\n}";
    let dir = folder(
        "two_names",
        &[("main.leash", src), ("a.txt", "a"), ("b.txt", "b")],
    );
    let whole = leash::real::path(&dir).unwrap().join("a.txt");
    let out = leash(
        &dir,
        &["run", ".", "put", &format!("at={}", whole.display())],
        &[],
    );
    assert!(out.status.success(), "{}", said(&out));
    assert!(dir.join("kept.txt").exists());
    // Outside is outside, by whichever name.
    for at in ["/etc/hostname", "../two_names/b.txt"] {
        let out = leash(&dir, &["run", ".", "put", &format!("at={at}")], &[]);
        assert!(
            said(&out).contains("outside the program's directory"),
            "{}",
            said(&out)
        );
    }
}

// ---- served ----

struct Served {
    child: Child,
    url: String,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(dir: &Path, vars: &[(&str, &str)]) -> Served {
    let port = support_port::free_port();
    let child = Command::new(BIN)
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    Served {
        child,
        url: format!("http://127.0.0.1:{port}"),
    }
}

fn ask(
    method: &str,
    url: &str,
    heads: &[(&str, &str)],
    body: &[u8],
) -> (u16, String, ureq::Response) {
    let mut req = ureq::request(method, url);
    for (k, v) in heads {
        req = req.set(k, v);
    }
    let r = match req.send_bytes(body) {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let mut head = String::from("HTTP/1.1 200 OK\r\n");
    for h in r.headers_names() {
        head.push_str(&format!("{h}: {}\r\n", r.header(&h).unwrap_or("")));
    }
    let code = r.status();
    let text = r.into_string().unwrap_or_default();
    (code, text, (head + "\r\n").parse().unwrap())
}

const PAGES: &str = r#"
use roles { visitor, owner }
import "chat.js" as chat
import "page.html" as page(title: Text)
type Event { type: Text }
signal came: Event
webhook "/meta" from header "X-Hub-Signature-256" key META_SECRET as visitor {
  verify: META_WORD
  on "message" e: Event emit came(e)
}
workflow front() -> Text {
  route get "/" as visitor { open: yes  reply: html  scripts: [chat] }
  return page(title: "Hi")
}
workflow script() -> HttpReply {
  route get "/chat.v2.js" as visitor { open: yes  reply: text }
  return HttpReply { status: 200  body: chat  type: "text/javascript" }
}
workflow said(words: Text) -> Text {
  route post "/said" as visitor { open: yes  reply: text }
  return words.upper
}
workflow sent(name: Text, note: File) -> Text {
  route post "/sent" as visitor { open: yes  reply: text }
  return "{name}: {note}"
}
workflow odd() -> HttpReply {
  route get "/odd" as visitor { open: yes  reply: text }
  return HttpReply { status: 200  body: "x"  type: "text" }
}
"#;

#[test]
fn a_page_runs_the_programs_own_scripts_and_no_other() {
    let html = "<!doctype html><body><h1>{title}</h1><script>bad()</script></body>";
    let files = [
        ("main.leash", PAGES),
        ("chat.js", "go();\n"),
        ("page.html", html),
    ];
    let s = serve(
        &folder("pages", &files),
        &[("META_SECRET", "s"), ("META_WORD", "w0rd")],
    );
    let (code, text, r) = ask("GET", &s.url, &[], &[]);
    assert_eq!(code, 200, "{text}");
    assert!(text.ends_with("<script>go();</script></body>"), "{text}");
    let rule = r.header("content-security-policy").unwrap();
    use sha2::Digest;
    let sum = leash::endpoint::base64(&sha2::Sha256::digest("go();"));
    assert!(
        rule.contains(&format!("script-src 'sha256-{sum}';")),
        "{rule}"
    );
    assert!(rule.contains("connect-src 'self'"), "{rule}");
    assert!(!rule.contains("script-src 'unsafe"), "{rule}");
    // Its script calls the program back; a page of another site does not, nor
    // one that has pointed a name of its own at this machine.
    let post = |heads: &[(&str, &str)]| {
        let mut all = vec![("content-type", "application/json")];
        all.extend_from_slice(heads);
        ask(
            "POST",
            &format!("{}/said", s.url),
            &all,
            b"{\"words\":\"hi\"}",
        )
    };
    assert_eq!(post(&[("origin", &s.url)]).1, "HI");
    assert_eq!(post(&[("origin", "https://evil.example")]).0, 403);
    let rebound = [("origin", "http://evil.example"), ("host", "evil.example")];
    assert_eq!(post(&rebound).0, 403);
    // An address like that of a file, and an answer of a type of its own.
    let (_, text, r) = ask("GET", &format!("{}/chat.v2.js", s.url), &[], &[]);
    assert_eq!(text, "go();");
    assert_eq!(
        r.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(ask("GET", &format!("{}/odd", s.url), &[], &[]).0, 500);

    // A form sent in parts, as a browser sends one that has a file.
    let form = "--b\r\ncontent-disposition: form-data; name=\"name\"\r\n\r\nAna\r\n--b\r\ncontent-disposition: form-data; name=\"note\"; filename=\"n.txt\"\r\ncontent-type: text/plain\r\n\r\nhello\r\n--b--\r\n";
    let kind = [("content-type", "multipart/form-data; boundary=b")];
    let (code, text, _) = ask("POST", &format!("{}/sent", s.url), &kind, form.as_bytes());
    // A file is named by where it is kept.
    assert!(
        code == 200 && text.starts_with("Ana: ") && text.ends_with(".txt"),
        "{text}"
    );
    let kept = text.trim_start_matches("Ana: ");
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "hello");

    // Meta asks first whether the address is ours.
    let meta = |word: &str| {
        let to = format!(
            "{}/meta?hub.mode=subscribe&hub.verify_token={word}&hub.challenge=4217",
            s.url
        );
        ask("GET", &to, &[], &[])
    };
    let (code, text, _) = meta("w0rd");
    assert_eq!((code, text.as_str()), (200, "4217"));
    assert_eq!(meta("wrong").0, 403);
}

#[test]
fn a_script_that_would_not_run_is_said() {
    let html = "<h1>{title}</h1><script>bad()</script>";
    let make = |name: &str, src: &str, js: &str| {
        folder(
            name,
            &[("main.leash", src), ("chat.js", js), ("page.html", html)],
        )
    };
    let check = |dir: PathBuf| said(&leash(&dir, &["check", "."], &[]));
    let none = make("none", &PAGES.replace("\"chat.js\"", "\"none.js\""), "go()");
    let none = check(none);
    assert!(none.contains("none.js"), "{none}");
    let closed = check(make("closed", PAGES, "x = '</script>'"));
    assert!(closed.contains("write it `<\\/script`"), "{closed}");
    let text = PAGES.replace("reply: html  scripts", "reply: text  scripts");
    let not_a_page = check(make("not_a_page", &text, "go()"));
    assert!(not_a_page.contains("runs in a page"), "{not_a_page}");
    let gone = check(make("gone", &PAGES.replace("[chat]", "[chart]"), "go()"));
    assert!(
        gone.contains("`scripts: chart` names no imported text"),
        "{gone}"
    );
    // In the page itself, no browser runs it.
    let dir = make("idle", PAGES, "go()");
    let idle = said(&leash(&dir, &["analyze", "."], &[]));
    assert!(idle.contains("idle-script"), "{idle}");
    // A brace of a style is said where it is written.
    let css = [
        (
            "main.leash",
            "use roles { owner }\nimport \"p.html\" as p(x: Text)\nmain() -> Text { return p(x: \"a\") }",
        ),
        ("p.html", "<p>{x}</p>\n<style>p { color: red; }</style>"),
    ];
    let style = check(folder("style", &css));
    assert!(style.contains("p.html:2"), "{style}");
}

/// What `leash test` says went wrong with a program, or nothing.
fn failing(src: &str) -> String {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    let all = all.iter().flat_map(|r| r.failures.clone());
    all.collect::<Vec<_>>().join("\n")
}

fn accepted(src: &str) {
    if let Err(e) = Program::parse(src) {
        panic!("{}\n{src}", e.join("\n"));
    }
}

#[test]
fn a_run_is_known_by_the_id_its_spawn_gave() {
    let src = r#"
use roles { owner }
workflow job(n: Int) -> Text { one per "j"  wait 3s  return "job {n}" }
main() -> Text {
  spawn job(n: 1) -> id
  wait 500ms
  let by_id = job.status(id)
  let by_name = job.status("j")
  cancel job("j") "make room" -> stopped
  spawn job(n: 2) -> second
  wait 6s
  let s = job.status(second)
  return "{by_id.state} {by_name.state} {stopped} {first(id, second)} {s.result ?? ""}"
}
fn first(a: Text, b: Text) -> Bool = a == b
"#;
    let dir = folder("by_id", &[("main.leash", src)]);
    let text = said(&leash(&dir, &["run", ".", "--runs", "r"], &[]));
    assert!(
        text.contains("\"running running true false job 2\""),
        "{text}"
    );
}

#[test]
fn a_test_says_how_the_run_that_takes_anothers_place_goes() {
    let src = r#"
use roles { owner }
workflow job() -> Text { one per "j"  wait 5s  return "done" }
main() -> Text {
  cancel job("j") "make room" -> stopped
  spawn job() -> id
  repeat up to 20 until !s.alive untold {
    let s = job.status(id)
    if s.alive { wait 1s }
  }
  let e = job.status(id)
  return "{e.state} {e.result ?? ""}"
}
test "the first is stopped, and the second goes on" {
  given job("j") running
  given job("j") done after 3s returns "yes"
  run main() as owner
  expect result == "done yes"
}
"#;
    assert_eq!(failing(src), "");
    // One that says nothing of it, and a loop without end: the test ends.
    let endless = src
        .replace(
            "  given job(\"j\") running\n  given job(\"j\") done after 3s returns \"yes\"\n",
            "",
        )
        .replace("repeat up to 20 until", "repeat until");
    let why = failing(&endless);
    assert!(
        why.contains("the run is not over") && why.contains("given job("),
        "{why}"
    );
}

#[test]
fn a_run_that_was_refused_says_why_wherever_it_is_asked() {
    let src = r#"
use roles { owner }
main(why: Text) -> Text { say "hello"  return why }
test "a" { run main() as owner  expect said "hello" }
test "b" { run main() as owner  expect failed "no" }
"#;
    let said = failing(src);
    assert_eq!(said.matches("input `why` is missing").count(), 2, "{said}");
}

/// One address that is not there says nothing of the others.
#[test]
fn a_dead_address_does_not_take_the_others_with_it() {
    let alive = service(|_, _| (200, "text/plain", "here".into()));
    let src = r#"
use roles { owner }
policy { egress allow ["127.0.0.1"] }
api hosts { tries: 1
  tool ask_host(to: Url) -> Text  get "{to}" "Asks a host" }
main(dead: Url, alive: Url) -> Text {
  call ask_host(to: alive) -> first: Text? { on fail { skip } }
  call ask_host(to: dead) -> second: Text? { on fail { skip } }
  call ask_host(to: alive) -> third: Text? { on fail { skip } }
  return "{first ?? "no"} {second ?? "no"} {third ?? "no"}"
}
"#;
    let dir = folder("dead", &[("main.leash", src)]);
    let at = format!("alive={}", alive.url);
    let out = leash(&dir, &["run", ".", "dead=http://127.0.0.1:1/", &at], &[]);
    assert!(said(&out).contains("\"here no here\""), "{}", said(&out));
}

/// A page that has moved is followed, as far as the program may go.
#[test]
fn an_address_that_has_moved_is_followed_within_the_rules() {
    let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", s.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in s.incoming() {
            let mut conn = conn.unwrap();
            let mut r = BufReader::new(conn.try_clone().unwrap());
            let mut head = String::new();
            while r.read_line(&mut head).unwrap_or(0) > 2 {}
            let path = head.split(' ').nth(1).unwrap_or("");
            let answer = match path {
                "/old" => "302 Found\r\nlocation: /new\r\ncontent-length: 0",
                "/away" => {
                    "302 Found\r\nlocation: https://elsewhere.example/x\r\ncontent-length: 0"
                }
                "/round" => "302 Found\r\nlocation: /round\r\ncontent-length: 0",
                _ => "200 OK\r\ncontent-type: text/plain\r\ncontent-length: 5",
            };
            let body = if answer.starts_with("200") {
                "moved"
            } else {
                ""
            };
            let _ = write!(conn, "HTTP/1.1 {answer}\r\nconnection: close\r\n\r\n{body}");
        }
    });
    let src = r#"
use roles { owner }
policy { egress allow ["127.0.0.1"] }
api web { tries: 1
  tool page(to: Url) -> Text untrusted get "{to}" "A page" }
main(to: Url) -> Text {
  call page(to: to) -> text: Text? { on fail { skip } }
  return "{text ?? "none"}: {work(text).failed ?? ""}"
}
"#;
    let dir = folder("moved", &[("main.leash", src)]);
    let read = |path: &str| said(&leash(&dir, &["run", ".", &format!("to={url}{path}")], &[]));
    assert!(read("/old").contains("\"moved: \""), "{}", read("/old"));
    let away = read("/away");
    assert!(
        away.contains("\"none: ") && away.contains("elsewhere.example"),
        "{away}"
    );
    let round = read("/round");
    assert!(round.contains("\"none: "), "{round}");
}

/// With programs that every Unix has.
#[cfg(unix)]
#[test]
fn a_program_of_the_machine_that_says_no_has_failed() {
    let src = r#"
use roles { owner }
tools machine { allow: [false, test, grep] }
main() -> Text {
  call false(args: []) -> a: Text? { on fail { skip } }
  call test(args: ["-f", "none.txt"]) -> b: Text? { on fail { skip } }
  call grep(args: ["-c", "zzz", "none.md"]) -> c: Text? { on fail { skip } }
  call grep(args: ["zzzz", "none.md"]) -> d: Text? { on fail { skip } }
  return "{a ?? "no"} {b ?? "no"} {c?.trim ?? "no"} {d ?? "no"}: {work(b).failed ?? ""}"
}
"#;
    let dir = folder("says_no", &[("main.leash", src), ("none.md", "x")]);
    let text = said(&leash(&dir, &["run", "."], &[]));
    assert!(text.contains("no no 0 : "), "{text}");
    assert!(
        text.contains("ended with code 1 and printed nothing"),
        "{text}"
    );
}

#[test]
fn a_field_keeps_its_mark_however_deep_it_is() {
    let of = |field: &str| {
        format!(
            r#"
use roles {{ owner, chat }}
type T {{ body: Text untrusted }}
type I {{ from: Text, t: T? }}
type A {{ i: I }} type B {{ a: List<A> }} type C {{ b: B }} type D {{ c: C }}
signal upd: D
webhook "/w" from header "X-Sig" key SEC as chat {{ on any d: D emit upd(d) }}
api g {{ url: "https://g.example"
  tool send(to: Text) -> Text once post "/s" "Send." }}
workflow main(d: D) -> Text {{
  on signal upd as chat
  access {{ run: [chat, owner] decide: [owner] }}
  call send(to: d.c.b.a.at(1).i.{field}) -> x: Text
  return x
}}
"#
        )
    };
    accepted(&of("from"));
    refused(&of("t?.body ?? \"\""), "untrusted text");
}

/// A door that is open lets in what anyone wrote: said where it reaches what
/// acts, though the program marks nothing.
#[test]
fn an_open_door_to_a_tool_that_acts_is_said() {
    let src = |how: &str, mark: &str| {
        format!(
            r#"use roles {{ visitor, owner }}
api shop {{ url: "https://shop.example"
  tool wipe(path: Text) -> Text once post "/wipe" "Wipes." }}
workflow wipe_it(path: Text{mark}) -> Text {{
  expose "/wipe" as visitor {{ {how}  limit: 100 per hour }}
  access {{ run: [visitor]  decide: [owner] }}
  call wipe(path: path) -> x: Text
  return x
}}
"#
        )
    };
    let told = |src: &str| {
        let dir = folder("door", &[("main.leash", src)]);
        said(&leash(&dir, &["analyze", "."], &[]))
    };
    let open = told(&src("open: yes", ""));
    assert!(
        open.contains("warning[open-input]: `call wipe` acts, and its input `path`"),
        "{open}"
    );
    assert!(!told(&src("key: SHOP_KEY", "")).contains("open-input"));
    refused(&src("open: yes", " untrusted"), "untrusted text");
}

#[test]
fn small_things_the_third_reader_wrote_are_written_so() {
    // A block that gives nothing in one of its ways gives an optional.
    accepted(
        r#"
type R { a: Int }
lock l
workflow w(x: Bool) -> R? {
  r = hold l { if x { yield R { a: 1 } } else { yield none } }
  return r
}
"#,
    );
    // A choice is a part of an address.
    let film = r#"
use roles { owner }
type Which = "first" | "last"
api films { url: "@"
  tool frame(id: Text, which: Which) -> Text get "/films/{id}/{which}" "A frame" }
main(which: Which = "last") -> Text { call frame(id: "1", which: which) -> f: Text  return f }
"#;
    let s = service(|_, a| (200, "text/plain", a.path.clone()));
    let dir = folder("film", &[("main.leash", &film.replace('@', &s.url))]);
    let text = said(&leash(&dir, &["run", "."], &[]));
    assert!(text.contains("\"/films/1/last\""), "{text}");
    // An answer that is no text, where a text was said.
    let s = service(|_, _| (200, "image/png", "\u{1}\u{0}png".into()));
    let dir = folder("no_text", &[("main.leash", &film.replace('@', &s.url))]);
    let text = said(&leash(&dir, &["run", "."], &[]));
    assert!(text.contains("-> Image"), "{text}");
}

/// `--model` is of the runs a run begins as well.
#[test]
fn a_spawned_run_plays_on_the_model_its_beginner_was_given() {
    let s = service(|_, _| {
        let call = json!({"id": "c1", "type": "function",
            "function": {"name": "submit", "arguments": "{\"r\":\"from the stand-in\"}"}});
        let text = json!({"choices": [{"finish_reason": "tool_calls",
            "message": {"role": "assistant", "tool_calls": [call]}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1}});
        (200, "application/json", text.to_string())
    });
    let src = r#"
use roles { owner }
agent a { provider: openai  model: "m"  key: K  url: "http://127.0.0.1:1/v1" }
workflow job() -> Text { agent: a  task t -> r: Text { goal: "hi"  ensure r.exists }  return r }
main() -> Text {
  spawn job() -> id
  repeat up to 40 until !s.alive untold {
    let s = job.status(id)
    if s.alive { wait 250ms }
  }
  let s = job.status(id)
  return "{s.state}: {s.result ?? ""}"
}
"#;
    let dir = folder("on_model", &[("main.leash", src)]);
    let to = format!("{}/v1", s.url);
    let text = said(&leash(
        &dir,
        &["run", ".", "--model", &to, "--runs", "r"],
        &[],
    ));
    assert!(text.contains("\"done: from the stand-in\""), "{text}");
}

/// What a tool would have answered, had it been asked again: a mistake in a
/// test, or what the test is there to show.
#[test]
fn an_answer_kept_for_a_second_call_is_a_mistake_unless_the_calls_are_counted() {
    let src = |last: &str| {
        format!(
            r#"
use roles {{ owner }}
api bank {{
  url: "https://bank.example"
  tool charge(cents: Int) -> Text once post "/charges" "Charges."
}}
workflow main() -> Text {{
  call charge(cents: 5) -> got: Text? {{ on fail {{ skip }} }}
  return got ?? "nothing"
}}
test "declined" {{
  run main() as owner
  tool charge fails "422: declined" then returns "ok"
  {last}
  expect result == "nothing"
}}
"#
        )
    };
    let failures = |last: &str| {
        let p = Program::parse(&src(last)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test().remove(0).failures.join("\n")
    };
    let why = failures("");
    assert!(
        why.contains("never asked for") && why.contains("`expect called charge 1 time`"),
        "{why}"
    );
    assert_eq!(failures("expect called charge 1 time"), "");
}

/// A run that an earlier part of the test began stands as a later part says.
#[test]
fn a_later_run_of_a_test_says_how_the_one_before_it_stands() {
    let src = r#"
use roles { owner }
type State { n: Int }
workflow talk(id: Text) -> Text {
  one per id
  shows State
  show State { n: 1 }
  wait 1h
  return "over"
}
workflow begin(id: Text) -> Text {
  spawn talk(id: id) -> run
  return "begun"
}
workflow look(id: Text) -> Int {
  let s = talk.status(id)
  return s.shown?.n ?? 0
}
test "begun, then looked at twice" {
  run begin(id: "a") as owner
  expect begun talk
  given talk("a") running shows State { n: 4 }
  run look(id: "a") as owner
  expect result == 4
  given talk("a") running shows State { n: 7 }
  run look(id: "a") as owner
  expect result == 7
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = p.test().remove(0);
    assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
}

/// A step that fails each time a test plays it, and may be tried again any
/// number of times, ends the test with what to write, and not with the wait.
#[test]
fn a_test_does_not_try_for_ever() {
    let one = |fail: &str, says: &str| {
        let src = format!(
            r#"
use roles {{ owner }}
agent a {{ provider: openai  model: "m"  {fail} }}
main() -> Text {{
  task look -> s: Text {{ by: a  goal: "x"  ensure s.exists }}
  return s
}}
test "x" {{ run main() as owner  task look {says} }}
"#
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test().remove(0).failures
    };
    let plain = "on fail { retry 1000000  notify owner \"x\"  abort }";
    let kind = "on fail quota { retry 1000000 }  on fail { notify owner \"x\"  abort }";
    for (fail, says) in [(plain, "401 bad key"), (kind, "429 busy")] {
        let why = one(fail, &format!("fails \"{says}\"  expect failed")).join("\n");
        let wanted = "the test has tried `task look` 1000 times, it failed each time, and the program may try it again: say how long the test looks on";
        assert!(why.contains(wanted), "{why}");
        let why = one(
            fail,
            &format!("fails \"{says}\" then returns \"b\"  expect result == \"b\""),
        );
        assert!(why.is_empty(), "{why:?}");
    }
}

/// An agent that may take turns without end, and a script that never answers:
/// the test ends, and no `on fail` of the program takes that for a failure.
#[test]
fn a_test_of_an_agent_that_never_answers_is_ended() {
    let one = |most: &str, says: &str| {
        let src = format!(
            r#"
use roles {{ owner }}
tools t {{ url: T_URL  tool get(n: Int) -> Int reads "Gets." }}
agent a {{ provider: openai  model: "m"  max_turns: {most} }}
workflow w() -> Int {{
  access {{ run: [owner] }}
  x = try {{
    task look -> s: Int {{ by: a  goal: "Look."  tools: [get]  ensure s >= 0 }}
    yield s
  }} on fail {{ skip }}
  return x ?? 7
}}
test "x" {{ run w() as owner  task look {says}  tool get returns 1  expect result == 7 }}
"#
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test().remove(0).failures.join("\n")
    };
    for most in ["1000000", "9223372036854775807", "4294967296"] {
        let why = one(most, "calls get(n: 1)");
        let wanted = format!("the test has played 1000 turns of `a` in the task `look`, which has not answered: have it answer in the end (`calls ... then returns ...`), or let it take fewer turns (its `max_turns` is {most})");
        assert!(why.contains(&wanted), "{most}: {why}");
        let why = one(most, "calls get(n: 1) then returns 7");
        assert!(why.is_empty(), "{most}: {why}");
    }
    // One that runs out of the turns it has fails as it does in a run.
    let why = one("900", "calls get(n: 1)");
    assert!(why.is_empty(), "{why}");
}

/// What goes on for ever in a run ends in a test, and says what to write; no
/// `on fail` of the program takes that for a failure of its own.
#[test]
fn a_test_of_what_never_ends_is_ended() {
    let one = |steps: &str, policy: &str| {
        let src = format!(
            r#"
use roles {{ owner }}
tools t {{ url: T_URL  tool get() -> Int reads "Gets." }}
type Tick {{ n: Int }}
signal tick: Tick
policy {{ {policy} }}
workflow w() -> Int {{
  access {{ run: [owner] }}
  {steps}
  return 1
}}
test "x" {{ run w() as owner  tool get returns 1  expect result == 1 }}
"#
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test().remove(0).failures.join("\n")
    };
    let poll = "repeat until n == 2 { call get() -> n: Int }";
    let no_end = "the test has played 10000 rounds of `repeat until n == 2` and it is not over: under `limit rounds unlimited` a run would go on with it. If a test is to play more, the policy says how many (`limit rounds 100000`)";
    let why = one(poll, "limit rounds unlimited");
    assert!(why.contains(no_end), "{why}");
    let hidden = format!("x = try {{ {poll}  yield 1 }} on fail {{ skip }}");
    let why = one(&hidden, "limit rounds unlimited");
    assert!(why.contains(no_end), "{why}");
    let heard = "emit tick(Tick { n: 0 })
  listen timeout 7d { on signal tick -> s { emit tick(Tick { n: s.n + 1 }) } }";
    let why = one(heard, "limit rounds unlimited");
    assert!(
        why.contains("the test has played 10000 signals of `listen"),
        "{why}"
    );
    // A number is held to, and one that is reached is the run's own failure.
    let why = one(poll, "limit rounds 12000");
    assert!(why.contains("went 12000 rounds"), "{why}");
    let ends = "repeat until round == 9999 { call get() -> n: Int }";
    assert_eq!(one(ends, "limit rounds unlimited"), "");
}

/// What a run makes up is the same each time a test is played, in the runs
/// that come after the first too.
#[test]
fn ids_are_the_same_in_each_run_of_a_test() {
    let said = |before: usize| {
        let before = "run w() as owner  later 1h\n".repeat(before);
        let src = format!(
            r#"
use roles {{ owner }}
workflow w() -> Text {{
  access {{ run: [owner] }}
  let id = uuid()
  let its = run_id()
  return "{{id}} {{its}}"
}}
test "x" {{ {before} run w() as owner  expect result == "none" }}
"#
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let why = p.test().remove(0).failures.join("\n");
        let at = why.find("result is ").unwrap_or_else(|| panic!("{why}"));
        why[at..].to_string()
    };
    let play = || [0, 1, 2].map(said);
    let first = play();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert_eq!(first, play());
    assert!(first[0] != first[1] && first[1] != first[2], "{first:?}");
}

/// Many rounds cost what each of them costs: none reads all that the run has
/// recorded before it.
#[test]
fn a_long_loop_does_not_slow_down() {
    let steps = [
        "x = race { yield 1 } or { wait 1h  yield 0 }",
        "hold acc(i) { let x = i }",
        "remember items(\"k{i}\") { n: i }",
        "emit tick(Tick { n: i })  wait for signal tick where s.n == i timeout 1h -> s",
        "say \"{i}\"",
    ];
    for step in steps {
        let time = |rounds: usize| {
            let src = format!(
                r#"
use roles {{ owner }}
type Item {{ key: Text, n: Int }}
type Tick {{ n: Int }}
signal tick: Tick
memory items: Item by key
lock acc(n: Int)
workflow w(q: Int) -> Int {{
  access {{ run: [owner] }}
  repeat up to 5000 until i >= q {{ let i = round  {step} }}
  return 1
}}
test "x" {{ run w(q: {rounds}) as owner  expect result == 1 }}
"#
            );
            let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
            let at = std::time::Instant::now();
            assert_eq!(p.test().remove(0).failures, Vec::<String>::new());
            at.elapsed().as_secs_f64()
        };
        let (few, many) = (time(300).max(0.02), time(3000));
        // Ten times as many; the square of it would be a hundred.
        assert!(many < few * 60.0, "`{step}`: {few:.2}s, then {many:.2}s");
    }
}
