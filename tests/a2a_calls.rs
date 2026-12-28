//! The calls of Agent2Agent, one by one, of an agent that is an `api` of the
//! program (`a2a: yes`); a program that such an agent calls back; and a task
//! given to one that answers as it goes on. The agent is a stand-in, which
//! says what it was sent, in the two versions of the protocol.

mod support_port;

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Sent = Arc<Mutex<Vec<(String, String, Value)>>>;

/// What the agent does with one request.
enum Does {
    Answers(Value),
    /// Its events, each after so many milliseconds; whether the connection
    /// then breaks, or the stream ends as it should.
    Streams(Vec<(u64, Value)>, bool),
    Refuses(i64),
    /// A status of HTTP, and no word of the protocol.
    Fails(u16),
}
use Does::*;

struct Agent {
    at: String,
    sent: Sent,
}

impl Agent {
    /// `old`: it speaks 0.3. `streams`: what its card says.
    fn new(
        old: bool,
        streams: bool,
        play: impl Fn(&str, &Value) -> Does + Send + Sync + 'static,
    ) -> Agent {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://127.0.0.1:{}", door.local_addr().unwrap().port());
        let can = json!({"streaming": streams, "pushNotifications": true});
        let card = match old {
            true => {
                json!({"name": "Desk", "description": "d", "version": "1", "protocolVersion": "0.3.0",
                "url": format!("{at}/rpc"), "skills": [], "capabilities": can, "defaultInputModes": ["text/plain", "application/json"]})
            }
            false => {
                json!({"name": "Desk", "description": "d", "version": "1", "skills": [], "capabilities": can,
                "defaultInputModes": ["text/plain", "application/json"], "defaultOutputModes": ["text/plain"],
                "supportedInterfaces": [{"url": format!("{at}/rpc"), "protocolBinding": "JSONRPC", "protocolVersion": "1.0"}]})
            }
        };
        let sent: Sent = Arc::default();
        let kept = sent.clone();
        let play = Arc::new(play);
        std::thread::spawn(move || {
            for stream in door.incoming().flatten() {
                let (kept, card, play) = (kept.clone(), card.clone(), play.clone());
                std::thread::spawn(move || one(stream, &kept, &card, &*play));
            }
        });
        Agent { at, sent }
    }

    fn sent(&self) -> Vec<(String, String, Value)> {
        self.sent.lock().unwrap().clone()
    }

    fn params(&self, method: &str) -> Vec<Value> {
        let of = |(m, _, p): (String, String, Value)| (m == method).then_some(p);
        self.sent().into_iter().filter_map(of).collect()
    }
}

fn one(
    mut stream: TcpStream,
    kept: &Sent,
    card: &Value,
    play: &dyn Fn(&str, &Value) -> Does,
) -> Option<()> {
    let mut r = BufReader::new(stream.try_clone().ok()?);
    let (mut line, mut heads, mut size) = (String::new(), String::new(), 0);
    r.read_line(&mut line).ok()?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).unwrap_or(0) < 3 {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            size = v.trim().parse().unwrap_or(0);
        }
        heads.push_str(&h);
    }
    let mut body = vec![0; size];
    r.read_exact(&mut body).ok()?;
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut whole = |code: u16, out: String| {
        write!(
            stream,
            "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
            out.len()
        )
        .ok()
    };
    if line.starts_with("GET /.well-known/agent-card.json ") {
        return whole(200, card.to_string());
    }
    if !line.starts_with("POST /rpc ") {
        return whole(404, "nothing here".into());
    }
    let method = body["method"].as_str().unwrap_or("").to_string();
    let does = play(&method, &body["params"]);
    kept.lock()
        .unwrap()
        .push((method, heads.to_ascii_lowercase(), body["params"].clone()));
    let id = &body["id"];
    match does {
        Answers(r) => whole(
            200,
            json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string(),
        ),
        Refuses(code) => whole(
            200,
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": "no"}})
                .to_string(),
        ),
        Fails(code) => whole(code, "{}".into()),
        Streams(events, breaks) => {
            // In pieces of HTTP/1.1, so that an end is told from a break.
            write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n").ok()?;
            for (wait, e) in events {
                std::thread::sleep(Duration::from_millis(wait));
                let data = format!(
                    "data: {}\r\n\r\n",
                    json!({"jsonrpc": "2.0", "id": id, "result": e})
                );
                write!(stream, "{:x}\r\n{data}\r\n", data.len()).ok()?;
                stream.flush().ok()?;
            }
            match breaks {
                true => None,
                false => write!(stream, "0\r\n\r\n").ok(),
            }
        }
    }
}

fn task(state: &str, more: Value) -> Value {
    let mut t = json!({"id": "T1", "contextId": "C1", "status": {"state": state}});
    for (k, v) in more.as_object().into_iter().flatten() {
        t[k] = v.clone();
    }
    t
}

fn with_text(text: &str) -> Value {
    json!({"artifacts": [{"artifactId": "a", "parts": [{"text": text}]}]})
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-a2acalls-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const TOOLS: &str = r#"
  tool ask(text: Text, context: Text? = none, task: Text? = none, item: Text? = none) -> RemoteTask rpc "SendMessage" "d"
  tool talk(text: Text) -> RemoteTask rpc "SendStreamingMessage" "d"
  tool quote(text: Text) -> Quote rpc "SendMessage" "d"
  tool words(text: Text) -> Text rpc "SendMessage" "d"
  tool look(task: Text, history: Int? = none) -> RemoteTask rpc "GetTask" "d"
  tool maybe(task: Text) -> RemoteTask? rpc "GetTask" "d"
  tool raw(task: Text) -> Json rpc "GetTask" "d"
  tool follow(task: Text) -> RemoteTask rpc "SubscribeToTask" "d"
  tool stop(task: Text) -> RemoteTask rpc "CancelTask" "d"
  tool tasks(state: RemoteState? = none, most: Int? = none) -> List<RemoteTask> rpc "ListTasks" "d"
  tool tell(task: Text, url: Text, token: Text) -> Where rpc "CreateTaskPushNotificationConfig" "d"
  tool untell(task: Text, id: Text) rpc "DeleteTaskPushNotificationConfig" "d"
"#;

fn program(at: &str, settings: &str, tools: &str, steps: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
type Quote {{ item: Text  total: Int }}
type Where {{ id: Text  task: Text  url: Text }}
api desk {{ url: "{at}"  a2a: yes  key: A2A_CALLS_KEY  {settings} {tools} }}
main() {{
  access {{ run: [owner]  decide: [owner] }}
  {steps}
}}"#
    )
}

/// How a program that makes these calls ends, and its journal.
fn played(name: &str, src: &str) -> (Outcome, String) {
    std::env::set_var("A2A_CALLS_KEY", "s3cret");
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let journal = folder(name).join("run.jsonl");
    let out = Engine::live(&p)
        .journal(&journal.to_string_lossy())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let text = std::fs::read_to_string(&journal).unwrap();
    assert!(!text.contains("s3cret"));
    (out, text)
}

fn gives(name: &str, a: &Agent, settings: &str, steps: &str, wanted: &str) {
    let (out, journal) = played(name, &program(&a.at, settings, TOOLS, steps));
    let said = match &out {
        Outcome::Done(v) => v.as_str().map_or_else(|| v.to_string(), String::from),
        other => panic!("{other:?}\n{journal}"),
    };
    assert_eq!(said, wanted, "{journal}");
}

