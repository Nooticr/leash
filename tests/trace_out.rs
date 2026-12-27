//! `leash serve --trace`: each span of a run is sent to the collector once,
//! while the run goes on, whatever the collector and the server go through.

mod support_port;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DESK: &str = r#"
use roles { owner }
workflow order(id: Text) -> Text {
  access { run: [owner]  watch: [owner]  decide: [owner] }
  wait 1s
  ask owner -> ok: Approval { label: "Send it?"  show: id }
  wait 1s
  return id
}
"#;

/// A collector: it is down (503) for as many requests as it is told, and
/// keeps the spans it was sent.
struct Collector {
    at: String,
    down: Arc<Mutex<usize>>,
    spans: Arc<Mutex<Vec<Value>>>,
    /// The log records it was sent.
    told: Arc<Mutex<Vec<Value>>>,
    asked: Arc<Mutex<usize>>,
    /// The `x-key` of each request.
    keys: Arc<Mutex<Vec<String>>>,
}

impl Collector {
    fn new(down: usize) -> Collector {
        let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", at.local_addr().unwrap());
        let (down, spans) = (Arc::new(Mutex::new(down)), Arc::new(Mutex::new(vec![])));
        let asked = Arc::new(Mutex::new(0));
        let (left, kept, count) = (down.clone(), spans.clone(), asked.clone());
        let keys = Arc::new(Mutex::new(vec![]));
        let held = keys.clone();
        let told: Arc<Mutex<Vec<Value>>> = Default::default();
        let heard = told.clone();
        std::thread::spawn(move || {
            for s in at.incoming().flatten() {
                let mut r = BufReader::new(&s);
                let (mut length, mut first) = (0, String::new());
                r.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if let Some(v) = line.strip_prefix("x-key:") {
                        held.lock().unwrap().push(v.trim().to_string());
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0u8; length];
                r.read_exact(&mut body).unwrap();
                let logs = first.starts_with("POST /v1/logs ");
                assert!(logs || first.starts_with("POST /v1/traces "), "{first}");
                *count.lock().unwrap() += 1;
                let mut left = left.lock().unwrap();
                let code = match *left {
                    0 => {
                        let v: Value = serde_json::from_slice(&body).unwrap();
                        // Several runs come in one request.
                        let (list, scopes, all, kept) = match logs {
                            true => ("resourceLogs", "scopeLogs", "logRecords", &heard),
                            false => ("resourceSpans", "scopeSpans", "spans", &kept),
                        };
                        for run in v[list].as_array().unwrap() {
                            let all = &run[scopes][0][all];
                            let all = all.as_array().unwrap().iter().cloned();
                            kept.lock().unwrap().extend(all);
                        }
                        200
                    }
                    _ => {
                        *left -= 1;
                        503
                    }
                };
                let mut out = &s;
                let _ = write!(
                    out,
                    "HTTP/1.1 {code} X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
                );
            }
        });
        Collector {
            at: url,
            down,
            spans,
            told,
            asked,
            keys,
        }
    }

