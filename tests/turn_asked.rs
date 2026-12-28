//! A model is told of as it is asked: on the journal (`turn.asked`), in
//! `leash status`, and in a trace; and the pieces of its answer as they are
//! written, where the trace asks for them (`--trace-events pieces`).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A model that writes its answer in pieces and holds the last of them until
/// it is let go of; and the collector that the run is told to.
struct Both {
    at: String,
    go: Arc<AtomicBool>,
    told: Arc<Mutex<Vec<Value>>>,
}

const PIECES: [&str; 3] = ["Tea of ", "ana@tea.example", " is fine"];

fn both() -> Both {
    let at = TcpListener::bind("127.0.0.1:0").unwrap();
    let b = Both {
        at: format!("http://{}", at.local_addr().unwrap()),
        go: Arc::default(),
        told: Arc::default(),
    };
    let (go, told) = (b.go.clone(), b.told.clone());
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let (go, told) = (go.clone(), told.clone());
            std::thread::spawn(move || answer(s, &go, &told));
        }
    });
    b
}

fn answer(s: TcpStream, go: &AtomicBool, told: &Mutex<Vec<Value>>) {
    let mut r = BufReader::new(&s);
    let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
    r.read_line(&mut first).unwrap();
    while r.read_line(&mut line).unwrap_or(0) > 2 {
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    if first.contains("/v1/logs") || first.contains("/v1/traces") {
        let mut all = told.lock().unwrap();
        for r in body["resourceLogs"].as_array().into_iter().flatten() {
            let of = &r["scopeLogs"][0]["logRecords"];
            all.extend(of.as_array().unwrap().iter().cloned());
        }
        drop(all);
        let _ = write!(
            &s,
            "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
        );
        return;
    }
    if body["messages"].to_string().contains("refuse this") {
        let why = r#"{"error": {"message": "no such model"}}"#;
        let n = why.len();
        let _ = write!(&s, "HTTP/1.1 400 Bad\r\ncontent-type: application/json\r\ncontent-length: {n}\r\nconnection: close\r\n\r\n{why}");
        return;
    }
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    let _ = write!(&s, "{head}");
    let put = |delta: Value| {
        let d = json!({"choices": [{"index": 0, "delta": delta}]});
        let _ = write!(&s, "data: {d}\n\n");
    };
    let call = |args: &str| json!({"tool_calls": [{"index": 0, "function": {"arguments": args}}]});
    put(
        json!({"tool_calls": [{"index": 0, "id": "c", "type": "function",
        "function": {"name": "submit", "arguments": "{\"note\": \""}}]}),
    );
    put(call(PIECES[0]));
    std::thread::sleep(Duration::from_millis(50));
    put(call(PIECES[1]));
    let began = Instant::now();
    while !go.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(10));
    }
    put(call(PIECES[2]));
    put(call("\"}"));
    let _ = write!(&s, "data: [DONE]\n\n");
}

fn program(at: &str, more: &str, task: &str) -> String {
    format!(
        "use roles {{ owner }}\n{more}\nagent writer {{ provider: openai model: \"slow\" url: \"{at}/v1\" key: TURN_ASKED_KEY }}\n\
main(name: Text = \"tea\") -> Text {{\n  agent: writer\n  on fail {{ notify owner \"no\" abort }}\n\
  task sell -> note: Text {{\n    goal: \"Say something of {{name}}\"\n    {task}\n    ensure note.words >= 2\n    on fail {{ notify owner \"no\" abort }}\n  }}\n  return note\n}}\n"
    )
}

fn folder(name: &str, program: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-asked-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), program).unwrap();
    dir
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(args).current_dir(dir).stdin(Stdio::null());
    c.env("NO_PROXY", "127.0.0.1")
        .env("TURN_ASKED_KEY", "sk-0123456789");
    c.env_remove("LEASH_TRACE");
    c
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(
            began.elapsed() < Duration::from_secs(40),
            "not in time: {what}"
        );
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn attribute(of: &Value, key: &str) -> Value {
    let mut all = of["attributes"].as_array().unwrap().iter();
    let is = all.find(|a| a["key"] == key).map(|a| &a["value"]);
    match is.and_then(Value::as_object).and_then(|m| m.iter().next()) {
        Some((_, v)) => v.clone(),
        None => Value::Null,
    }
}