fn fails(name: &str, a: &Agent, settings: &str, steps: &str, why: &[&str]) {
    let (out, journal) = played(name, &program(&a.at, settings, TOOLS, steps));
    let Outcome::Failed(said) = &out else {
        panic!("{out:?}\n{journal}")
    };
    for w in why {
        assert!(said.contains(w), "not `{w}`: {said}");
    }
}

/// A message sent, the task it begins looked at, gone on with and stopped,
/// in the words of either version.
#[test]
fn each_call_is_made_as_the_agent_speaks() {
    for old in [false, true] {
        let a = Agent::new(old, false, move |method, p| {
            let id = p["id"].as_str().unwrap_or("");
            let state = |new: &str, before: &str| match old {
                true => {
                    json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": before}})
                }
                false => task(new, json!({})),
            };
            match method {
                "SendMessage" => Answers(json!({"task": state("TASK_STATE_SUBMITTED", "")})),
                "message/send" => Answers(state("", "submitted")),
                "GetTask" | "tasks/get" if id == "gone" => Refuses(-32001),
                "GetTask" => Answers(task(
                    "TASK_STATE_COMPLETED",
                    json!({"artifacts": [
                    {"artifactId": "a", "parts": [{"text": "Two lines."}, {"data": {"total": 21.0}}]},
                    {"artifactId": "b", "parts": [{"url": "https://x.example/f.pdf", "filename": "f.pdf"}]}]}),
                )),
                "tasks/get" => {
                    let mut t = state("", "completed");
                    t["artifacts"] = json!([
                        {"artifactId": "a", "parts": [{"kind": "text", "text": "Two lines."}, {"kind": "data", "data": {"total": 21}}]},
                        {"artifactId": "b", "parts": [{"kind": "file", "file": {"uri": "https://x.example/f.pdf", "name": "f.pdf"}}]}]);
                    Answers(t)
                }
                "CancelTask" | "tasks/cancel" => Answers(state("TASK_STATE_CANCELED", "canceled")),
                _ => Refuses(-32601),
            }
        });
        let name = if old { "each-old" } else { "each" };
        gives(
            name,
            &a,
            "",
            r#"call ask(text: "Price it", item: "cup") -> a: RemoteTask
  call look(task: a.id, history: 0) -> b: RemoteTask
  call ask(text: "Blue", task: a.id, context: a.context) -> c: RemoteTask
  call maybe(task: "gone") -> none_there: RemoteTask?
  call stop(task: a.id) -> d: RemoteTask
  return "{a.state} {a.text}| {b.state} {b.text} {b.data.len} {b.files} | {c.state} | {none_there == none} | {d.state}""#,
            r#"submitted | completed Two lines. 1 ["https://x.example/f.pdf"] | submitted | true | canceled"#,
        );
        let sent = a.sent();
        for (_, heads, _) in &sent {
            assert!(heads.contains("authorization: bearer s3cret"), "{heads}");
            let version = if old { "0.3" } else { "1.0" };
            assert!(
                heads.contains(&format!("a2a-version: {version}")),
                "{heads}"
            );
        }
        let (say, get, stop) = match old {
            true => ("message/send", "tasks/get", "tasks/cancel"),
            false => ("SendMessage", "GetTask", "CancelTask"),
        };
        let said = a.params(say);
        assert_eq!(said.len(), 2);
        let (first, second) = (&said[0]["message"], &said[1]["message"]);
        let part = |of: &Value, i: usize, k: &str| of["parts"][i][k].clone();
        assert_eq!(part(first, 0, "text"), "Price it");
        assert_eq!(part(first, 1, "data"), json!({"item": "cup"}));
        assert!(first["taskId"].is_null() && first["contextId"].is_null());
        assert_eq!(
            (&second["taskId"], &second["contextId"]),
            (&json!("T1"), &json!("C1"))
        );
        assert_ne!(first["messageId"], second["messageId"]);
        // It is not waited for: how the task stands is asked for afterwards.
        let how = &said[0]["configuration"];
        match old {
            true => assert_eq!(
                (&how["blocking"], &first["kind"]),
                (&json!(false), &json!("message"))
            ),
            false => assert_eq!(
                (&how["returnImmediately"], &first["role"]),
                (&json!(true), &json!("ROLE_USER"))
            ),
        }
        assert_eq!(a.params(get)[0], json!({"id": "T1", "historyLength": 0}));
        assert_eq!(a.params(stop), [json!({"id": "T1"})]);
    }
}

/// `SendStreamingMessage` waits until the task is over, and gives all that
/// was said of it.
#[test]
fn a_stream_is_heard_to_its_end() {
    let grows = |n: &str, more: bool, append: bool| {
        json!({"artifactUpdate": {"taskId": "T1", "contextId": "C1", "append": append, "lastChunk": !more,
            "artifact": {"artifactId": "a", "parts": [{"text": n}]}}})
    };
    let state = |s: &str| json!({"statusUpdate": {"taskId": "T1", "contextId": "C1", "status": {"state": s}}});
    let all = vec![
        (0, json!({"task": task("TASK_STATE_SUBMITTED", json!({}))})),
        (5, state("TASK_STATE_WORKING")),
        (5, grows("One, ", true, false)),
        (5, grows("two.", false, true)),
        (5, state("TASK_STATE_COMPLETED")),
    ];
    let steps = r#"call talk(text: "Count") -> t: RemoteTask
  return "{t.id} {t.state} {t.text}""#;
    let whole = all.clone();
    let a = Agent::new(false, true, move |method, _| match method {
        "SendStreamingMessage" => Streams(whole.clone(), false),
        _ => Refuses(-32601),
    });
    gives("stream", &a, "", steps, "T1 completed One, two.");
    assert_eq!(a.sent().len(), 1);
    // A connection that breaks is no end of the task: it is looked at. The
    // message is not sent again.
    let begun = all[..3].to_vec();
    let a = Agent::new(false, true, move |method, _| match method {
        "SendStreamingMessage" => Streams(begun.clone(), true),
        "GetTask" => Answers(task("TASK_STATE_COMPLETED", with_text("One, two."))),
        _ => Refuses(-32601),
    });
    gives("stream-breaks", &a, "", steps, "T1 completed One, two.");
    let asked: Vec<String> = a.sent().into_iter().map(|s| s.0).collect();
    assert_eq!(asked, ["SendStreamingMessage", "GetTask"]);
    // One that does not stream is asked, and looked at.
    let a = Agent::new(false, false, move |method, _| match method {
        "SendMessage" => Answers(json!({"task": task("TASK_STATE_WORKING", json!({}))})),
        "GetTask" => Answers(task("TASK_STATE_COMPLETED", with_text("One, two."))),
        _ => Refuses(-32004),
    });
    gives("no-stream", &a, "", steps, "T1 completed One, two.");
}

