//! `ag_ui: yes` in an `expose`: a page written for the Agent User Interaction
//! protocol talks to the workflow, at the endpoint's own address. (The same
//! exchange was held with the protocol's own client, `@ag-ui/client` 1.0.7,
//! which checks the order of what it is sent.)

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const PROGRAM: &str = r#"
use roles { client, owner }
type Step { description: Text, done: Bool }
type Plan { steps: List<Step> }
type Who = "user" | "assistant"
type Said { role: Who, text: Text }
type Review { accepted: Bool, note: Text? }

agent a { provider: openai  model: "m"  url: "http://127.0.0.1:MODEL/v1"  key: AG_UI_TEST_KEY }

workflow chat(said: Text, before: List<Said> = [], state: Plan? = none, colour: Text = "blue") -> Text {
  expose "/chat" as client { open: yes  limit: 600 per minute  ag_ui: yes  streams: answer }
  access { run: [client, owner]  decide: [client, owner] }
  shows Plan
  require said != "nothing" else "say something, not {said}"
  agent: a
  on fail { retry 1  notify owner "x"  abort }
  say progress: { at: 1, of: 2 }
  show Plan { steps: [Step { description: said, done: state != none }] }
  if said.contains("paint") {
    ask client -> done: Bool { label: "background"  show: { color: colour } }
    ask client -> review: Review { label: "Right?"  show: { done: done } }
    ask client -> go: Approval { label: "Go on?" }
    return "{review.note ?? "no note"} {before.len}"
  }
  task answer -> words: Text {
    history: before
    prompt: "{said} ;"
    ensure !words.contains("bad") else "say yes"
  }
  say "nearly there"
  return words
}

workflow facts(said: Text) -> Plan {
  expose "/facts" as client { open: yes  limit: 600 per minute  ag_ui: yes }
  access { run: [client, owner] }
  if said == "fail" { fail "no facts today" }
  return Plan { steps: [Step { description: said, done: true }] }
}
"#;

/// A model that writes `good words`, and `bad` first where it is told to.
fn model() -> u16 {
    let at = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            std::thread::spawn(move || turn(s));
        }
    });
    port
}

fn body_of(r: &mut impl BufRead) -> Vec<u8> {
    let (mut line, mut length) = (String::new(), 0);
    while r.read_line(&mut line).unwrap_or(0) > 2 {
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).unwrap();
    body
}

fn turn(s: TcpStream) {
    let body: Value = serde_json::from_slice(&body_of(&mut BufReader::new(&s))).unwrap();
    let said = body["messages"].to_string();
    let words: &[&str] = match said.contains("bad first") && !said.contains("say yes") {
        true => &["so ", "bad"],
        false => &["good ", "words"],
    };
    let _ = write!(
        &s,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
    );
    let tools = body["tools"].as_array().cloned().unwrap_or_default();
    let submit = tools.iter().find(|t| t["function"]["name"] == "submit");
    let put = |delta: Value| {
        let d = json!({"choices": [{"index": 0, "delta": delta}]});
        let _ = write!(&s, "data: {d}\n\n");
        std::thread::sleep(Duration::from_millis(60));
    };
    let call = |args: &str| json!({"tool_calls": [{"index": 0, "function": {"arguments": args}}]});
    if let Some(submit) = submit {
        let of = &submit["function"]["parameters"]["properties"];
        let field = of.as_object().and_then(|m| m.keys().next()).unwrap();
        put(
            json!({"tool_calls": [{"index": 0, "id": "c", "type": "function",
            "function": {"name": "submit", "arguments": format!("{{\"{field}\": \"")}}]}),
        );
        words.iter().for_each(|w| put(call(w)));
        put(call("\"}"));
    } else {
        words.iter().for_each(|w| put(json!({"content": w})));
    }
    let _ = write!(&s, "data: [DONE]\n\n");
}