/// `started chat slow`, `piece chat slow`: one line for each record.
fn lines(all: &[Value]) -> Vec<String> {
    let line = |r: &Value| {
        let name = r["eventName"].as_str().unwrap().replace("leash.", "");
        let of = attribute(r, "leash.span.name");
        format!("{} {}", name.replace("span.", ""), of.as_str().unwrap())
    };
    all.iter().map(line).collect()
}

fn journal(dir: &Path) -> Vec<Value> {
    let all = std::fs::read_to_string(dir.join("run.jsonl")).unwrap();
    let whole = all.lines().filter_map(|l| serde_json::from_str(l).ok());
    whole.collect()
}

const RUN: [&str; 6] = ["run", ".", "--as", "owner", "--journal", "run.jsonl"];

/// While the model writes: the journal, `leash status` and the trace say that
/// it was asked, and the trace has what it wrote so far.
#[test]
fn a_model_that_has_not_answered_is_seen_to_have_been_asked() {
    let model = both();
    let dir = folder("seen", &program(&model.at, "", ""));
    let live = ["--trace", &model.at, "--trace-events", "pieces"];
    let args = [&RUN[..], &live[..], &["--trace-words", "yes"]].concat();
    let mut run = command(&dir, &args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let told = || lines(&model.told.lock().unwrap());
    until("two pieces in the trace", || {
        told().iter().filter(|l| *l == "piece chat slow").count() == 2
    });
    assert!(told().contains(&"started chat slow".to_string()));
    assert!(
        !told().iter().any(|l| l.starts_with("ended")),
        "{:?}",
        told()
    );
    let last = journal(&dir).pop().unwrap();
    assert_eq!(last["kind"], "turn.asked");
    assert_eq!(last["data"]["agent"], "writer");
    assert_eq!(last["data"]["model"], "slow");
    assert_eq!(last["data"]["turn"], 0);
    let said = text(&leash(&dir, &["status", "run.jsonl"]));
    assert!(said.contains("sell  running  (asked slow "), "{said}");
    let whole = leash(&dir, &["status", "run.jsonl", "--format", "json"]);
    let whole: Value = serde_json::from_slice(&whole.stdout).unwrap();
    let steps = whole["steps"].as_array().unwrap();
    let sell = steps.iter().find(|s| s["path"] == "main/sell").unwrap();
    assert_eq!(sell["busy"]["model"], "slow");
    assert_eq!(sell["busy"]["since"], last["ts"]);
    model.go.store(true, Ordering::SeqCst);
    assert!(run.wait().unwrap().success());
    let all = model.told.lock().unwrap().clone();
    let its: Vec<&Value> = all
        .iter()
        .filter(|r| attribute(r, "leash.span.name") == "chat slow")
        .collect();
    // Each once, all of one span, in the order they were written.
    assert!(its.iter().all(|r| r["spanId"] == its[0]["spanId"]));
    let names: Vec<&str> = its
        .iter()
        .map(|r| r["eventName"].as_str().unwrap())
        .collect();
    assert_eq!(names[0], "leash.span.started");
    assert_eq!(*names.last().unwrap(), "leash.span.ended");
    let pieces = &its[1..its.len() - 1];
    let words: String = pieces
        .iter()
        .filter_map(|r| attribute(r, "leash.piece.text").as_str().map(String::from))
        .collect();
    assert!(words.contains(&PIECES.concat()), "{words}");
    for (n, p) in pieces.iter().enumerate() {
        assert_eq!(attribute(p, "leash.piece"), n.to_string(), "{p}");
    }
    // The same once more, of the journal and what stands beside it; and
    // without the words, where nobody asks for them.
    let again = |more: &[&str]| -> Vec<Value> {
        let args = ["trace", "run.jsonl", "--trace-events", "pieces"];
        let o = leash(&dir, &[&args, more].concat());
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        let of = &v["resourceLogs"][0]["scopeLogs"][0]["logRecords"];
        of.as_array().unwrap().clone()
    };
    let ids = |all: &[Value]| -> Vec<Value> {
        all.iter().map(|r| attribute(r, "leash.event.id")).collect()
    };
    assert_eq!(ids(&again(&["--trace-words", "yes"])), ids(&all));
    let quiet = json!(again(&[])).to_string();
    assert!(
        quiet.contains("/piece2") && !quiet.contains("Tea of"),
        "{quiet}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no journal to keep the pieces beside; and where the policy masks what
/// a model reads, how much was written and not what: half an address is not
/// seen to be one.
#[test]
fn pieces_of_a_masked_program_have_no_words() {
    let model = both();
    model.go.store(true, Ordering::SeqCst);
    let policy = "policy { mask emails before model }";
    let dir = folder("masked", &program(&model.at, policy, ""));
    let live = ["--trace", &model.at, "--trace-events", "pieces"];
    let args = [
        &["run", ".", "--as", "owner"],
        &live[..],
        &["--trace-words", "yes"],
    ]
    .concat();
    let o = leash(&dir, &args);
    assert!(o.status.success(), "{}", text(&o));
    let all = model.told.lock().unwrap().clone();
    let is = |r: &&Value| r["eventName"] == "leash.piece";
    let pieces: Vec<&Value> = all.iter().filter(is).collect();
    assert!(pieces.len() >= 3, "{:?}", lines(&all));
    let sized = |r: &&Value| attribute(r, "leash.piece.characters") == "15";
    assert!(pieces.iter().any(sized), "{pieces:?}");
    let whole = json!(pieces).to_string();
    assert!(
        !whole.contains("ana@") && !whole.contains("piece.text"),
        "{whole}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn that was refused, and one that nobody answered, have a span too.
#[test]
fn a_turn_that_failed_is_in_the_trace() {
    let model = both();
    let dir = folder(
        "failed",
        &program(&model.at, "", "").replace("Say something", "refuse this"),
    );
    let o = leash(&dir, &RUN);
    assert!(!o.status.success(), "{}", text(&o));
    let trace = leash(&dir, &["trace", "run.jsonl"]);
    let trace: Value = serde_json::from_slice(&trace.stdout).unwrap();
    let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap();
    let chat = spans.iter().find(|s| s["name"] == "chat slow").unwrap();
    assert_eq!(chat["status"]["code"], 2, "{chat}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// It is an event like the others: a program hears it, and a test counts it.
/// One read back from the record was not asked again, and is not told.
#[test]
fn it_is_an_event_of_the_program() {
    let code = r#"use roles { owner }
agent writer { model: "m" provider: openai url: "http://127.0.0.1:9" key: NO_KEY_AT_ALL }
agent critic { model: "n" provider: openai url: "http://127.0.0.1:9" key: NO_KEY_AT_ALL }
tools shelf {
  url: "http://127.0.0.1:9"
  tool look(q: Text) -> Text "What a drink is"
}
main() -> Text {
  agent: writer
  on event turn.asked { notify owner "a model is asked" }
  on fail { notify owner "no" abort }
  task sell -> note: Text {
    goal: "Say something of tea"
    tools: [look]
    ensure note.words >= 2
    ensure judge by critic "it is kind"
    on fail { notify owner "no" abort }
  }
  return note
}
test "asked" {
  task sell calls look(q: "tea") then returns "It is fine"
  tool look returns "a drink"
  judge sell by critic returns true
  run main() as owner
  expect result == "It is fine"
  expect event turn.asked 3 times
  expect event agent.turn 3 times
  expect notified owner "a model is asked"
}
"#;
    let dir = folder("event", code);
    for more in [&[][..], &["--crash"]] {
        let o = leash(&dir, &[&["test", "."], more].concat());
        assert!(o.status.success(), "{}", text(&o));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
