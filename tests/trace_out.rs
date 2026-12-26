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
                assert!(first.starts_with("POST /v1/traces "), "{first}");
                *count.lock().unwrap() += 1;
                let mut left = left.lock().unwrap();
                let code = match *left {
                    0 => {
                        let v: Value = serde_json::from_slice(&body).unwrap();
                        // Several runs come in one request.
                        for run in v["resourceSpans"].as_array().unwrap() {
                            let all = &run["scopeSpans"][0]["spans"];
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

struct Server(Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn served(dir: &PathBuf, to: &str) -> Server {
    let port = support_port::free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .args(["--service", "desk"])
        .args(to.split(' ').flat_map(|t| ["--trace", t]))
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