    fn names(&self) -> Vec<String> {
        let all = self.spans.lock().unwrap();
        let mut names: Vec<String> = all
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_string())
            .collect();
        names.sort();
        names
    }

    fn until(&self, names: &[&str]) {
        let began = Instant::now();
        while self.names() != names {
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "{names:?} was awaited, and this came: {:?}",
                self.names()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// An attribute of a span or a record.
fn attribute(of: &Value, key: &str) -> Value {
    let mut all = of["attributes"].as_array().unwrap().iter();
    let is = all.find(|a| a["key"] == key).map(|a| &a["value"]);
    match is.and_then(Value::as_object).and_then(|m| m.iter().next()) {
        Some((_, v)) => v.clone(),
        None => Value::Null,
    }
}

/// What the records tell, one line each: `started ask owner`.
fn told(all: &[Value]) -> Vec<String> {
    let line = |r: &Value| {
        let name = r["eventName"].as_str().unwrap();
        let name = name
            .trim_start_matches("leash.")
            .trim_start_matches("span.");
        format!(
            "{name} {}",
            attribute(r, "leash.span.name").as_str().unwrap()
        )
    };
    all.iter().map(line).collect()
}

struct Server(Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn served(dir: &PathBuf, to: &str) -> Server {
    served_with(dir, to, &[])
}

fn served_with(dir: &PathBuf, to: &str, more: &[&str]) -> Server {
    let port = support_port::free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .args(["--service", "desk"])
        .args(to.split(' ').flat_map(|t| ["--trace", t]))
        .args(more)
        .current_dir(dir)
        .env_remove("LEASH_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server(child, format!("http://127.0.0.1:{port}"));
    for _ in 0..500 {
        if ureq::get(&format!("{}/ready", server.1)).call().is_ok() {
            return server;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the server never was ready");
}

/// Several collectors: each is sent the whole, with the headers that are its
/// own, and one that is down keeps it from none of the others.
#[test]
fn a_trace_goes_to_each_collector_that_is_named() {
    let dir = std::env::temp_dir().join(format!("leash-trace-two-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), "main() -> Text { return \"x\" }").unwrap();
    let (a, down, b) = (Collector::new(0), Collector::new(9), Collector::new(0));
    let run = |args: &[&str], own: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.args(["run", "."]).args(args).current_dir(&dir);
        c.env("NO_PROXY", "127.0.0.1").env("LEASH_TRACE", own);
        c.env("OTEL_EXPORTER_OTLP_HEADERS", "x-key=first");
        c.env("OTEL_EXPORTER_OTLP_HEADERS_3", "x-key=third");
        let o = c.stdin(Stdio::null()).output().unwrap();
        assert!(o.status.success(), "{o:?}");
        String::from_utf8_lossy(&o.stderr).to_string()
    };
    let said = run(
        &["--trace", &a.at, "--trace", &down.at, "--trace", &b.at],
        "",
    );
    assert!(said.contains("the trace was not sent"), "{said}");
    assert_eq!(a.names(), ["run main", "workflow main"]);
    assert_eq!(b.names(), a.names());
    let keys = |c: &Collector| c.keys.lock().unwrap().clone();
    assert_eq!(
        (keys(&a), keys(&b)),
        (vec!["first".into()], vec!["third".into()])
    );
    // The second has a variable of its own, and is not shown the first's.
    assert_eq!(keys(&down), Vec::<String>::new());
    run(&[], &format!("{} {}", a.at, b.at));
    assert_eq!((a.names().len(), b.names().len()), (4, 4));
    run(&["--trace", "no"], &a.at);
    assert_eq!(a.names().len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_span_is_sent_once_as_it_ends() {
    let dir = std::env::temp_dir().join(format!("leash-trace-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), DESK).unwrap();
    // It is down as the run begins; another beside it is not.
    let to = Collector::new(2);
    let beside = Collector::new(0);
    let both = format!("{} {}", to.at, beside.at);
    let mut one = served(&dir, &both);
    let trace = "4bf92f3577b34da6a3ce929d0e0e4736";
    let begun: Value = ureq::post(&format!("{}/runs", one.1))
        .set("traceparent", &format!("00-{trace}-00f067aa0ba902b7-01"))
        .send_json(json!({"workflow": "order", "inputs": {"id": "A-1"}, "as": "owner"}))
        .unwrap()
        .into_json()
        .unwrap();
    let id = begun["id"].as_str().unwrap().to_string();
    // The run waits for its owner: what has ended is there, and no more.
    to.until(&["wait 1s"]);
    assert_eq!(*to.down.lock().unwrap(), 0);
    let state: Value = ureq::get(&format!("{}/runs/{id}?as=owner", one.1))
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(state["state"], "waiting", "{state}");
    // Another server takes it up, and does not send that again.
    #[cfg(unix)]
    unsafe {
        libc::kill(one.0.id() as i32, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = one.0.kill();
    let _ = one.0.wait();
    let two = served(&dir, &both);
    ureq::post(&format!("{}/runs/{id}/answers", two.1))
        .send_json(json!({"ask": "1.2", "answer": "approve", "as": "owner"}))
        .unwrap();
    to.until(&[
        "ask owner",
        "run order",
        "wait 1s",
        "wait 1s",
        "workflow order",
    ]);
    std::thread::sleep(Duration::from_millis(2500));
    let all = to.spans.lock().unwrap().clone();
    assert_eq!(all.len(), 5, "sent again: {:?}", to.names());
    assert_eq!(beside.names(), to.names());
    // In the trace of whoever began it, under the span that called; and
    // nothing of what the run was given.
    assert!(all.iter().all(|s| s["traceId"] == trace), "{all:?}");
    let run = all.iter().find(|s| s["name"] == "run order").unwrap();
    assert_eq!(run["parentSpanId"], "00f067aa0ba902b7");
    assert!(!json!(all).to_string().contains("leash.inputs"));
}

/// `--trace-events yes`: a step is told of as it begins, and what happens in
/// it as it does, each thing once; the spans go as they always did.
#[test]
fn what_begins_and_happens_is_told_while_the_run_goes_on() {
    let dir = std::env::temp_dir().join(format!("leash-trace-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), DESK).unwrap();
    // Down at first: what it missed is sent when it is back.
    let to = Collector::new(2);
    let mut one = served_with(&dir, &to.at, &["--trace-events", "yes"]);
    let begun: Value = ureq::post(&format!("{}/runs", one.1))
        .send_json(json!({"workflow": "order", "inputs": {"id": "A-1"}, "as": "owner"}))
        .unwrap()
        .into_json()
        .unwrap();
    let id = begun["id"].as_str().unwrap().to_string();
    let until = |names: &[&str]| {
        let began = Instant::now();
        loop {
            let is = told(&to.told.lock().unwrap());
            if is == names {
                return;
            }
            let late = began.elapsed() > Duration::from_secs(30);
            assert!(!late, "{names:#?} was awaited, and this came: {is:#?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let first = [
        "started run order",
        "started workflow order",
        "started wait 1s",
        "ended wait 1s",
        "started ask owner",
    ];
    until(&first);
    to.until(&["wait 1s"]);
    // Another server takes it up, and tells none of that again.
    #[cfg(unix)]
    unsafe {
        libc::kill(one.0.id() as i32, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = one.0.kill();
    let _ = one.0.wait();
    let two = served_with(&dir, &to.at, &["--trace-events", "yes"]);
    ureq::post(&format!("{}/runs/{id}/answers", two.1))
        .send_json(json!({"ask": "1.2", "answer": "approve", "as": "owner"}))
        .unwrap();
    let all = [
        &first[..],
        &[
            "ended ask owner",
            "started wait 1s",
            "ended wait 1s",
            "ended workflow order",
            "ended run order",
        ],
    ];
    until(&all.concat());
    std::thread::sleep(Duration::from_millis(2500));
    let all = to.told.lock().unwrap().clone();
    assert_eq!(all.len(), 10, "told again: {:#?}", told(&all));
    // Each is of a span of the trace; nothing of what the run was given.
    let spans = to.spans.lock().unwrap().clone();
    assert_eq!(spans.len(), 5);
    for r in &all {
        assert_eq!(r["traceId"], spans[0]["traceId"], "{r}");
        assert!(spans.iter().any(|s| s["spanId"] == r["spanId"]), "{r}");
    }
    assert!(!json!(all).to_string().contains("A-1"));
    drop(two);
    // One command, a run that no file keeps, and what is told of it.
    let quick = Collector::new(0);
    let leash = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.args(args).current_dir(&dir).env("NO_PROXY", "127.0.0.1");
        c.env_remove("LEASH_TRACE").stdin(Stdio::null());
        c.output().unwrap()
    };
    std::fs::write(dir.join("main.leash"), "main() -> Text { return \"x\" }").unwrap();
    let live = ["--trace", &quick.at, "--trace-events", "yes"];
    assert!(leash(&[&["run", "."], &live[..]].concat()).status.success());
    let four = [
        "started run main",
        "started workflow main",
        "ended workflow main",
        "ended run main",
    ];
    assert_eq!(told(&quick.told.lock().unwrap()), four);
    assert_eq!(quick.names(), ["run main", "workflow main"]);
    let alone = leash(&["run", ".", "--trace-events", "yes"]);
    let said = String::from_utf8_lossy(&alone.stderr).to_string();
    assert!(!alone.status.success());
    assert!(said.contains("--trace-events goes with --trace"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Many runs are told in few requests, and none of them is left out.
#[test]
fn runs_are_sent_together() {
    let dir = std::env::temp_dir().join(format!("leash-trace-many-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let quick = "use roles { owner }\nworkflow quick(n: Int) -> Int {\n  access { run: [owner]  decide: [owner] }\n  return n + 1\n}\n";
    std::fs::write(dir.join("main.leash"), quick).unwrap();
    let to = Collector::new(1);
    let server = served(&dir, &to.at);
    for n in 0..40 {
        ureq::post(&format!("{}/runs?wait=20", server.1))
            .send_json(json!({"workflow": "quick", "inputs": {"n": n}, "as": "owner"}))
            .unwrap();
    }
    let all: Vec<&str> = [vec!["run quick"; 40], vec!["workflow quick"; 40]].concat();
    to.until(&all);
    let spans = to.spans.lock().unwrap();
    let ids: std::collections::HashSet<String> = spans
        .iter()
        .map(|s| format!("{}{}", s["traceId"], s["spanId"]))
        .collect();
    assert_eq!(ids.len(), 80);
    assert!(*to.asked.lock().unwrap() < 40);
}

/// The lines of a journal: what happened, at which address.
fn lines(all: Vec<(&str, &str, Value)>) -> Vec<Value> {
    let line = |(i, (kind, addr, data)): (usize, (&str, &str, Value))| {
        let path = if addr == "1" { "main" } else { "main/look" };
        json!({"k": format!("{addr}|{kind}|1|{i}"), "kind": kind, "addr": addr, "path": path, "ts": 1000 + i, "plan": "p", "data": data})
    };
    all.into_iter().enumerate().map(line).collect()
}

#[test]
fn what_was_said_is_in_a_trace_only_when_asked_for() {
    let events = lines(vec![
        (
            "run.started",
            "1",
            json!({"id": "r1", "workflow": "main", "inputs": {"id": "A-1"}, "by": "owner", "origin": null}),
        ),
        ("workflow.started", "1", json!({})),
        (
            "task.started",
            "1.1",
            json!({"attempt": 1, "agent": "clerk", "model": "m", "system": "You are the clerk.", "goal": "Where is A-1?"}),
        ),
        (
            "agent.turn",
            "1.1",
            json!({"turn": 0, "ms": 1, "input_tokens": 1, "output_tokens": 1, "reply": {"text": "I look.", "calls": [{"id": "c1", "name": "order", "args": {"id": "A-1"}}]}}),
        ),
        (
            "tool.called",
            "1.1",
            json!({"tool": "shop.order", "args": {"id": "A-1"}}),
        ),
        (
            "tool.returned",
            "1.1",
            json!({"tool": "shop.order", "ok": true, "result": "shipped"}),
        ),
        (
            "agent.turn",
            "1.1",
            json!({"turn": 1, "ms": 1, "input_tokens": 1, "output_tokens": 1, "reply": {"text": "It has left.", "calls": []}}),
        ),
        (
            "task.done",
            "1.1",
            json!({"output": "It has left.", "attempt": 1}),
        ),
        ("workflow.done", "1", json!({})),
        ("run.done", "1", json!({"output": "It has left."})),
    ]);
    let plain = leash::trace::otlp(&events, "desk").unwrap().to_string();
    for word in ["A-1", "clerk.", "I look", "shipped", "left"] {
        assert!(!plain.contains(word), "{word}: {plain}");
    }
    let told = leash::trace::otlp_with(&events, "desk", true).unwrap();
    let spans = told["resourceSpans"][0]["scopeSpans"][0]["spans"].clone();
    let of = |name: &str, n: usize, key: &str| -> Value {
        let span = spans
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["name"] == name)
            .nth(n)
            .unwrap();
        let mut all = span["attributes"].as_array().unwrap().iter();
        let text = all
            .find(|a| a["key"] == key)
            .and_then(|a| a["value"]["stringValue"].as_str())
            .unwrap_or("null");
        serde_json::from_str(text).unwrap_or(json!(text))
    };
    let own = of("chat m", 0, "gen_ai.system_instructions");
    assert_eq!(own[0]["content"], "You are the clerk.");
    let shown = of("chat m", 0, "gen_ai.input.messages");
    assert_eq!(shown[0]["parts"][0]["content"], "Where is A-1?");
    let said = of("chat m", 0, "gen_ai.output.messages");
    assert_eq!(said[0]["parts"][0]["content"], "I look.");
    assert_eq!(said[0]["parts"][1]["name"], "order");
    let tool = "execute_tool shop.order";
    assert_eq!(of(tool, 0, "gen_ai.tool.call.id"), "c1");
    assert_eq!(of(tool, 0, "gen_ai.tool.call.arguments")["id"], "A-1");
    assert_eq!(of(tool, 0, "gen_ai.tool.call.result"), "shipped");
    // The second turn is shown what came back since the first.
    let shown = of("chat m", 1, "gen_ai.input.messages");
    assert_eq!(
        shown,
        json!([{"role": "tool", "parts": [{"type": "tool_call_response", "id": "c1", "result": "shipped"}]}])
    );
    assert_eq!(
        of("chat m", 1, "gen_ai.output.messages")[0]["finish_reason"],
        "stop"
    );
}

/// What each step was given and gave, which tools a model was offered, and
/// what the run holds as it stops to wait.
#[test]
fn a_trace_with_words_says_what_each_step_was_given_and_gave() {
    let src = r#"
use roles { owner }
agent writer { provider: anthropic  model: "m" }
agent quiet { provider: anthropic  model: "m"  record: result }
type Note { text: Text }
signal paid: Text
signal late: Text
api shop {
  url: "https://shop.example"
  tool look(id: Text) -> Text get "/orders/{id}" "Looks at an order."
}
policy { mask emails before model }
workflow draft(topic: Text) -> Note {
  task write -> note: Note {
    by: writer
    goal: "Write about {topic}."
    tools: [look]
    ensure note.text.len > 0 else "empty"
    on fail { notify owner "no note" }
  }
  return note
}
main(topic: Text) -> Text {
  access { run: [owner]  decide: [owner] }
  run draft(topic: topic) -> one
  run draft(topic: "{topic} again") -> two
  task hidden -> note: Text {
    by: writer
    goal: "Hush."
    trace: no
    ensure note.len > 0 else "empty"
    on fail { notify owner "no note" }
  }
  task still -> own: Text {
    by: quiet
    goal: "Hush too."
    ensure own.len > 0 else "empty"
    on fail { notify owner "no note" }
  }
  ask owner -> sure: Bool { label: "Send it?" }
  listen timeout 7d {
    on signal paid -> how { break }
    on signal late -> why { break }
  }
  return "{two.text}, {sure}"
}
test "all" {
  run main(topic: "tea") as owner
  task write calls look(id: "7") then returns { text: "Ask ana@shop.example." }
  tool look returns "order 7"
  task hidden returns "hidden words"
  task still returns "still words"
  answer sure with provide true as owner
  signal paid("by card")
  expect done
}
"#;
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{e:#?}"));
    let r = p.test().remove(0);
    assert!(r.failures.is_empty(), "{:#?}", r.failures);
    let spans = |words: bool| {
        let t = leash::trace::otlp_with(&r.journal, "desk", words).unwrap();
        let all = t["resourceSpans"][0]["scopeSpans"][0]["spans"].clone();
        all.as_array().unwrap().clone()
    };
    let logs = |words: bool| {
        let t = leash::trace::logs_with(&r.journal, "desk", words).unwrap();
        let all = t["resourceLogs"][0]["scopeLogs"][0]["logRecords"].clone();
        all.as_array().unwrap().clone()
    };
    // Nothing of it without words, but for the names of the tools.
    for all in [json!(spans(false)), json!(logs(false))] {
        let all = all.to_string();
        for word in [
            "tea",
            "ana@",
            "[email]",
            "order 7",
            "words",
            "card",
            "leash.state",
        ] {
            assert!(!all.contains(word), "{word}: {all}");
        }
        assert!(all.contains(r#"\"name\":\"look\""#), "{all}");
    }
    let all = spans(true);
    let of = |name: &str| -> Vec<&Value> { all.iter().filter(|s| s["name"] == name).collect() };
    let said = |s: &Value, key: &str| -> Value {
        let text = attribute(s, key);
        let text = text.as_str().unwrap_or("null").to_string();
        serde_json::from_str(&text).unwrap_or(json!(text))
    };
    let note = json!({"text": "Ask [email]."});
    let drafts = of("workflow draft");
    assert_eq!(said(drafts[0], "leash.inputs"), json!({"topic": "tea"}));
    assert_eq!(
        said(drafts[1], "leash.inputs"),
        json!({"topic": "tea again"})
    );
    assert_eq!(said(drafts[1], "leash.result"), note);
    let task = of("invoke_agent write")[0];
    assert_eq!(said(task, "leash.result"), note);
    let asked = said(task, "gen_ai.input.messages");
    assert_eq!(asked[0]["parts"][0]["content"], "Write about tea.");
    let offered = said(of("chat m")[0], "gen_ai.tool.definitions");
    let names: Vec<&Value> = (offered.as_array().unwrap().iter())
        .map(|t| &t["name"])
        .collect();
    assert!(names.contains(&&json!("look")), "{offered}");
    let run = of("run main")[0];
    assert_eq!(said(run, "leash.result"), "Ask [email]., true");
    assert_eq!(attribute(run, "leash.inputs"), r#"{"topic":"tea"}"#);
    assert_eq!(attribute(of("ask owner")[0], "leash.result"), "true");
    // The two that a `listen` waits for: one came, and the other is over too.
    let (paid, late) = (of("wait for signal paid"), of("wait for signal late"));
    assert_eq!((paid.len(), late.len()), (1, 1));
    assert_eq!(attribute(paid[0], "leash.signal.came"), true);
    assert_eq!(attribute(paid[0], "leash.result"), "by card");
    assert_eq!(attribute(late[0], "leash.signal.came"), false);
    assert_eq!(attribute(late[0], "leash.open"), Value::Null);
    // An agent of `record: result` has that; a task may be in no trace.
    let still = of("invoke_agent still")[0];
    assert_eq!(attribute(still, "leash.result"), "still words");
    assert_eq!(attribute(still, "gen_ai.input.messages"), Value::Null);
    assert!(!json!(all).to_string().contains("Hush too"));
    assert!(!json!(all).to_string().contains("hidden"));
    // What the run holds each time it stops, and at its end.
    let states: Vec<Value> = (run["events"].as_array().unwrap().iter())
        .filter(|e| e["name"] == "leash.state")
        .map(|e| said(e, "leash.state"))
        .collect();
    let held = json!({"draft/write": note, "draft": note, "draft/write (1.2.1)": note, "draft (1.2)": note, "still": "still words"});
    assert_eq!(states[0], held, "{states:#?}");
    let last = states.last().unwrap();
    assert_eq!(last["sure"], true, "{last:#}");
    assert!(last.to_string().contains("by card"), "{last:#}");
    // As it went: a start says what was known then, an end all there is.
    let all = logs(true);
    let its = |name: &str, of: &str| -> Value {
        let is = |r: &&Value| r["eventName"] == name && attribute(r, "leash.span.name") == of;
        all.iter().find(is).cloned().unwrap()
    };
    let start = its("leash.span.started", "invoke_agent write");
    assert!(attribute(&start, "gen_ai.input.messages").is_string());
    assert_eq!(attribute(&start, "leash.result"), Value::Null);
    let end = its("leash.span.ended", "invoke_agent write");
    assert_eq!(said(&end, "leash.result"), note);
    assert!(attribute(&end, "leash.span.ms").is_string(), "{end}");
    assert_eq!(end["severityText"], "INFO");
    let whole = json!(all).to_string();
    for word in ["ana@", "hidden"] {
        assert!(!whole.contains(word), "{word}: {whole}");
    }
    let ids: std::collections::HashSet<String> = (all.iter())
        .map(|r| attribute(r, "leash.event.id").to_string())
        .collect();
    assert_eq!(ids.len(), all.len());
    // Told in order: whoever has read some of the journal has a beginning.
    for n in 1..r.journal.len() {
        let some = leash::trace::logs_with(&r.journal[..n], "desk", true).unwrap();
        let some = &some["resourceLogs"][0]["scopeLogs"][0]["logRecords"];
        for (a, b) in some.as_array().unwrap().iter().zip(&all) {
            let id = |r: &Value| attribute(r, "leash.event.id");
            assert_eq!(id(a), id(b), "after {n} lines");
        }
    }
}

/// A failure's reason quotes a service, a question about a call quotes the
/// call, and a word to a person quotes the run. They are what was said too.
#[test]
fn what_failed_is_told_by_its_kind_unless_words_are_asked_for() {
    let events = lines(vec![
        (
            "run.started",
            "1",
            json!({"id": "r1", "workflow": "main", "inputs": {}, "by": "owner", "origin": null, "masks": ["emails"]}),
        ),
        ("workflow.started", "1", json!({})),
        (
            "task.started",
            "1.1",
            json!({"attempt": 1, "agent": "clerk", "model": "m", "goal": "Find ana@shop.example, order 7"}),
        ),
        (
            "agent.turn",
            "1.1",
            json!({"turn": 0, "ms": 1, "input_tokens": 1, "output_tokens": 1, "reply": {"text": "I look for order 7.", "calls": []}}),
        ),
        (
            "tool.called",
            "1.1",
            json!({"tool": "shop.order", "args": {"who": "ana@shop.example"}}),
        ),
        (
            "tool.returned",
            "1.1",
            json!({"tool": "shop.order", "ok": false, "kind": "capability", "status": 404, "code": "no_order",
            "result": "HTTP 404 from GET http://shop: no order of ana@shop.example, order 7"}),
        ),
        (
            "tool.denied",
            "1.1",
            json!({"tool": "shop.order", "reason": "egress"}),
        ),
        (
            "output.rejected",
            "1.1",
            json!({"reason": "order 7 is not a number: \"ana@shop.example\""}),
        ),
        (
            "notify.sent",
            "1.1",
            json!({"to": "owner", "message": "order 7 of ana@shop.example is gone"}),
        ),
        (
            "ask.waiting",
            "1.1",
            json!({"id": "1.1!ab", "roles": ["owner"], "message": "Allow this call to shop.refund? {\"order\":\"order 7\"}",
            "context": {"tool": "shop.refund", "args": {"order": "order 7"}}}),
        ),
        (
            "ask.answered",
            "1.1",
            json!({"id": "1.1!ab", "answer": "approve", "by": "owner"}),
        ),
        (
            "task.attempt_failed",
            "1.1",
            json!({"attempt": 1, "kind": "capability", "status": 404, "code": "no_order", "reason": "no order of ana@shop.example, order 7"}),
        ),
        (
            "task.failed",
            "1.1",
            json!({"reason": "no order of ana@shop.example, order 7", "kind": "capability"}),
        ),
        (
            "ask.waiting",
            "1.2",
            json!({"id": "1.2", "roles": ["owner"], "message": "Is that well?", "context": {}}),
        ),
        (
            "workflow.failed",
            "1",
            json!({"reason": "no order of ana@shop.example, order 7", "kind": "capability", "status": 404}),
        ),
        (
            "run.failed",
            "1",
            json!({"reason": "no order of ana@shop.example, order 7", "kind": "capability", "status": 404, "code": "no_order"}),
        ),
    ]);
    let plain = leash::trace::otlp(&events, "desk").unwrap();
    let text = plain.to_string();
    for word in ["order 7", "ana@", "http://shop"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    let spans = |t: &Value| -> Vec<Value> {
        let all = &t["resourceSpans"][0]["scopeSpans"][0]["spans"];
        all.as_array().unwrap().clone()
    };
    let error = |t: &Value, name: &str| -> String {
        let all = spans(t);
        let s = all.iter().find(|s| s["name"] == name).unwrap();
        s["status"]["message"].as_str().unwrap_or("").to_string()
    };
    assert_eq!(
        error(&plain, "run main"),
        "capability, status 404, `no_order`"
    );
    assert_eq!(
        error(&plain, "execute_tool shop.order"),
        "capability, status 404, `no_order`"
    );
    // The engine's own word for why, and a question of the program's own.
    for word in ["egress", "Is that well?", "Allow this call to shop.refund?"] {
        assert!(text.contains(word), "{word}: {text}");
    }

    // Asked for, the words are there, and the addresses are masked as they
    // are before a model.
    let told = leash::trace::otlp_with(&events, "desk", true).unwrap();
    let text = told.to_string();
    assert!(!text.contains("ana@"), "{text}");
    assert_eq!(error(&told, "run main"), "no order of [email], order 7");
    for word in [
        "Find [email], order 7",
        "order 7 of [email] is gone",
        "Allow this call to shop.refund? {",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

/// What the policy masks before a model is not in a trace of the words, and
/// the journal says so once, where the run began.
/// How a model was asked to write stands on each call of it, and a turn that
/// a conversation gains on the task it is of.
#[test]
fn a_trace_says_the_settings_and_the_turns_of_a_conversation() {
    let src = r#"
use roles { owner }
agent clerk {
  provider: openai  url: "http://127.0.0.1:9/v1"  model: "m-1"
  temperature: 0.3  max_tokens: 400  stop: ["END", "STOP"]
  parameters: { frequency_penalty: 0.5, logit_bias: { "50256": -100 } }
}
agent plain { provider: anthropic  model: "m-2" }
session talk by who { window 50 turns  keep 30d }
main(who: Text) -> Text {
  access { run: [owner] }
  task answer -> line: Text { by: clerk  goal: "After {talk}, say a line."  reads: [talk(who)]  remembers: talk(who) { user: "Hello?", assistant: line }  ensure line.words >= 1 }
  task other -> b: Text { by: plain  goal: "Say another."  ensure b.words >= 1 }
  return line
}
test "a" {
  run main(who: "ana") as owner
  task answer returns "Hello there."
  task other returns "Hi."
  expect done
}
"#;
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{e:#?}"));
    let r = p.test().remove(0);
    assert!(r.failures.is_empty(), "{:#?}", r.failures);
    let spans = |words: bool| {
        let t = leash::trace::otlp_with(&r.journal, "desk", words).unwrap();
        let all = t["resourceSpans"][0]["scopeSpans"][0]["spans"].clone();
        all.as_array().unwrap().clone()
    };
    let has = |of: &Value, key: &str| -> Value {
        let all = of["attributes"].as_array().unwrap().iter();
        let mut all = all.filter(|a| a["key"] == key);
        all.next().map_or(Value::Null, |a| a["value"].clone())
    };
    for (with, name) in [(false, "without words"), (true, "with words")] {
        let all = spans(with);
        let asked: Vec<&Value> = all
            .iter()
            .filter(|s| s["name"].as_str().unwrap().starts_with("chat"))
            .collect();
        assert_eq!(asked.len(), 2, "{name}");
        let of = |key: &str| has(asked[0], key);
        assert_eq!(
            of("gen_ai.request.temperature"),
            json!({"doubleValue": 0.3})
        );
        assert_eq!(of("gen_ai.request.max_tokens"), json!({"intValue": "400"}));
        let stop = json!([{"stringValue": "END"}, {"stringValue": "STOP"}]);
        let stops = of("gen_ai.request.stop_sequences");
        assert_eq!(stops, json!({"arrayValue": {"values": stop}}));
        let penalty = of("gen_ai.request.frequency_penalty");
        assert_eq!(penalty, json!({"doubleValue": 0.5}));
        let own = of("leash.request.logit_bias");
        assert_eq!(own, json!({"stringValue": "{\"50256\":-100}"}));
        // One that says nothing of it: its model's own defaults.
        assert_eq!(has(asked[1], "gen_ai.request.temperature"), Value::Null);

        let task = all.iter().find(|s| s["name"] == "invoke_agent answer");
        let grown: Vec<&Value> = all
            .iter()
            .flat_map(|s| s["events"].as_array().into_iter().flatten())
            .filter(|e| e["name"] == "memory.written")
            .collect();
        assert_eq!(grown.len(), 1, "{name}: {task:#?}");
        let kind = has(grown[0], "leash.memory.kind");
        assert_eq!(kind, json!({"stringValue": "session"}));
        let turn = has(grown[0], "leash.memory.value").to_string();
        assert_eq!(turn.contains("Hello there."), with, "{name}: {turn}");
        assert_eq!(has(grown[0], "leash.memory.key").is_null(), !with);
    }
}

#[test]
fn a_trace_of_the_words_masks_what_the_policy_masks() {
    let p = leash::Program::parse(
        "use roles { owner }\npolicy { mask emails, cards before model }\nagent clerk { model: \"m\" provider: openai url: \"http://127.0.0.1:9\" key: NO_KEY_AT_ALL }\n\
         workflow main(mail: Text) -> Text {\n  access { run: [owner]  decide: [owner] }\n  say \"Written to {mail}\"\n  return mail\n}\n",
    );
    let p = p.unwrap();
    let at = std::env::temp_dir().join(format!("leash-trace-masked-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&at);
    let out = leash::Engine::live(&p).journal(at.to_str().unwrap()).run(
        None,
        &json!({"mail": "ana@shop.example"}),
        &json!({}),
        "owner",
    );
    assert!(out.is_ok(), "the run ends");
    let events = leash::trace::read(at.to_str().unwrap()).unwrap();
    assert_eq!(events[0]["data"]["masks"], json!(["emails", "cards"]));
    let told = leash::trace::otlp_with(&events, "desk", true)
        .unwrap()
        .to_string();
    assert!(!told.contains("ana@"), "{told}");
    assert!(told.contains("[email]"), "{told}");
}

#[test]
fn a_trace_is_joined_where_the_header_is_one() {
    use leash::trace::parent_of;
    let good = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
    assert!(parent_of(good).is_some());
    for bad in [
        "",
        "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7",
        "ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
        "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
        "00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01",
        "00-4bf92f35-00f067aa0ba902b7-01",
        "00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01",
    ] {
        assert!(parent_of(bad).is_none(), "{bad}");
    }
}