/// Each event of a stream is given too, by itself: as the protocol has it,
/// in the words of 1.0, or as a webhook that is called back reads it.
#[test]
fn a_stream_is_given_event_by_event() {
    const EACH: &str = r#"
  tool raw(text: Text) -> List<Json> rpc "SendStreamingMessage" "d"
  tool each(text: Text) -> List<RemoteTask> rpc "SendStreamingMessage" "d"
  tool follow(task: Text) -> List<RemoteTask> rpc "SubscribeToTask" "d"
"#;
    let new = vec![
        (0, json!({"task": task("TASK_STATE_SUBMITTED", json!({}))})),
        (2, stands("TASK_STATE_WORKING")),
        (2, grows("One, ", false)),
        (2, grows("two.", true)),
        (2, stands("TASK_STATE_COMPLETED")),
    ];
    let old = vec![
        (
            0,
            json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "submitted"}}),
        ),
        (
            2,
            json!({"kind": "status-update", "taskId": "T1", "contextId": "C1", "status": {"state": "working"}, "metadata": {"step": 1}, "final": false}),
        ),
        (
            2,
            json!({"kind": "artifact-update", "taskId": "T1", "contextId": "C1", "append": false, "artifact": {"artifactId": "a", "parts": [{"kind": "text", "text": "One, "}]}}),
        ),
        (
            2,
            json!({"kind": "artifact-update", "taskId": "T1", "contextId": "C1", "append": true, "artifact": {"artifactId": "a", "parts": [{"kind": "text", "text": "two."}]}}),
        ),
        (
            2,
            json!({"kind": "status-update", "taskId": "T1", "contextId": "C1", "status": {"state": "completed"}, "final": true}),
        ),
    ];
    for (name, is_old, events) in [("events", false, new.clone()), ("events-old", true, old)] {
        let a = Agent::new(is_old, true, move |method, _| match method {
            "SendStreamingMessage" | "message/stream" => Streams(events.clone(), false),
            "SubscribeToTask" | "tasks/resubscribe" => Streams(events[1..].to_vec(), false),
            _ => Refuses(-32601),
        });
        let steps = r#"call each(text: "Count") -> all: List<RemoteTask>
  call follow(task: "T1") -> more: List<RemoteTask>
  call raw(text: "Count") -> raw: List<Json>
  let words = for t in all { yield "{t.state}:{t.text}" }
  let kinds = for e in raw { yield e.keys.join("") }
  return "{words.join(" ")} | {more.len} {more.at(1).id} | {kinds.join(" ")} | {raw.at(3).at("artifactUpdate")?.at("artifact")?.at("parts")}""#;
        let (out, journal) = played(name, &program(&a.at, "", EACH, steps));
        let Outcome::Done(v) = &out else {
            panic!("{out:?}\n{journal}")
        };
        assert_eq!(
            v,
            "submitted: working: working:One,  working:two. completed: | 4 T1 | task statusUpdate artifactUpdate artifactUpdate statusUpdate | [{\"text\":\"One, \"}]",
            "{name}"
        );
        assert_eq!(journal.contains(r#""metadata":{"step":1}"#), is_old);
    }
    // Where the stream broke off, how the task stood when it was looked at is
    // the last of them.
    let begun = new[..3].to_vec();
    let a = Agent::new(false, true, move |method, _| match method {
        "SendStreamingMessage" => Streams(begun.clone(), true),
        "GetTask" => Answers(task("TASK_STATE_COMPLETED", with_text("One, two."))),
        _ => Refuses(-32601),
    });
    let steps = r#"call each(text: "Count") -> all: List<RemoteTask>
  return "{all.len} {all.at(4).state} {all.at(4).text}""#;
    let (out, journal) = played("events-break", &program(&a.at, "", EACH, steps));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "4 completed One, two."),
        "{out:?}\n{journal}"
    );
}

/// What a message says beside its words has its own place in it, and an
/// extension goes in the header that agents ask for too.
#[test]
fn a_message_says_all_that_the_protocol_has() {
    const SAYS: &str = r#"
  tool ask(text: Text, about: List<Text> as "refers", extensions: List<Text>, urgent: Map<Text, Bool> as "message_metadata", metadata: Json) -> RemoteTask rpc "SendMessage" "d"
  tool also(text: Text, taskId: Text, contextId: Text, historyLength: Int, referenceTaskIds: List<Text>) -> RemoteTask rpc "SendStreamingMessage" "d"
"#;
    for old in [false, true] {
        let a = Agent::new(old, false, move |method, _| match method {
            "SendMessage" => Answers(json!({"task": task("TASK_STATE_COMPLETED", json!({}))})),
            "message/send" => Answers(
                json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "completed"}}),
            ),
            _ => Refuses(-32601),
        });
        let steps = r#"call ask(text: "Go on", about: ["T8", "T9"], extensions: ["https://x.example/ext/a", "https://x.example/ext/b"], urgent: { "now": true }, metadata: Json.from_json("[1]")) -> t: RemoteTask
  call also(text: "And", taskId: "T1", contextId: "C1", historyLength: 2, referenceTaskIds: ["T7"]) -> u: RemoteTask
  return "{t.state} {u.state}""#;
        let name = if old { "says-old" } else { "says" };
        let (out, journal) = played(name, &program(&a.at, "", SAYS, steps));
        assert!(
            matches!(&out, Outcome::Done(v) if v == "completed completed"),
            "{out:?}\n{journal}"
        );
        let sent = a.sent();
        let (first, second) = (&sent[0].2, &sent[1].2);
        let m = &first["message"];
        assert_eq!(m["referenceTaskIds"], json!(["T8", "T9"]));
        assert_eq!(m["metadata"], json!({"now": true}));
        assert_eq!(first["metadata"], json!([1]));
        assert_eq!(
            m["extensions"],
            json!(["https://x.example/ext/a", "https://x.example/ext/b"])
        );
        assert_eq!(m["parts"].as_array().unwrap().len(), 1);
        let head = if old {
            "x-a2a-extensions"
        } else {
            "\na2a-extensions"
        };
        let head = format!("{head}: https://x.example/ext/a, https://x.example/ext/b\r\n");
        assert!(sent[0].1.contains(&head), "{}", sent[0].1);
        assert!(!sent[1].1.contains("a2a-extensions"));
        let m = &second["message"];
        assert_eq!(
            (&m["taskId"], &m["contextId"]),
            (&json!("T1"), &json!("C1"))
        );
        assert_eq!(m["referenceTaskIds"], json!(["T7"]));
        assert_eq!(m["parts"].as_array().unwrap().len(), 1);
        assert_eq!(second["configuration"]["historyLength"], 2);
    }
}