/// The server, and what it sends a page.
fn served() -> u16 {
    let port = support_port::free_port();
    std::env::set_var("AG_UI_TEST_KEY", "sk-0123456789");
    let program = Program::parse(&PROGRAM.replace("MODEL", &model().to_string())).unwrap();
    let dir = std::env::temp_dir().join(format!("leash-ag-ui-{port}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let runs = dir.to_string_lossy().to_string();
    std::thread::spawn(move || leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")));
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    port
}

fn post(port: u16, path: &str, body: &Value) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let body = body.to_string();
    write!(
        s,
        "POST {path} HTTP/1.1\r\nhost: x\r\naccept: text/event-stream\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut all = String::new();
    s.read_to_string(&mut all).unwrap();
    let code = all[9..12].parse().unwrap();
    (code, all.split_once("\r\n\r\n").unwrap().1.to_string())
}

fn asked(run: &str, said: Vec<Value>, more: Value) -> Value {
    let mut b = json!({"threadId": "t1", "runId": run, "messages": said, "tools": [
        {"name": "background", "description": "Sets the colour", "parameters": {"type": "object"}}],
        "context": [], "forwardedProps": {}, "state": {}});
    for (k, v) in more.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

fn events(port: u16, path: &str, body: &Value) -> Vec<Value> {
    let (code, said) = post(port, path, body);
    assert_eq!(code, 200, "{said}");
    said.lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn kinds(all: &[Value]) -> Vec<&str> {
    all.iter().map(|e| e["type"].as_str().unwrap()).collect()
}

fn user(id: &str, text: &str) -> Value {
    json!({"id": id, "role": "user", "content": text})
}

#[test]
fn a_page_is_told_a_run_as_it_goes() {
    let port = served();
    let body = asked("r1", vec![user("m1", "hello")], json!({}));
    let all = events(port, "/chat", &body);
    assert_eq!(
        kinds(&all),
        [
            "RUN_STARTED",
            "CUSTOM",
            "STATE_SNAPSHOT",
            "STEP_STARTED",
            "TEXT_MESSAGE_START",
            "TEXT_MESSAGE_CONTENT",
            "TEXT_MESSAGE_CONTENT",
            "TEXT_MESSAGE_END",
            "STEP_FINISHED",
            "CUSTOM",
            "RUN_FINISHED"
        ],
        "{all:#?}"
    );
    assert_eq!(
        (&all[0]["threadId"], &all[0]["runId"]),
        (&json!("t1"), &json!("r1"))
    );
    assert_eq!(
        all[1],
        json!({"type": "CUSTOM", "name": "progress", "value": {"at": 1, "of": 2}})
    );
    assert_eq!(all[2]["snapshot"]["steps"][0]["done"], false);
    assert_eq!(all[10]["result"], "good words");
    // The same run of the page's, asked for again, is the same run.
    let again = events(port, "/chat", &body);
    assert_eq!(again[4]["messageId"], all[4]["messageId"]);
    // An answer that a check refused is taken out of the conversation.
    let talk = vec![
        user("m1", "hello"),
        json!({"id": "m2", "role": "assistant", "content": "hi"}),
        user("m3", "bad first"),
    ];
    let state = json!({"state": {"steps": []}});
    let all = events(port, "/chat", &asked("r2", talk.clone(), state));
    assert_eq!(all[2]["snapshot"]["steps"][0]["done"], true, "{all:#?}");
    let back = all.iter().find(|e| e["type"] == "MESSAGES_SNAPSHOT");
    assert!(back.is_some(), "{all:#?}");
    assert_eq!(back.unwrap()["messages"], json!(talk));
    assert_eq!(all.last().unwrap()["result"], "good words");
}

#[test]
fn what_a_run_asks_is_the_pages_tool_or_the_persons_to_answer() {
    let port = served();
    let mut talk = vec![
        user("m1", "hello"),
        json!({"id": "m2", "role": "assistant", "content": "hi"}),
        user("m3", "paint"),
    ];
    let red = json!({"forwardedProps": {"colour": "red", "other": 1}});
    let all = events(port, "/chat", &asked("p1", talk.clone(), red));
    assert_eq!(
        kinds(&all)[3..],
        [
            "TOOL_CALL_START",
            "TOOL_CALL_ARGS",
            "TOOL_CALL_END",
            "RUN_FINISHED"
        ],
        "{all:#?}"
    );
    assert_eq!(all[3]["toolCallName"], "background");
    assert_eq!(all[4]["delta"], "{\"color\":\"red\"}");
    // The page did it: the run goes on, and asks the person for a record.
    talk.push(
        json!({"id": "x", "role": "tool", "toolCallId": all[3]["toolCallId"], "content": "done"}),
    );
    let all = events(port, "/chat", &asked("p2", talk.clone(), json!({})));
    let left = &all.last().unwrap()["outcome"];
    assert_eq!(left["type"], "interrupt", "{all:#?}");
    let one = &left["interrupts"][0];
    assert_eq!(one["reason"], "input_required");
    assert_eq!(one["metadata"]["leash"]["show"], json!({"done": true}));
    assert_eq!(
        one["responseSchema"]["properties"]["accepted"]["type"],
        "boolean"
    );
    let resume = |id: &Value, status: &str, payload: Value| json!({"resume": [{"interruptId": id, "status": status, "payload": payload}]});
    // What does not fit is refused in words, and the question stays.
    let wrong = resume(&one["id"], "resolved", json!({"accepted": "maybe"}));
    let all = events(port, "/chat", &asked("p3", talk.clone(), wrong));
    assert_eq!(kinds(&all), ["RUN_STARTED", "RUN_ERROR"], "{all:#?}");
    let right = resume(
        &one["id"],
        "resolved",
        json!({"accepted": true, "note": "fine"}),
    );
    let all = events(port, "/chat", &asked("p4", talk.clone(), right.clone()));
    let go = all.last().unwrap()["outcome"]["interrupts"][0].clone();
    assert_eq!(go["reason"], "confirmation", "{all:#?}");
    // The answer sent again is the one that was given.
    let same = events(port, "/chat", &asked("p5", talk.clone(), right));
    assert_eq!(
        same.last().unwrap()["outcome"]["interrupts"][0]["id"],
        go["id"]
    );
    let yes = resume(&go["id"], "resolved", json!({"approved": true}));
    let all = events(port, "/chat", &asked("p6", talk, yes));
    assert_eq!(all.last().unwrap()["result"], "fine 2", "{all:#?}");
}

#[test]
fn a_question_left_is_a_no_and_what_cannot_be_is_said_in_the_run() {
    let port = served();
    let all = events(
        port,
        "/chat",
        &asked("q1", vec![user("m", "nothing")], json!({})),
    );
    assert_eq!(kinds(&all), ["RUN_STARTED", "RUN_ERROR"]);
    assert_eq!(all[1]["message"], "say something, not nothing");
    // With no tool of that name, the page puts the question to the person.
    let no_tools = json!({"tools": []});
    let all = events(
        port,
        "/chat",
        &asked("q2", vec![user("m", "paint")], no_tools),
    );
    let one = &all.last().unwrap()["outcome"]["interrupts"][0];
    assert_eq!(one["reason"], "confirmation", "{all:#?}");
    let left = json!({"tools": [], "resume": [{"interruptId": one["id"], "status": "cancelled"}]});
    let all = events(port, "/chat", &asked("q3", vec![user("m", "paint")], left));
    assert_eq!(kinds(&all), ["RUN_STARTED", "RUN_ERROR"], "{all:#?}");
    let stray = json!({"resume": [{"interruptId": "x:1:0", "status": "resolved"}]});
    let all = events(port, "/chat", &asked("q4", vec![], stray));
    assert_eq!(all[1]["message"], "no such run");
    // A result that is no text is the run's; and a run that failed says so.
    let all = events(
        port,
        "/facts",
        &asked("f1", vec![user("m", "tides")], json!({})),
    );
    assert_eq!(kinds(&all), ["RUN_STARTED", "RUN_FINISHED"]);
    assert_eq!(all[1]["result"]["steps"][0]["description"], "tides");
    let all = events(
        port,
        "/facts",
        &asked("f2", vec![user("m", "fail")], json!({})),
    );
    assert_eq!(all[1]["message"], "no facts today", "{all:#?}");
    // The endpoint's own callers are answered as they were.
    let (code, said) = post(port, "/facts", &json!({"inputs": {"said": "sea"}}));
    assert_eq!(code, 200, "{said}");
    assert!(said.contains("event: started"), "{said}");
    // Told under a name, a value is an event of that name; and what is shown
    // is sent as it is shown.
    let (_, said) = post(port, "/chat", &json!({"inputs": {"said": "hello"}}));
    let progress = "event: progress\ndata: {\"type\":\"said\",\"name\":\"progress\",\"value\":{\"at\":1,\"of\":2}}";
    assert!(said.contains(progress), "{said}");
    assert!(
        said.contains("event: shown\ndata: {\"type\":\"shown\",\"value\":{\"steps\":["),
        "{said}"
    );
    assert!(
        said.contains("event: said\ndata: {\"type\":\"said\",\"text\":\"nearly there\"}"),
        "{said}"
    );
}

#[test]
fn a_workflow_that_hears_nothing_is_no_place_for_a_page() {
    let src = "use roles { client }\nworkflow n(of: Int) -> Int {\n  expose \"/n\" as client { open: yes  ag_ui: yes }\n  return of\n}";
    let errs = Program::parse(src).err().unwrap_or_default().join("\n");
    assert!(errs.contains("has no input that takes it"), "{errs}");
    let src = "main { say done: 1 }";
    let errs = Program::parse(src).err().unwrap_or_default().join("\n");
    assert!(errs.contains("Give the value another name"), "{errs}");
}