/// `body params`: all that a call is given, said by the program in the words
/// of either version, and sent in those of the agent's.
#[test]
fn a_program_says_the_parameters_itself() {
    const OWN: &str = r#"
  tool send(params: Json) -> RemoteTask rpc "SendMessage" body params "d"
  tool get(params: Map<Text, Text>) -> RemoteTask rpc "GetTask" body params "d"
  tool tasks(params: Json) -> List<RemoteTask> rpc "ListTasks" body params "d"
  tool tell(params: Json) -> Json rpc "CreateTaskPushNotificationConfig" body params "d"
  tool told(params: Json) -> Json rpc "GetTaskPushNotificationConfig" body params "d"
"#;
    for old in [false, true] {
        let a = Agent::new(old, false, move |method, _| match method {
            "SendMessage" | "GetTask" => Answers(task("TASK_STATE_COMPLETED", json!({}))),
            "message/send" | "tasks/get" => Answers(
                json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "completed"}}),
            ),
            "ListTasks" | "tasks/list" => Answers(json!({"tasks": []})),
            _ => Answers(json!({"id": "P1", "taskId": "T1", "url": "https://me.example"})),
        });
        let steps = r#"call send(params: Json.from_json(r"""{"message": {"role": "user", "kind": "message", "parts": [{"kind": "text", "text": "old"}], "extensions": ["https://x.example/e"]}, "configuration": {"blocking": true}}""")) -> a: RemoteTask
  call send(params: Json.from_json(r"""{"message": {"messageId": "M7", "parts": [{"text": "new"}, {"data": {"n": 1}, "metadata": {"k": 2}}], "theirs": true}, "more": 5}""")) -> b: RemoteTask
  call get(params: { "id": "T1", "tenants": "x" }) -> c: RemoteTask
  call tasks(params: Json.from_json(r"""{"status": "TASK_STATE_WORKING", "pageToken": "P"}""")) -> d: List<RemoteTask>
  call tell(params: Json.from_json(r"""{"taskId": "T1", "url": "https://me.example", "authentication": {"scheme": "Basic"}}""")) -> e: Json
  call told(params: Json.from_json(r"""{"id": "T1", "pushNotificationConfigId": "P1"}""")) -> f: Json
  return "{a.state} {b.state} {c.state} {d.len}""#;
        let name = if old { "own-old" } else { "own" };
        let (out, journal) = played(name, &program(&a.at, "", OWN, steps));
        assert!(
            matches!(&out, Outcome::Done(v) if v == "completed completed completed 0"),
            "{out:?}\n{journal}"
        );
        let sent: Vec<Value> = a.sent().into_iter().map(|s| s.2).collect();
        let (m, n) = (&sent[0]["message"], &sent[1]["message"]);
        assert!(m["messageId"].as_str().is_some_and(|i| i.len() > 5), "{m}");
        assert_eq!(n["messageId"], "M7");
        assert_eq!(n["theirs"], true);
        assert_eq!(sent[1]["more"], 5);
        assert!(a.sent()[0]
            .1
            .contains("a2a-extensions: https://x.example/e\r\n"));
        match old {
            false => {
                assert_eq!(m["role"], "ROLE_USER");
                assert_eq!(m["parts"], json!([{"text": "old"}]));
                assert!(m["kind"].is_null());
                assert_eq!(
                    n["parts"][1],
                    json!({"data": {"n": 1}, "metadata": {"k": 2}})
                );
                assert_eq!(
                    sent[0]["configuration"],
                    json!({"returnImmediately": false})
                );
                assert_eq!(sent[1]["configuration"], json!({"returnImmediately": true}));
                assert_eq!(sent[3]["status"], "TASK_STATE_WORKING");
                assert_eq!(
                    sent[4],
                    json!({"taskId": "T1", "url": "https://me.example", "authentication": {"scheme": "Basic"}})
                );
                assert_eq!(sent[5], json!({"taskId": "T1", "id": "P1"}));
            }
            true => {
                assert_eq!(
                    (&n["role"], &n["kind"]),
                    (&json!("user"), &json!("message"))
                );
                assert_eq!(
                    n["parts"][1],
                    json!({"kind": "data", "data": {"n": 1}, "metadata": {"k": 2}})
                );
                assert_eq!(sent[0]["configuration"], json!({"blocking": true}));
                assert_eq!(sent[1]["configuration"], json!({"blocking": false}));
                assert_eq!(sent[3]["status"], "working");
                assert_eq!(
                    sent[4],
                    json!({"taskId": "T1", "pushNotificationConfig": {"url": "https://me.example", "authentication": {"scheme": "Basic"}}})
                );
                assert_eq!(
                    sent[5],
                    json!({"id": "T1", "pushNotificationConfigId": "P1"})
                );
            }
        }
        assert_eq!(sent[2], json!({"id": "T1", "tenants": "x"}));
        assert_eq!(sent[3]["pageToken"], "P");
        // One with no message in it is not sent.
        let steps = "call send(params: Json.from_json(\"{\\\"message\\\": 1}\")) -> a: RemoteTask\n  return a.id";
        let (out, _) = played(&format!("{name}-empty"), &program(&a.at, "", OWN, steps));
        assert!(
            matches!(&out, Outcome::Failed(why) if why.contains("`send`: `params`: it holds no message")),
            "{out:?}"
        );
        assert_eq!(a.sent().len(), 6);
    }
}

/// A tool that gives a value waits for it; one the agent will not give is let
/// go of there.
#[test]
fn a_value_is_what_the_agent_hands_over() {
    let a = Agent::new(false, false, |method, p| {
        let said = p["message"]["parts"][0]["text"].as_str().unwrap_or("");
        let mut t = task("TASK_STATE_WORKING", json!({}));
        match method {
            "SendMessage" => {
                t["id"] = json!(said.split_whitespace().next());
                Answers(json!({"task": t}))
            }
            "GetTask" => Answers(match p["id"].as_str().unwrap_or("") {
                "price" => task(
                    "TASK_STATE_COMPLETED",
                    json!({"artifacts": [{"artifactId": "a", "parts": [
                        {"text": "Here:\n```json\n{\"item\": \"cup\", \"total\": 21}\n```"}]}]}),
                ),
                "asks" => {
                    json!({"id": "asks", "contextId": "C1", "status": {"state": "TASK_STATE_INPUT_REQUIRED",
                    "message": {"messageId": "m", "role": "ROLE_AGENT", "parts": [{"text": "Which colour?"}]}}})
                }
                "fails" => {
                    json!({"id": "fails", "contextId": "C1", "status": {"state": "TASK_STATE_FAILED",
                    "message": {"messageId": "m", "role": "ROLE_AGENT", "parts": [{"text": "out of stock"}]}}})
                }
                id => {
                    t["id"] = json!(id);
                    t
                }
            }),
            "CancelTask" => Answers(task("TASK_STATE_CANCELED", json!({}))),
            _ => Refuses(-32601),
        }
    });
    let one = |tool: &str, text: &str, ty: &str| {
        format!("call {tool}(text: \"{text}\") -> v: {ty}\n  return \"{{v}}\"")
    };
    gives(
        "value",
        &a,
        "",
        "call quote(text: \"price it\") -> v: Quote\n  return \"{v.item} {v.total}\"",
        "cup 21",
    );
    // What the program says is what is sent; that it takes values is said
    // beside it.
    let asked = &a.params("SendMessage")[0];
    assert_eq!(asked["message"]["parts"], json!([{"text": "price it"}]));
    let modes = &asked["configuration"]["acceptedOutputModes"];
    assert!(modes.to_string().contains("application/json"), "{asked}");
    assert!(a.params("CancelTask").is_empty());
    fails(
        "value-asks",
        &a,
        "",
        &one("words", "asks me", "Text"),
        &[
            "asks its caller something",
            "Which colour?",
            "-> RemoteTask",
        ],
    );
    assert_eq!(a.params("CancelTask"), [json!({"id": "asks"})]);
    fails(
        "value-fails",
        &a,
        "",
        &one("words", "fails me", "Text"),
        &["failed", "out of stock"],
    );
    let began = Instant::now();
    fails(
        "value-late",
        &a,
        "timeout: 1s",
        &one("words", "never", "Text"),
        &["not done within 1s", "waited for any longer"],
    );
    assert!(began.elapsed() < Duration::from_secs(20));
    assert_eq!(a.params("CancelTask").last(), Some(&json!({"id": "never"})));
}

/// A message is sent once: whether an agent knows it again is its own to say.
/// What only reads is asked again.
#[test]
fn what_acts_is_sent_once() {
    let n = std::sync::atomic::AtomicUsize::new(0);
    let a = Agent::new(false, false, move |method, _| match method {
        "GetTask" if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0 => {
            Answers(task("TASK_STATE_WORKING", json!({})))
        }
        _ => Fails(503),
    });
    let steps = "call look(task: \"T1\") -> t: RemoteTask\n  return \"{t.state}\"";
    gives("reads-again", &a, "", steps, "working");
    assert_eq!(a.params("GetTask").len(), 2);
    let steps = "call ask(text: \"Hello\") -> t: RemoteTask\n  return \"{t.state}\"";
    fails("sent-once", &a, "", steps, &["503"]);
    assert_eq!(a.params("SendMessage").len(), 1);
}

/// An error of the protocol is read as that of any service: by its status,
/// and by what the tool says of it.
#[test]
fn an_error_of_the_protocol_has_a_status() {
    let a = Agent::new(false, false, |_, p| match p["id"].as_str() {
        Some("gone") => Refuses(-32001),
        _ => Refuses(-32002),
    });
    let steps = |id: &str| {
        format!("call stop(task: \"{id}\") -> t: RemoteTask? {{ on fail {{ skip }} }}\n  return \"{{work(t).failure?.status ?? 0}}\"")
    };
    gives("status-404", &a, "", &steps("gone"), "404");
    gives("status-409", &a, "", &steps("done"), "409");
}

/// All of a list, however many answers it takes, up to `most`.
#[test]
fn a_list_is_asked_for_to_its_end() {
    let a = Agent::new(false, false, |_, p| {
        let from = p["pageToken"]
            .as_str()
            .map_or(0, |t| t.parse::<u64>().unwrap());
        let some: Vec<Value> = (from..(from + 2).min(5))
            .map(|n| json!({"id": format!("T{n}"), "contextId": "C1", "status": {"state": "TASK_STATE_WORKING"}}))
            .collect();
        let next = if from + 2 < 5 {
            (from + 2).to_string()
        } else {
            String::new()
        };
        Answers(json!({"tasks": some, "nextPageToken": next, "pageSize": 2, "totalSize": 5}))
    });
    let steps = |args: &str| {
        format!("call tasks({args}) -> l: List<RemoteTask>\n  return \"{{l.map(t => t.id)}}\"")
    };
    gives("list", &a, "", &steps(""), r#"["T0","T1","T2","T3","T4"]"#);
    gives(
        "list-most",
        &a,
        "",
        &steps("state: \"working\", most: 3"),
        r#"["T0","T1","T2"]"#,
    );
    let last = a.params("ListTasks").pop().unwrap();
    assert_eq!(last["status"], "TASK_STATE_WORKING");
}

/// Where an agent is to call, set and unset by hand.
#[test]
fn an_address_to_call_is_set_and_taken_back() {
    for old in [false, true] {
        let a = Agent::new(old, false, move |method, p| match method {
            "CreateTaskPushNotificationConfig" => {
                let mut had = p.clone();
                had["id"] = json!("n1");
                Answers(had)
            }
            "tasks/pushNotificationConfig/set" => {
                let mut had = p.clone();
                had["pushNotificationConfig"]["id"] = json!("n1");
                Answers(had)
            }
            "DeleteTaskPushNotificationConfig" => Answers(json!({})),
            "tasks/pushNotificationConfig/delete" => Answers(Value::Null),
            _ => Refuses(-32601),
        });
        gives(
            if old { "tell-old" } else { "tell" },
            &a,
            "",
            r#"call tell(task: "T1", url: "https://me.example/told", token: "tok-1") -> w: Where
  call untell(task: "T1", id: w.id)
  return "{w.id} {w.task} {w.url}""#,
            "n1 T1 https://me.example/told",
        );
        let (set, unset) = (&a.sent()[0].2, &a.sent()[1].2);
        match old {
            true => {
                let c = &set["pushNotificationConfig"];
                assert_eq!(
                    (&set["taskId"], &c["token"]),
                    (&json!("T1"), &json!("tok-1"))
                );
                assert_eq!(
                    *unset,
                    json!({"id": "T1", "pushNotificationConfigId": "n1"})
                );
            }
            false => {
                assert_eq!(
                    (&set["taskId"], &set["token"]),
                    (&json!("T1"), &json!("tok-1"))
                );
                assert_eq!(*unset, json!({"taskId": "T1", "id": "n1"}));
            }
        }
    }
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

#[test]
fn what_no_agent_takes_is_refused_before_a_run() {
    let api = |settings: &str, tool: &str| {
        format!(
            r#"
use roles {{ owner }}
signal told: RemoteTask
webhook "/told" from a2a key TOLD_KEY as owner {{ on "completed" t: RemoteTask emit told(t) }}
webhook "/other" from github key OTHER_KEY as owner {{ on any t: Json emit told(RemoteTask {{ id: "", state: "unknown", text: "", data: [], files: [] }}) }}
api desk {{ url: "https://desk.example"  {settings}
  {tool} }}
main() {{ access {{ run: [owner] }}  return "x" }}"#
        )
    };
    let yes = |tool: &str| api("a2a: yes", tool);
    let ask = r#"tool ask(text: Text) -> RemoteTask rpc "SendMessage" "d""#;
    assert!(
        Program::parse(&yes(ask)).is_ok(),
        "{:?}",
        Program::parse(&yes(ask)).err()
    );
    for (src, why) in [
        (
            yes(r#"tool ask(text: Text) -> RemoteTask rpc "SendMesage" "d""#),
            "did you mean `SendMessage`",
        ),
        (
            yes(r#"tool ask(text: Text) -> RemoteTask post "/x" "d""#),
            "each of its tools is a call of Agent2Agent",
        ),
        (
            yes(r#"tool ask(text: Text) -> HttpReply rpc "SendMessage" "d""#),
            "`HttpReply`",
        ),
        (
            yes(r#"tool ask(text: Text, task: Int) -> RemoteTask rpc "SendMessage" "d""#),
            "is a `Text`",
        ),
        (
            yes(r#"tool ask() -> RemoteTask rpc "SendMessage" "d""#),
            "nothing is in it",
        ),
        (
            yes(r#"tool look(tasks: Text) -> RemoteTask rpc "GetTask" "d""#),
            "it needs an input `task: Text`",
        ),
        (
            yes(r#"tool look(task: Text, colour: Text) -> RemoteTask rpc "GetTask" "d""#),
            "takes no `colour`",
        ),
        (
            yes(r#"tool all() -> RemoteTask rpc "ListTasks" "d""#),
            "List<RemoteTask>",
        ),
        (
            yes(r#"tool ask(text: Text) -> List<RemoteTask> rpc "SendMessage" "d""#),
            "gives each event of it with `-> List<RemoteTask>`",
        ),
        (
            yes(r#"tool ask(p: Json, task: Text) -> RemoteTask rpc "SendMessage" body p "d""#),
            "`task`: `body p` is all that \"SendMessage\" is given",
        ),
        (
            yes(r#"tool ask(p: Text) -> RemoteTask rpc "SendMessage" body p "d""#),
            "a `Json`, a map or a record",
        ),
        (
            yes(r#"tool card(p: Json) -> Json rpc "GetExtendedAgentCard" body p "d""#),
            "is given nothing",
        ),
        (
            yes(r#"tool ask(text: Text, refers: Text) -> RemoteTask rpc "SendMessage" "d""#),
            "is a list of texts",
        ),
        (
            yes(r#"tool ask(task: Text, refers: List<Text>) -> RemoteTask rpc "SendMessage" "d""#),
            "nothing is in it",
        ),
        (
            yes(r#"tool set(task: Text) -> Json rpc "CreateTaskPushNotificationConfig" "d""#),
            "says where to call",
        ),
        (api("a2a: 2.0", ask), "1.0"),
        (
            api("a2a: yes call_back: \"/tolt\"", ask),
            "did you mean `/told`",
        ),
        (api("a2a: yes call_back: \"/other\"", ask), "is of `github`"),
        (api("call_back: \"/told\"", ask), "a2a: yes"),
        (
            api(
                "a2a: yes call_back: \"/told\"",
                r#"tool look(task: Text) -> RemoteTask rpc "GetTask" "d""#,
            ),
            "no tool does either",
        ),
        (
            api("a2a: yes  key: K  query: \"k\"", ask),
            "never in its address",
        ),
        (
            yes(ask).replace("on \"completed\"", "on \"complete\""),
            "did you mean `completed`",
        ),
    ] {
        refused(&src, why);
    }
    let task = |by: &str, which: &str| {
        format!(
            r#"
use roles {{ owner }}
agent far {{ provider: remote  url: "https://desk.example" }}
agent near {{ provider: anthropic  model: "claude-haiku-5-5" }}
main(n: Int = 1) {{
  access {{ run: [owner]  decide: [owner] }}
  task quote -> q: Text {{ by: {by}  goal: "Price it"  conversation: {which}  ensure q != "" }}
  return q
}}"#
        )
    };
    refused(&task("near", "\"C1\""), "that a `remote` agent keeps");
    refused(&task("far", "n"), "`conversation: n`");
    refused(
        &task("far", "\"C1\"  conversation: \"C2\""),
        "says `conversation:` once",
    );
    assert!(Program::parse(&task("far", "none")).is_ok());
}

// ---- called back ----

/// Kills the server when a test ends.
struct Served(std::process::Child, String);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn call(method: &str, url: &str, heads: &[(&str, &str)], body: Value) -> (u16, String) {
    let mut r = ureq::request(method, url);
    for (n, v) in heads {
        r = r.set(n, v);
    }
    let came = match body.is_null() {
        true => r.call(),
        false => r.send_string(&body.to_string()),
    };
    match came {
        Ok(a) => (a.status(), a.into_string().unwrap()),
        Err(ureq::Error::Status(c, a)) => (c, a.into_string().unwrap()),
        Err(e) => panic!("{method} {url}: {e}"),
    }
}

fn told_program(at: &str) -> String {
    format!(
        r#"
use roles {{ owner, desk }}
signal told: RemoteTask
webhook "/told" from a2a key TOLD_KEY as desk {{
  on "completed", "failed" t: RemoteTask emit told(t)
}}
api far {{
  url: "{at}"
  a2a: yes
  call_back: "/told"
  tool ask_far(text: Text) -> RemoteTask rpc "SendMessage" "d"
}}
workflow main(text: Text) -> Text {{
  access {{ run: [owner] }}
  call ask_far(text: text) -> a: RemoteTask
  wait for signal told where t.id == a.id timeout 1m -> t
  return "{{t?.state ?? "unknown"}} {{t?.text ?? ""}}"
}}
test "told" {{
  tool ask_far returns {{ id: "T1", state: "submitted", text: "", data: [], files: [] }}
  webhook "/told" "completed" {{ id: "T1", text: "Eleven" }}
  run main(text: "Price it") as owner
  expect result == "completed Eleven"
}}
test "refused" {{
  tool ask_far returns {{ id: "T1", state: "submitted", text: "", data: [], files: [] }}
  webhook "/told" "failed" {{ id: "T1", text: "out of stock" }}
  run main(text: "Price it") as owner
  expect result == "failed out of stock"
}}
"#
    )
}

/// Where the program is reached goes with the message, and the key it is to
/// show; what the agent then says is heard once, from whoever has the key.
#[test]
fn an_agent_calls_back() {
    for old in [false, true] {
        let a = Agent::new(old, false, |method, _| match method {
            "SendMessage" => Answers(json!({"task": task("TASK_STATE_SUBMITTED", json!({}))})),
            "message/send" => Answers(
                json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "submitted"}}),
            ),
            _ => Refuses(-32601),
        });
        let dir = folder(if old { "back-old" } else { "back" });
        let main = dir.join("main.leash");
        std::fs::write(&main, told_program(&a.at)).unwrap();
        let bin = env!("CARGO_BIN_EXE_leash");
        let tested = std::process::Command::new(bin)
            .arg("test")
            .arg(&main)
            .output()
            .unwrap();
        assert!(
            tested.status.success(),
            "{}",
            String::from_utf8_lossy(&tested.stdout)
        );

        let port = support_port::free_port();
        let mut serve = std::process::Command::new(bin);
        serve
            .args([
                "serve",
                &main.to_string_lossy(),
                "--port",
                &port.to_string(),
                "--runs",
            ])
            .arg(dir.join("runs"))
            .env("LEASH_TOKEN", "k")
            .env("TOLD_KEY", "s3same")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // One server says where it is, the other is told.
        match old {
            true => serve.env("LEASH_PUBLIC_URL", "https://me.example/leash/"),
            false => serve.env_remove("LEASH_PUBLIC_URL"),
        };
        let s = Served(serve.spawn().unwrap(), format!("http://127.0.0.1:{port}"));
        let by = Instant::now() + Duration::from_secs(30);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < by, "the server did not begin");
            std::thread::sleep(Duration::from_millis(50));
        }
        let own = [("authorization", "Bearer k")];
        let begin = json!({"workflow": "main", "as": "owner", "inputs": {"text": "Price it"}});
        let (code, run) = call("POST", &format!("{}/runs", s.1), &own, begin);
        assert_eq!(code, 201, "{run}");
        let id = serde_json::from_str::<Value>(&run).unwrap()["id"].clone();
        let id = id.as_str().unwrap();
        while a.sent().is_empty() {
            assert!(Instant::now() < by, "nothing was sent");
            std::thread::sleep(Duration::from_millis(50));
        }
        let how = &a.sent()[0].2["configuration"];
        let config = match old {
            true => &how["pushNotificationConfig"],
            false => &how["taskPushNotificationConfig"],
        };
        let there = match old {
            true => "https://me.example/leash/told".to_string(),
            false => format!("{}/told", s.1),
        };
        assert_eq!(
            (&config["url"], &config["token"]),
            (&json!(there), &json!("s3same"))
        );
        assert_eq!(config["authentication"]["credentials"], "s3same");

        let at = format!("{}/told", s.1);
        let done = match old {
            true => {
                json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "completed"},
                "artifacts": [{"artifactId": "a", "parts": [{"kind": "text", "text": "Eleven"}]}]})
            }
            false => json!({"task": task("TASK_STATE_COMPLETED", with_text("Eleven"))}),
        };
        assert_eq!(call("POST", &at, &[], done.clone()).0, 401);
        let wrong = [("x-a2a-notification-token", "other")];
        assert_eq!(call("POST", &at, &wrong, done.clone()).0, 401);
        let key = [("x-a2a-notification-token", "s3same")];
        let works = json!({"statusUpdate": {"taskId": "T1", "contextId": "C1", "status": {"state": "TASK_STATE_WORKING"}}});
        let (code, said) = call("POST", &at, &key, works);
        assert!(
            code < 300 && said.contains("\"heard\":false"),
            "{code} {said}"
        );
        assert_eq!(call("POST", &at, &key, json!({"hello": 1})).0, 400);
        // As the other header has it.
        let bearer = [("authorization", "Bearer s3same")];
        let (code, said) = call("POST", &at, &bearer, done.clone());
        assert!(
            code < 300 && !said.contains("\"heard\":false"),
            "{code} {said}"
        );
        assert!(call("POST", &at, &key, done).0 < 300);
        let run = loop {
            let (_, run) = call("GET", &format!("{}/runs/{id}", s.1), &own, Value::Null);
            if run.contains("completed Eleven") {
                break run;
            }
            assert!(Instant::now() < by, "{run}");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(!run.contains("s3same"));
        let journal =
            std::fs::read_to_string(dir.join("runs").join(format!("{id}.jsonl"))).unwrap();
        assert!(!journal.contains("s3same"));
    }
}

/// Outside a server, nothing says where the program is reached.
#[test]
fn a_program_that_is_not_served_is_not_called_back() {
    let a = Agent::new(false, false, |_, _| Refuses(-32601));
    let src = told_program(&a.at).replace(
        "workflow main(text: Text)",
        "workflow main(text: Text = \"x\")",
    );
    std::env::set_var("TOLD_KEY", "s3same");
    let (out, _) = played("not-served", &src);
    let Outcome::Failed(why) = &out else {
        panic!("{out:?}")
    };
    assert!(why.contains("LEASH_PUBLIC_URL"), "{why}");
    assert!(a.sent().is_empty());
}

// ---- a task, as it is done ----

fn given(at: &str, steps: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
agent far {{ provider: remote  url: "{at}"  timeout: 5s }}
main() {{
  access {{ run: [owner]  decide: [owner] }}
  {steps}
}}"#
    )
}

fn grows(text: &str, append: bool) -> Value {
    json!({"artifactUpdate": {"taskId": "T1", "contextId": "C1", "append": append,
        "artifact": {"artifactId": "a", "parts": [{"text": text}]}}})
}

fn stands(state: &str) -> Value {
    json!({"statusUpdate": {"taskId": "T1", "contextId": "C1", "status": {"state": state}}})
}

const COUNTS: &str = r#"task count -> c: Text { by: far  goal: "Count"  ensure c != "" }
  for s in c.sentences as it comes { say "heard {s}" }
  return "{c} in {work(count).conversation ?? "none"}""#;

/// A loop goes through the answer of a remote agent while it is being given.
#[test]
fn a_remote_agent_is_heard_as_it_goes_on() {
    let a = Agent::new(false, true, |method, _| match method {
        "SendStreamingMessage" => Streams(
            vec![
                (0, json!({"task": task("TASK_STATE_WORKING", json!({}))})),
                (10, grows("This is one. ", false)),
                (10, grows("This is \"two\". ", true)),
                (1500, grows("This is three.", true)),
                (10, stands("TASK_STATE_COMPLETED")),
            ],
            false,
        ),
        _ => Refuses(-32601),
    });
    let (out, journal) = played("comes", &given(&a.at, COUNTS));
    let Outcome::Done(v) = &out else {
        panic!("{out:?}\n{journal}")
    };
    assert_eq!(v, "This is one. This is \"two\". This is three. in C1");
    let events: Vec<Value> = journal
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let when = |kind: &str, text: &str| {
        let is = |e: &&Value| e["kind"] == kind && e["data"].to_string().contains(text);
        events
            .iter()
            .position(|e| is(&e))
            .unwrap_or_else(|| panic!("no {kind} {text}\n{journal}"))
    };
    assert!(
        when("said", "heard This is one.") < when("task.done", "This is three."),
        "{journal}"
    );
    assert!(
        when("said", "heard This is three.") > when("agent.turn", ""),
        "{journal}"
    );
}

/// A question about how the task stands that nobody answers is asked again,
/// and not the task given anew; a request that hangs for good is given up.
#[test]
fn what_nobody_answers_is_asked_again() {
    let looks = Arc::new(Mutex::new(0));
    let hung = Duration::from_secs(30);
    let a = Agent::new(false, false, move |method, _| {
        if method == "SendMessage" {
            return Answers(json!({"task": task("TASK_STATE_WORKING", json!({}))}));
        }
        let nth = {
            let mut looks = looks.lock().unwrap();
            *looks += 1;
            *looks
        };
        if nth == 2 {
            std::thread::sleep(hung);
        }
        match nth {
            1 => Answers(task("TASK_STATE_WORKING", json!({}))),
            _ => Answers(task("TASK_STATE_COMPLETED", with_text("Three."))),
        }
    });
    let quiet = |at: &str, more: &str| {
        given(at, COUNTS).replace("timeout: 5s", &format!("timeout: 2m  quiet: 1s {more}"))
    };
    let began = Instant::now();
    let (out, journal) = played("quiet", &quiet(&a.at, ""));
    let Outcome::Done(v) = &out else {
        panic!("{out:?}\n{journal}")
    };
    assert_eq!(v, "Three. in C1");
    assert!(began.elapsed() < hung);
    assert_eq!(a.params("SendMessage").len(), 1);

    let a = Agent::new(false, false, move |_, _| {
        std::thread::sleep(hung);
        Refuses(-32601)
    });
    let once = r#"on fail { notify owner "x"  abort }"#;
    let (out, journal) = played("hangs", &quiet(&a.at, once));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert!(
        journal.contains("it went quiet: nothing came for 1s"),
        "{journal}"
    );
    assert!(journal.contains(r#""kind":"transient""#), "{journal}");
    assert!(began.elapsed() < hung);
}

/// A stream that breaks is no end of the task there.
#[test]
fn a_task_outlives_its_stream() {
    let a = Agent::new(false, true, |method, _| match method {
        "SendStreamingMessage" => Streams(
            vec![
                (0, json!({"task": task("TASK_STATE_WORKING", json!({}))})),
                (10, grows("This is one. ", false)),
            ],
            true,
        ),
        "GetTask" => Answers(task(
            "TASK_STATE_COMPLETED",
            with_text("This is one. This is two."),
        )),
        _ => Refuses(-32601),
    });
    let (out, journal) = played("breaks", &given(&a.at, COUNTS));
    let Outcome::Done(v) = &out else {
        panic!("{out:?}\n{journal}")
    };
    assert_eq!(v, "This is one. This is two. in C1");
    for s in ["heard This is one.", "heard This is two."] {
        assert_eq!(journal.matches(s).count(), 1, "{s}\n{journal}");
    }
    let asked: Vec<String> = a.sent().into_iter().map(|s| s.0).collect();
    assert_eq!(asked, ["SendStreamingMessage", "GetTask"]);
}

/// One that says nothing any more is told to stop when its time is over.
#[test]
fn a_silent_stream_is_not_waited_for_longer_than_its_time() {
    let a = Agent::new(false, true, |method, _| match method {
        "SendStreamingMessage" => Streams(
            vec![
                (0, json!({"task": task("TASK_STATE_WORKING", json!({}))})),
                (60_000, stands("TASK_STATE_COMPLETED")),
            ],
            false,
        ),
        _ => Answers(task("TASK_STATE_CANCELED", json!({}))),
    });
    let src = given(&a.at, COUNTS).replace(
        "timeout: 5s",
        r#"timeout: 1s  on fail { notify owner "x"  abort }"#,
    );
    let began = Instant::now();
    let (out, journal) = played("silent", &src);
    assert!(began.elapsed() < Duration::from_secs(20));
    // A time that is over passes, as that of a task does.
    assert!(journal.contains(r#""kind":"transient""#), "{journal}");
    let Outcome::Failed(why) = &out else {
        panic!("{out:?}")
    };
    assert!(why.contains("still under way after 1s"), "{why}");
    let asked: Vec<String> = a.sent().into_iter().map(|s| s.0).collect();
    assert_eq!(asked, ["SendStreamingMessage", "CancelTask"]);
}

/// The next task goes on where the last one was, in the agent's own words
/// for it.
#[test]
fn a_task_goes_on_in_the_same_conversation() {
    let a = Agent::new(false, false, |method, p| match method {
        "SendMessage" => Answers(json!({"message": {"messageId": "m", "role": "ROLE_AGENT",
            "contextId": p["message"]["contextId"].as_str().unwrap_or("C7"), "parts": [{"text": "Yes."}]}})),
        _ => Refuses(-32601),
    });
    let steps = r#"task first -> x: Text { by: far  goal: "Have you cups?"  ensure x != "" }
  task second -> y: Text { by: far  goal: "And plates?"  conversation: work(first).conversation  ensure y != "" }
  task third -> z: Text { by: far  goal: "And forks?"  conversation: none  ensure z != "" }
  return "{work(second).conversation ?? "none"}""#;
    let (out, journal) = played("goes-on", &given(&a.at, steps));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "C7"),
        "{out:?}\n{journal}"
    );
    let said = a.params("SendMessage");
    let of = |i: usize| said[i]["message"]["contextId"].clone();
    assert_eq!(
        (of(0), of(1), of(2)),
        (Value::Null, json!("C7"), Value::Null)
    );
}

/// What an agent would tell is tried from the command line, written as a
/// `RemoteTask` or as the protocol has it.
#[test]
fn what_an_agent_told_is_tried_from_the_command_line() {
    let at = folder("told");
    let main = r#"use roles { owner }
signal told: RemoteTask
webhook "/desk" from a2a key DESK_TOLD_KEY as owner { on "completed" t: RemoteTask emit told(t) }
main() -> Text { wait for signal told timeout 1d -> t  return t?.text ?? "nothing" }
"#;
    std::fs::write(at.join("main.leash"), main).unwrap();
    std::fs::write(at.join("t.json"), r#"{"id": "t1", "text": "Bonjour"}"#).unwrap();
    let theirs = r#"{"statusUpdate": {"taskId": "t2", "contextId": "c", "status": {"state": "TASK_STATE_COMPLETED"}}}"#;
    std::fs::write(at.join("s.json"), theirs).unwrap();
    let said = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&at)
            .env_remove("DESK_TOLD_KEY")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let hook = |more: &[&str]| said(&[&["webhook", "main.leash", "/desk"], more].concat());
    let own = hook(&["--event", "completed", "--body", "t.json"]);
    assert!(own.starts_with("`completed`: heard at"), "{own}");
    assert!(
        own.contains(r#""id":"t1""#) && own.contains("Bonjour"),
        "{own}"
    );
    let theirs = hook(&["--body", "s.json"]);
    assert!(theirs.contains(r#""id":"t2""#), "{theirs}");
    let other = hook(&["--event", "failed", "--body", "t.json"]);
    assert!(other.starts_with("`failed`: no line"), "{other}");
    let needs = said(&["doctor", "main.leash"]);
    assert!(needs.contains("its calls are checked with it"), "{needs}");
}

/// An agent whose task is done at the `last`th look, and when it was asked.
fn slow(last: usize) -> (Agent, Arc<Mutex<Vec<Instant>>>) {
    let looks: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let seen = looks.clone();
    let agent = Agent::new(false, false, move |method, _| {
        let mut seen = seen.lock().unwrap();
        seen.push(Instant::now());
        match method {
            "SendMessage" => Answers(json!({"task": task("TASK_STATE_WORKING", json!({}))})),
            "GetTask" if seen.len() <= last => Answers(task("TASK_STATE_WORKING", json!({}))),
            "GetTask" => Answers(task("TASK_STATE_COMPLETED", with_text("Done."))),
            _ => Refuses(-32601),
        }
    });
    (agent, looks)
}

/// `poll`: a task is looked at as often as the program says, by an agent and
/// by a tool that waits.
#[test]
fn a_task_is_looked_at_as_often_as_the_program_says() {
    let by_agent = |at: &str, poll: &str| {
        given(
            at,
            r#"task count -> c: Text { by: far  goal: "Count"  ensure c != "" }  return c"#,
        )
        .replace("timeout: 5s", &format!("timeout: 1m  {poll}"))
    };
    let by_tool = |at: &str, poll: &str| {
        program(
            at,
            &format!("timeout: 1m  {poll}"),
            TOOLS,
            r#"call words(text: "Count") -> c: Text  return c"#,
        )
    };
    type Source<'a> = &'a dyn Fn(&str, &str) -> String;
    let ways: [(&str, Source); 2] = [("agent", &by_agent), ("tool", &by_tool)];
    for (who, src) in ways {
        // Unsaid, eight looks take more than twenty seconds.
        let (a, looks) = slow(8);
        let began = Instant::now();
        let (out, journal) = played(&format!("often-{who}"), &src(&a.at, "poll: 100ms"));
        assert!(
            matches!(&out, Outcome::Done(v) if v == "Done."),
            "{out:?}\n{journal}"
        );
        assert!(
            began.elapsed() < Duration::from_secs(12),
            "{who}: {:?}",
            began.elapsed()
        );
        assert_eq!(looks.lock().unwrap().len(), 9, "{who}");

        let (a, looks) = slow(3);
        let (out, journal) = played(&format!("seldom-{who}"), &src(&a.at, "poll: 700ms"));
        assert!(
            matches!(&out, Outcome::Done(v) if v == "Done."),
            "{out:?}\n{journal}"
        );
        let looks = looks.lock().unwrap();
        for two in looks.windows(2) {
            assert!(
                two[1] - two[0] >= Duration::from_millis(690),
                "{who}: {looks:?}"
            );
        }
        assert_eq!(looks.len(), 4, "{who}");
    }
}

#[test]
fn a_poll_that_looks_at_nothing_is_refused() {
    let agent = |settings: &str| {
        format!("use roles {{ owner }}\nfn often() -> Duration {{ 10s }}\nfn late() -> Duration {{ 2h }}\nagent far {{ {settings} }}\nmain() {{ access {{ run: [owner]  decide: [owner] }}  task t -> c: Text {{ by: far  goal: \"g\"  ensure c != \"\" }}  return c }}")
    };
    let far = |more: &str| {
        agent(&format!(
            "provider: remote  url: \"https://desk.example\"  {more}"
        ))
    };
    let api = |more: &str| {
        let ask = r#"tool ask(text: Text) -> RemoteTask rpc "SendMessage" "d""#;
        format!("use roles {{ owner }}\napi desk {{ url: \"https://desk.example\"  {more} }}\nmain() {{ access {{ run: [owner] }}  return \"x\" }}")
            .replace("ASK", ask)
    };
    for good in [
        far("poll: 10s"),
        far("poll: often()"),
        far("poll: 20m  timeout: 2h"),
        api("a2a: yes  poll: 5s  ASK"),
    ] {
        assert!(
            Program::parse(&good).is_ok(),
            "{good}\n{:?}",
            Program::parse(&good).err()
        );
    }
    for (src, why) in [
        (far("poll: 10ms"), "from 100ms to 1h: `poll: 10s`"),
        (
            far("poll: 2h  timeout: 3h"),
            "`poll` is between 100ms and 1h",
        ),
        (
            far("poll: late()  timeout: 3h"),
            "it is 2h, and `poll` takes 100ms to 1h",
        ),
        (
            far("poll: 10m"),
            "looked at every 10m (`poll`) and waited for 10m (`timeout`)",
        ),
        (
            far("poll_interval: 10s"),
            "is `poll: 10s`, not `poll_interval`",
        ),
        (
            agent("provider: anthropic  model: \"claude-haiku-5-5\"  poll: 10s"),
            "`poll` is how often an agent of another program (`provider: remote`)",
        ),
        (
            api("a2a: yes  poll: 60s  ASK"),
            "waited for 60s (`timeout`)",
        ),
        (api("a2a: yes  poll: 5s  poll: 6s  ASK"), "two `poll`"),
        (api("a2a: yes  poll_every: 5s  ASK"), "is `poll: 10s`"),
        (
            api("poll: 5s  tool look(id: Text) -> Json reads get \"/x/{id}\" \"d\""),
            "`poll` is how often an agent is asked how a task stands (`a2a: yes`)",
        ),
    ] {
        refused(&src, why);
    }
}
