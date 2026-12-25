//! Agent2Agent, both ways, over HTTP on real servers: a workflow that is an
//! agent to others (`expose { a2a: yes }`), in the two versions of the
//! protocol, and a task handed to an agent that is no Leash program
//! (`provider: remote`), played here by a stand-in that says what it was
//! sent.

mod support_port;

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-a2a-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_dir_all(&p);
    p.to_string_lossy().to_string()
}

const DESK: &str = r#"
use roles { owner, visitor }

type Quote { item: Text, total: Int }

workflow quote(item: Text, count: Int = 1) -> Quote {
  expose "/quote" as visitor {
    describe: "Prices a number of items"
    open: yes
    a2a: yes
    wait: 5s
  }
  access { run: [owner, visitor]  decide: [owner] }
  say "Pricing {count} x {item}"
  let total = count * 7
  ask visitor -> ok: Approval { label: "Is the total fine?"  show: total }
  ensure total > 0
  return Quote { item: item, total: total }
}

workflow answer(company: Text = "Nord", goal: Text) -> Text {
  expose "/desk/answer" as visitor { key: A2A_TEST_KEY  a2a: yes }
  access { decide: [owner] }
  let said = "{company} heard: {goal}"
  if goal == "break" {
    fail "the desk of {company} is closed"
  }
  if goal == "boss" {
    ask owner -> sure: Approval { label: "Let it?" }
  }
  ensure said.exists
  return said
}

workflow count(why: Text) -> Text {
  expose "/count" as visitor { key: A2A_TEST_KEY  a2a: yes }
  access { decide: [owner] }
  ask visitor -> n: Int { label: "How many?" }
  ensure n > 0
  return "{n} {why}"
}

workflow private(word: Text) -> Text {
  expose "/private" as visitor { key: A2A_TEST_KEY }
  access { decide: [owner] }
  ensure word.exists
  return word
}
"#;

/// A server of Leash, on a port of its own, for as long as the tests run.
fn serve(src: &str, runs: &str) -> String {
    std::env::set_var("A2A_TEST_KEY", "s3cret");
    let port = support_port::free_port();
    let (program, runs) = (accepted(src), scratch(runs));
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

fn server() -> String {
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| serve(DESK, "runs")).clone()
}

fn call(method: &str, url: &str, headers: &[(&str, &str)], body: Option<Value>) -> (u16, String) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(30));
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    (resp.status(), resp.into_string().unwrap_or_default())
}

const KEY: (&str, &str) = ("authorization", "Bearer s3cret");

fn rpc(at: &str, version: &str, method: &str, params: Value) -> Value {
    let (code, text) = call(
        "POST",
        &format!("{}{at}/a2a", server()),
        &[KEY, ("a2a-version", version)],
        Some(json!({"jsonrpc": "2.0", "id": "q1", "method": method, "params": params})),
    );
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{code}: {text}"));
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        (&v["jsonrpc"], &v["id"]),
        (&json!("2.0"), &json!("q1")),
        "{v}"
    );
    v
}

fn message(id: &str, parts: Value) -> Value {
    json!({"messageId": id, "role": "ROLE_USER", "parts": parts})
}

fn state(v: &Value) -> &str {
    v["result"]["task"]["status"]["state"]
        .as_str()
        .unwrap_or("")
}

#[test]
fn an_endpoint_says_it_is_an_agent() {
    let with = |set: &str| {
        format!(
            r#"
use roles {{ owner, visitor }}
workflow quote(item: Text) -> Text {{
  expose "/quote" as visitor {{ open: yes {set} }}
  access {{ decide: [owner] }}
  ensure item.exists
  return item
}}"#
        )
    };
    accepted(&with("a2a: yes"));
    accepted(&with("a2a: no"));
    refused(&with("a2a: maybe"), "`a2a` is `yes` or `no`");
}

#[test]
fn a_card_says_how_to_speak_to_it() {
    let base = server();
    let (code, text) = call(
        "GET",
        &format!("{base}/quote/.well-known/agent-card.json"),
        &[],
        None,
    );
    let card: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(code, 200);
    assert_eq!(card["name"], "quote");
    assert_eq!(card["description"], "Prices a number of items");
    assert_eq!(
        card["supportedInterfaces"][0],
        json!({"url": format!("{base}/quote/a2a"), "protocolBinding": "JSONRPC", "protocolVersion": "1.0"})
    );
    // And as a reader of the version before looks for it.
    assert_eq!(card["url"], format!("{base}/quote/a2a"));
    assert_eq!(card["preferredTransport"], "JSONRPC");
    let skill = card["skills"][0]["description"].as_str().unwrap();
    assert!(
        skill
            .contains("`item` (Text), `count` (Int, may be left out). A text alone is its `item`."),
        "{skill}"
    );
    assert!(card["securitySchemes"].is_null(), "{card}");
    // That of an endpoint with a key is read without one, and says so.
    let (code, text) = call(
        "GET",
        &format!("{base}/desk/answer/.well-known/agent-card.json"),
        &[
            ("x-forwarded-proto", "https"),
            ("host", "agents.example.com"),
        ],
        None,
    );
    let card: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(code, 200);
    assert_eq!(
        card["securitySchemes"]["token"]["httpAuthSecurityScheme"]["scheme"],
        "Bearer"
    );
    assert_eq!(card["defaultOutputModes"], json!(["text/plain"]));
    assert_eq!(card["url"], "https://agents.example.com/desk/answer/a2a");
    // The rest of it is behind the key, as before.
    for (method, at) in [("GET", "/desk/answer"), ("POST", "/desk/answer/a2a")] {
        let body = (method == "POST").then(|| json!({}));
        assert_eq!(call(method, &format!("{base}{at}"), &[], body).0, 401);
    }
    // An endpoint that does not say `a2a: yes` is no agent.
    let (code, _) = call(
        "GET",
        &format!("{base}/private/.well-known/agent-card.json"),
        &[KEY],
        None,
    );
    assert_eq!(code, 404);
    assert_eq!(
        call(
            "POST",
            &format!("{base}/private/a2a"),
            &[KEY],
            Some(json!({}))
        )
        .0,
        404
    );
    // Several agents, one root: each has a card of its own.
    let (code, text) = call(
        "GET",
        &format!("{base}/.well-known/agent-card.json"),
        &[],
        None,
    );
    assert_eq!(code, 404);
    assert!(
        text.contains("/quote/.well-known/agent-card.json")
            && text.contains("/desk/answer/.well-known/agent-card.json")
            && !text.contains("/private"),
        "{text}"
    );
    // Leash's own card points at it.
    let (_, text) = call("GET", &format!("{base}/quote"), &[], None);
    let own: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(own["calls"]["a2a"]["path"], "/quote/a2a");
}

#[test]
fn a_task_asks_is_answered_and_hands_over() {
    // A number is a double where the protocol is held as protobuf.
    let mut first = message("m-1", json!([{"data": {"item": "cup", "count": 3.0}}]));
    first["contextId"] = json!("talk-9");
    let v = rpc("/quote", "1.0", "SendMessage", json!({"message": first}));
    assert_eq!(state(&v), "TASK_STATE_INPUT_REQUIRED", "{v}");
    let t = &v["result"]["task"];
    assert_eq!(t["contextId"], "talk-9");
    let asked = &t["status"]["message"];
    assert_eq!(asked["role"], "ROLE_AGENT");
    assert_eq!(asked["taskId"], t["id"]);
    let words = asked["parts"][0]["text"].as_str().unwrap();
    assert!(
        words.starts_with("Is the total fine? (answer `approve` or `reject`)")
            && words.contains("21"),
        "{words}"
    );
    assert_eq!(
        asked["parts"][1]["data"]["choices"],
        json!(["approve", "reject"])
    );
    // The same message again is the same task; the same name on another is a mistake.
    let again = rpc("/quote", "1.0", "SendMessage", json!({"message": first}));
    assert_eq!(again["result"]["task"]["id"], t["id"]);
    let other = message("m-1", json!([{"data": {"item": "pen"}}]));
    let v = rpc("/quote", "1.0", "SendMessage", json!({"message": other}));
    assert_eq!(v["error"]["code"], -32602, "{v}");
    // An answer is one of the words offered: nothing is read into a text.
    let say = |id: &str, text: &str, context: Value| {
        let mut m = message(id, json!([{"text": text}]));
        m["taskId"] = t["id"].clone();
        m["contextId"] = context;
        rpc("/quote", "1.0", "SendMessage", json!({"message": m}))
    };
    for vague in ["yes", "I would approve it if it were cheaper"] {
        let v = say("m-2", vague, Value::Null);
        assert_eq!(v["error"]["code"], -32602, "{v}");
        assert!(v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`approve`, `reject`"));
    }
    let v = say("m-3", "approve", json!("another-talk"));
    assert_eq!(v["error"]["code"], -32602, "{v}");
    let v = say("m-4", "Approve", json!("talk-9"));
    assert_eq!(state(&v), "TASK_STATE_COMPLETED", "{v}");
    let made = &v["result"]["task"]["artifacts"];
    assert_eq!(
        made[0]["parts"][0]["data"],
        json!({"item": "cup", "total": 21})
    );
    // It has ended: nothing more is said to it, and it is there to read.
    let v = say("m-5", "approve", Value::Null);
    assert_eq!(v["error"]["code"], -32004, "{v}");
    let v = rpc("/quote", "1.0", "GetTask", json!({"id": t["id"]}));
    assert_eq!(v["result"]["status"]["state"], "TASK_STATE_COMPLETED");
    let v = rpc("/quote", "1.0", "CancelTask", json!({"id": t["id"]}));
    assert_eq!(v["error"]["code"], -32002, "{v}");
    assert_eq!(v["error"]["data"][0]["reason"], "TASK_NOT_CANCELABLE");
    let v = rpc("/quote", "1.0", "SubscribeToTask", json!({"id": t["id"]}));
    assert_eq!(v["error"]["code"], -32004, "{v}");
    // A task of one agent is no task of another.
    let v = rpc("/desk/answer", "1.0", "GetTask", json!({"id": t["id"]}));
    assert_eq!(v["error"]["code"], -32001, "{v}");
}

#[test]
fn a_text_finds_its_input() {
    let send = |id: &str, parts: Value| {
        rpc(
            "/desk/answer",
            "1.0",
            "SendMessage",
            json!({"message": message(id, parts)}),
        )
    };
    let said = |v: &Value| {
        v["result"]["task"]["artifacts"][0]["parts"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    // Alone, it is the `goal`; beside data, the input the data does not say.
    assert_eq!(
        said(&send("t-1", json!([{"text": "hello"}]))),
        "Nord heard: hello"
    );
    assert_eq!(
        said(&send(
            "t-2",
            json!([{"text": "hello"}, {"data": {"company": "Sud"}}])
        )),
        "Sud heard: hello"
    );
    // An agent that only sends texts writes the inputs as one.
    assert_eq!(
        said(&send(
            "t-3",
            json!([{"text": "{\"goal\": \"a\", \"company\": \"Est\"}"}])
        )),
        "Est heard: a"
    );
    // JSON that is not the inputs is a text like another.
    assert_eq!(
        said(&send("t-4", json!([{"text": "{\"colour\": 1}"}]))),
        "Nord heard: {\"colour\": 1}"
    );
    for (id, parts, code, why) in [
        (
            "t-5",
            json!([{"data": {"goal": "a", "colour": 1}}]),
            -32602,
            "colour",
        ),
        ("t-6", json!([{"data": {"goal": 3}}]), -32602, "goal"),
        ("t-7", json!([{"data": [1]}]), -32602, "by name"),
        (
            "t-8",
            json!([{"raw": "AAAA", "filename": "a.png"}]),
            -32005,
            "none of its inputs takes",
        ),
        ("t-9", json!([]), -32602, "at least one part"),
        ("", json!([{"text": "x"}]), -32602, "messageId"),
    ] {
        let v = send(id, parts);
        assert_eq!(v["error"]["code"], code, "{v}");
        assert!(v["error"]["message"].as_str().unwrap().contains(why), "{v}");
    }
    // A run that fails is a task that failed, with its reason.
    let v = send("t-10", json!([{"text": "break"}]));
    assert_eq!(state(&v), "TASK_STATE_FAILED", "{v}");
    assert!(v["result"]["task"]["status"]["message"]["parts"][0]["text"]
        .as_str()
        .unwrap()
        .contains("the desk of Nord is closed"));
    // A question for a value is answered with the value.
    let v = rpc(
        "/count",
        "1.0",
        "SendMessage",
        json!({"message": message("t-11", json!([{"text": "cups"}]))}),
    );
    assert_eq!(state(&v), "TASK_STATE_INPUT_REQUIRED", "{v}");
    let mut m = message("t-12", json!([{"text": "12"}]));
    m["taskId"] = v["result"]["task"]["id"].clone();
    let v = rpc("/count", "1.0", "SendMessage", json!({"message": m}));
    assert_eq!(said(&v), "12 cups", "{v}");
}

#[test]
fn what_waits_on_others_is_working_can_be_stopped_and_is_listed() {
    let mut m = message("w-1", json!([{"text": "boss"}]));
    m["contextId"] = json!("list-me");
    let began = Instant::now();
    let v = rpc(
        "/desk/answer",
        "1.0",
        "SendMessage",
        json!({"message": m, "configuration": {"returnImmediately": true}}),
    );
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "it was kept waiting"
    );
    let id = v["result"]["task"]["id"].clone();
    // The question is its owner's, not its caller's: neither shown nor answered here.
    let mut v = Value::Null;
    for _ in 0..100 {
        v = rpc("/desk/answer", "1.0", "GetTask", json!({"id": id}));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(v["result"]["status"]["state"], "TASK_STATE_WORKING", "{v}");
    assert!(!v.to_string().contains("Let it?"), "{v}");
    let mut m = message("w-2", json!([{"text": "approve"}]));
    m["taskId"] = id.clone();
    let v = rpc("/desk/answer", "1.0", "SendMessage", json!({"message": m}));
    assert_eq!(v["error"]["code"], -32004, "{v}");
    let list = |p: Value| rpc("/desk/answer", "1.0", "ListTasks", p);
    let v = list(json!({"contextId": "list-me"}));
    assert_eq!(v["result"]["totalSize"], 1, "{v}");
    assert_eq!(v["result"]["tasks"][0]["id"], id);
    let v = rpc("/desk/answer", "1.0", "CancelTask", json!({"id": id}));
    let mut last = v["result"]["status"]["state"].clone();
    for _ in 0..100 {
        if last == "TASK_STATE_CANCELED" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        let v = rpc("/desk/answer", "1.0", "GetTask", json!({"id": id}));
        last = v["result"]["status"]["state"].clone();
    }
    assert_eq!(last, "TASK_STATE_CANCELED");
    // A page at a time, the last to move first, each task once.
    for n in 0..3 {
        let m = message(&format!("page-{n}"), json!([{"text": format!("n{n}")}]));
        let mut m = m;
        m["contextId"] = json!("pages");
        rpc("/desk/answer", "1.0", "SendMessage", json!({"message": m}));
        std::thread::sleep(Duration::from_millis(20));
    }
    let one = list(json!({"contextId": "pages", "pageSize": 2, "includeArtifacts": true}));
    let two = list(
        json!({"contextId": "pages", "pageSize": 2, "pageToken": one["result"]["nextPageToken"]}),
    );
    assert_eq!(one["result"]["tasks"].as_array().unwrap().len(), 2, "{one}");
    assert_eq!(two["result"]["tasks"].as_array().unwrap().len(), 1, "{two}");
    assert_eq!(two["result"]["nextPageToken"], "", "{two}");
    assert_eq!(two["result"]["totalSize"], 3, "{two}");
    assert_eq!(
        one["result"]["tasks"][0]["artifacts"][0]["parts"][0]["text"],
        "Nord heard: n2"
    );
    assert!(two["result"]["tasks"][0]["artifacts"].is_null(), "{two}");
    let v = list(json!({"contextId": "pages", "status": "TASK_STATE_FAILED"}));
    assert_eq!(v["result"]["totalSize"], 0, "{v}");
    for bad in [
        json!({"pageSize": 0}),
        json!({"pageToken": "x"}),
        json!({"statusTimestampAfter": "soon"}),
    ] {
        assert_eq!(list(bad)["error"]["code"], -32602);
    }
    // Where anyone may call, nobody is shown what others began.
    let v = rpc("/quote", "1.0", "ListTasks", json!({}));
    assert_eq!(v["error"]["code"], -32004, "{v}");
}

#[test]
fn what_is_not_the_protocol_is_refused_as_it_says() {
    let base = server();
    for (version, method, code) in [
        ("1.0", "Dance", -32601),
        ("1.0", "message/send", -32601),
        ("2.0", "SendMessage", -32009),
        ("1.0", "CreateTaskPushNotificationConfig", -32003),
        ("0.3", "tasks/pushNotificationConfig/set", -32003),
        ("1.0", "GetExtendedAgentCard", -32004),
        ("1.0", "GetTask", -32602),
    ] {
        let v = rpc("/quote", version, method, json!({}));
        assert_eq!(v["error"]["code"], code, "{method}: {v}");
    }
    let raw = |body: &str| {
        let r = ureq::post(&format!("{base}/quote/a2a"))
            .send_string(body)
            .unwrap();
        serde_json::from_str::<Value>(&r.into_string().unwrap()).unwrap()
    };
    assert_eq!(raw("{")["error"]["code"], -32700);
    assert_eq!(raw("[]")["error"]["code"], -32600);
    assert_eq!(
        raw("{\"method\": \"SendMessage\"}")["error"]["code"],
        -32600
    );
    assert_eq!(call("GET", &format!("{base}/quote/a2a"), &[], None).0, 405);
}

/// The events of a stream: what each `data:` line holds.
fn events(at: &str, version: &str, method: &str, params: Value) -> Vec<Value> {
    let r = ureq::post(&format!("{}{at}/a2a", server()))
        .timeout(Duration::from_secs(30))
        .set(KEY.0, KEY.1)
        .set("a2a-version", version)
        .send_string(
            &json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string(),
        )
        .unwrap();
    assert_eq!(r.header("content-type"), Some("text/event-stream"));
    BufReader::new(r.into_reader())
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| l.strip_prefix("data: ").map(String::from))
        .map(|l| serde_json::from_str::<Value>(&l).unwrap())
        .inspect(|v| assert_eq!(v["id"], 7, "{v}"))
        .map(|v| v["result"].clone())
        .collect()
}

#[test]
fn a_stream_tells_a_task_as_it_happens() {
    let seen = events(
        "/quote",
        "1.0",
        "SendStreamingMessage",
        json!({"message": message("s-1", json!([{"text": "cup"}]))}),
    );
    assert!(seen[0]["task"]["id"].is_string(), "{seen:?}");
    let last = seen.last().unwrap();
    // The line closes on a question: it is the caller's turn.
    let status = match last["task"].is_object() {
        true => &last["task"]["status"],
        false => &last["statusUpdate"]["status"],
    };
    assert_eq!(status["state"], "TASK_STATE_INPUT_REQUIRED", "{seen:?}");
    let mut m = message("s-2", json!([{"text": "approve"}]));
    m["taskId"] = seen[0]["task"]["id"].clone();
    let seen = events(
        "/quote",
        "1.0",
        "SendStreamingMessage",
        json!({"message": m}),
    );
    let whole = json!(seen).to_string();
    assert!(
        whole.contains("TASK_STATE_COMPLETED") && whole.contains("\"total\":7"),
        "{whole}"
    );
    // The version before: what kind of thing each is, and which is the last.
    let seen = events(
        "/quote",
        "0.3",
        "message/stream",
        json!({"message": {"kind": "message", "messageId": "s-3", "role": "user", "parts": [{"kind": "text", "text": "pen"}]}}),
    );
    assert_eq!(seen[0]["kind"], "task", "{seen:?}");
    let last = seen.last().unwrap();
    assert_eq!(last["status"]["state"], "input-required", "{seen:?}");
    if last["kind"] == "status-update" {
        assert_eq!(last["final"], true, "{seen:?}");
    }
}

#[test]
fn the_version_before_is_spoken_too() {
    // It has no header to say so: its methods are named otherwise.
    let v = rpc(
        "/quote",
        "",
        "message/send",
        json!({"message": {"kind": "message", "messageId": "o-1", "role": "user", "parts": [{"kind": "data", "data": {"item": "cup"}}]},
            "configuration": {"blocking": true}}),
    );
    let t = &v["result"];
    assert_eq!(
        (&t["kind"], &t["status"]["state"]),
        (&json!("task"), &json!("input-required")),
        "{v}"
    );
    assert_eq!(t["status"]["message"]["parts"][0]["kind"], "text");
    let v = rpc(
        "/quote",
        "0.3",
        "message/send",
        json!({"message": {"messageId": "o-2", "taskId": t["id"], "role": "user", "parts": [{"kind": "text", "text": "approve"}]}}),
    );
    assert_eq!(v["result"]["status"]["state"], "completed", "{v}");
    assert_eq!(
        v["result"]["artifacts"][0]["parts"][0],
        json!({"kind": "data", "data": {"item": "cup", "total": 7}})
    );
    let v = rpc("/quote", "0.3", "tasks/get", json!({"id": t["id"]}));
    assert_eq!(v["result"]["kind"], "task", "{v}");
}

/// What a server of the program at `path` answers at each address, begun as
/// the command line begins it.
fn served(path: &str, public: Option<&str>, asked: &[&str]) -> Vec<(u16, Value)> {
    let port = support_port::free_port();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
    command
        .args(["serve", path, "--port", &port.to_string()])
        .args(["--runs", &format!("{path}-runs")])
        .env_remove("LEASH_PUBLIC_URL")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(url) = public {
        command.env("LEASH_PUBLIC_URL", url);
    }
    let mut child = command.spawn().unwrap();
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = std::panic::catch_unwind(|| {
        asked
            .iter()
            .map(|at| call("GET", &format!("http://127.0.0.1:{port}{at}"), &[], None))
            .map(|(code, text)| {
                let text = text.replace(&format!("http://127.0.0.1:{port}"), "HERE");
                (code, serde_json::from_str(&text).unwrap_or(Value::Null))
            })
            .collect()
    });
    let _ = child.kill();
    let _ = child.wait();
    got.unwrap()
}

const ONE: &str = r#"
use roles { owner, visitor }
workflow quote(item: Text) -> Text {
  expose "/quote" as visitor { open: yes  a2a: yes }
  access { decide: [owner] }
  ensure item.exists
  return item
}"#;

#[test]
fn an_address_a_server_is_told_is_the_one_it_gives() {
    let dir = scratch("public");
    std::fs::create_dir_all(&dir).unwrap();
    let file = format!("{dir}/one.leash");
    std::fs::write(&file, ONE).unwrap();
    // The one agent of a server is also at its root.
    let got = served(
        &file,
        Some("https://agents.example.com/leash/"),
        &["/.well-known/agent-card.json"],
    );
    assert_eq!(got[0].0, 200, "{got:?}");
    assert_eq!(
        got[0].1["url"],
        "https://agents.example.com/leash/quote/a2a"
    );
}

/// A member of a workspace is under a path of its own, and its card says so.
#[test]
fn a_member_s_agent_is_called_under_its_member() {
    let dir = scratch("desk");
    for m in ["a", "b"] {
        std::fs::create_dir_all(format!("{dir}/{m}")).unwrap();
    }
    std::fs::write(
        format!("{dir}/workspace.leash"),
        "workspace desk {\n  members: [\"a\", \"b\"]\n}\n",
    )
    .unwrap();
    std::fs::write(format!("{dir}/a/main.leash"), ONE).unwrap();
    std::fs::write(
        format!("{dir}/b/main.leash"),
        "use roles { owner }\nmain() -> Text { access { decide: [owner] } return \"b\" }\n",
    )
    .unwrap();
    let got = served(
        &dir,
        None,
        &[
            "/.well-known/agent-card.json",
            "/members/a/.well-known/agent-card.json",
            "/members/a/quote/.well-known/agent-card.json",
            "/members/b/.well-known/agent-card.json",
        ],
    );
    for (code, card) in &got[..3] {
        assert_eq!(*code, 200, "{got:?}");
        assert_eq!(card["url"], "HERE/members/a/quote/a2a");
    }
    assert_ne!(got[3].0, 200, "{got:?}");
}

// ---- a task handed to an agent of another kind ----

type Sent = Arc<Mutex<Vec<(String, String, Value)>>>;

/// An agent that is no Leash program. `card` is what it says of itself
/// (`BASE` is its address), and `play` answers a method: a result, or
/// nothing for one it does not know.
fn other(
    card: Value,
    play: impl Fn(&str, &Value, usize) -> Option<Value> + Send + 'static,
) -> (String, Sent) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", door.local_addr().unwrap().port());
    let sent: Sent = Arc::default();
    let (kept, at) = (sent.clone(), base.clone());
    std::thread::spawn(move || {
        let mut n = 0;
        for stream in door.incoming().flatten() {
            let mut stream = stream;
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let (mut line, mut heads, mut size) = (String::new(), String::new(), 0);
            let _ = r.read_line(&mut line);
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
            let _ = r.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let (code, out) = if line.starts_with("GET /.well-known/agent-card.json ") {
                (200, card.to_string().replace("BASE", &at))
            } else if line.starts_with("POST ") {
                let method = body["method"].as_str().unwrap_or("").to_string();
                kept.lock().unwrap().push((
                    method.clone(),
                    format!("{line}{heads}"),
                    body["params"].clone(),
                ));
                n += 1;
                let out = match play(&method, &body["params"], n) {
                    Some(r) => json!({"jsonrpc": "2.0", "id": body["id"], "result": r}),
                    None => {
                        json!({"jsonrpc": "2.0", "id": body["id"], "error": {"code": -32601, "message": "no such method"}})
                    }
                };
                (200, out.to_string())
            } else {
                (404, "nothing here".into())
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
                out.len()
            );
        }
    });
    (base, sent)
}

fn card(version: &str) -> Value {
    json!({"name": "Desk", "description": "d", "version": "1", "skills": [], "capabilities": {},
    "defaultInputModes": ["text/plain", "application/json"], "defaultOutputModes": ["text/plain"],
    "supportedInterfaces": [
        {"url": "BASE/grpc", "protocolBinding": "GRPC", "protocolVersion": "1.0"},
        {"url": "BASE/rpc", "protocolBinding": "JSONRPC", "protocolVersion": version},
    ]})
}

fn task(state: &str, more: Value) -> Value {
    let mut t = json!({"id": "T1", "contextId": "C1", "status": {"state": state}});
    for (k, v) in more.as_object().into_iter().flatten() {
        t[k] = v.clone();
    }
    t
}

/// A run that hands one task to the agent at `base`: how it ended, and why
/// each attempt that failed did.
fn hand(base: &str, wants: &str, settings: &str, name: &str) -> (Outcome, String, String) {
    std::env::set_var("A2A_TEST_KEY", "s3cret");
    let src = format!(
        r#"
use roles {{ owner }}
type Quote {{ item: Text, total: Int }}
agent desk(item: Text) {{
  provider: remote
  url: "{base}"
  {settings}
  on fail {{ retry 1  notify owner "nothing came"  abort }}
}}
main(item: Text = "cup") {{
  access {{ decide: [owner] }}
  task quote -> q: {wants} {{ by: desk(item)  goal: "Price it"  {ensure} }}
  ensure q.exists
  return "{{q}}"
}}"#,
        ensure = if wants == "Quote" {
            "ensure q.total > 0"
        } else {
            "ensure q.exists"
        }
    );
    let journal = scratch(name);
    let out = Engine::live(&accepted(&src))
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let text = std::fs::read_to_string(&journal).unwrap();
    let why = text
        .lines()
        .filter(|l| l.contains("\"task.attempt_failed\"") || l.contains("\"task.failed\""))
        .collect::<Vec<_>>()
        .join("\n");
    (out, why, text)
}

#[test]
fn a_task_is_handed_to_an_agent_of_another_kind() {
    let (base, sent) = other(card("1.0"), |method, _, n| match method {
        "SendMessage" => Some(json!({"task": task("TASK_STATE_SUBMITTED", json!({}))})),
        "GetTask" if n < 3 => Some(task("TASK_STATE_WORKING", json!({}))),
        "GetTask" => Some(task(
            "TASK_STATE_COMPLETED",
            json!({"artifacts": [{"artifactId": "a", "parts": [
            {"text": "Here it is"}, {"data": {"item": "cup", "total": 21.0}}]}]}),
        )),
        _ => None,
    });
    let (out, why, _) = hand(&base, "Quote", "key: A2A_TEST_KEY", "other.jsonl");
    assert!(
        matches!(&out, Outcome::Done(v) if v.to_string().contains("21")),
        "{out:?}\n{why}"
    );
    let sent = sent.lock().unwrap();
    let (method, heads, params) = &sent[0];
    let heads = heads.to_ascii_lowercase();
    assert_eq!(method, "SendMessage");
    assert!(heads.starts_with("post /rpc "), "{heads}");
    assert!(heads.contains("a2a-version: 1.0"), "{heads}");
    assert!(heads.contains("authorization: bearer s3cret"), "{heads}");
    let m = &params["message"];
    assert_eq!(m["role"], "ROLE_USER");
    assert_eq!(params["configuration"]["returnImmediately"], true);
    // The task in words, its shape, and what the agent is given.
    let text = m["parts"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("Price it")
            && text.contains("q.total > 0")
            && text.contains("Answer with JSON"),
        "{text}"
    );
    assert!(
        !text.contains("submit") && !text.contains("What you can read"),
        "{text}"
    );
    assert_eq!(m["parts"][1]["data"], json!({"item": "cup"}));
    assert_eq!(sent.iter().filter(|(m, ..)| m == "SendMessage").count(), 1);
}

/// What a remote agent, or what stands before it, wants said in every request.
#[test]
fn headers_of_its_own_go_with_every_request() {
    let (base, sent) = other(card("1.0"), |method, _, _| match method {
        "SendMessage" => Some(json!({"task": task("TASK_STATE_SUBMITTED", json!({}))})),
        _ => Some(task(
            "TASK_STATE_COMPLETED",
            json!({"artifacts": [{"artifactId": "a", "parts": [
            {"data": {"item": "cup", "total": 21.0}}]}]}),
        )),
    });
    let (out, why, journal) = hand(
        &base,
        "Quote",
        "headers { \"X-Team\": \"growth\"  \"X-Door\": A2A_TEST_KEY }",
        "headers.jsonl",
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}\n{why}");
    let sent = sent.lock().unwrap();
    assert!(sent.len() >= 2);
    for (method, heads, _) in sent.iter() {
        let heads = heads.to_ascii_lowercase();
        assert!(
            heads.contains("x-team: growth") && heads.contains("x-door: s3cret"),
            "{method}: {heads}"
        );
    }
    // The machine's own value is in no record.
    assert!(!journal.contains("s3cret"));
}

#[test]
fn and_to_one_that_speaks_the_version_before() {
    let old = json!({"name": "Desk", "description": "d", "version": "1", "protocolVersion": "0.3.0",
        "url": "BASE/rpc", "skills": [], "capabilities": {}, "defaultInputModes": ["text/plain"],
        "securitySchemes": {"k": {"type": "apiKey", "in": "header", "name": "X-Agent-Key"}}});
    let (base, sent) = other(old, |method, _, _| match method {
        "message/send" => Some(
            json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "working"}}),
        ),
        "tasks/get" => Some(
            json!({"kind": "task", "id": "T1", "contextId": "C1", "status": {"state": "completed"},
            "artifacts": [{"artifactId": "a", "parts": [{"kind": "text", "text": "```json\n{\"item\": \"cup\", \"total\": 7}\n```"}]}]}),
        ),
        _ => None,
    });
    let (out, why, journal) = hand(&base, "Quote", "key: A2A_TEST_KEY", "older.jsonl");
    assert!(
        matches!(&out, Outcome::Done(v) if v.to_string().contains('7')),
        "{out:?}\n{why}"
    );
    let sent = sent.lock().unwrap();
    let (_, heads, params) = &sent[0];
    // Its key goes in the header it names, and in no other.
    let heads = heads.to_ascii_lowercase();
    assert!(
        heads.contains("x-agent-key: s3cret") && !heads.contains("authorization"),
        "{heads}"
    );
    assert!(!journal.contains("s3cret"));
    let m = &params["message"];
    assert_eq!(
        (&m["kind"], &m["role"]),
        (&json!("message"), &json!("user"))
    );
    // It takes texts only, so what it is given is in the text.
    assert_eq!(m["parts"].as_array().unwrap().len(), 1, "{m}");
    assert!(
        m["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("{\"item\":\"cup\"}"),
        "{m}"
    );
    assert_eq!(params["configuration"]["blocking"], false);
}

#[test]
fn a_result_that_does_not_hold_is_sent_back() {
    let (base, sent) = other(card("1.0"), |method, params, _| {
        let told = params["message"]["parts"][0]["text"].as_str().unwrap_or("");
        let total = if told.contains("Your earlier attempts at this task were rejected") {
            7
        } else {
            0
        };
        (method == "SendMessage").then(|| {
            json!({"message": {"messageId": "x", "role": "ROLE_AGENT", "parts": [{"data": {"item": "cup", "total": total}}]}})
        })
    });
    let (out, why, _) = hand(&base, "Quote", "", "sent-back.jsonl");
    assert!(
        matches!(&out, Outcome::Done(v) if v.to_string().contains('7')),
        "{out:?}\n{why}"
    );
    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_ne!(
        sent[0].2["message"]["messageId"],
        sent[1].2["message"]["messageId"]
    );
}

#[test]
fn a_task_that_does_not_end_well_says_why() {
    let ends = |state: &'static str, say: &'static str| {
        move |method: &str, _: &Value, _: usize| {
            matches!(method, "SendMessage" | "CancelTask").then(|| {
                json!({"task": task(state, json!({"status": {"state": state, "message": {"messageId": "x", "role": "ROLE_AGENT", "parts": [{"text": say}]}}}))})
            })
        }
    };
    for (state, say, why) in [
        (
            "TASK_STATE_FAILED",
            "out of stock",
            "failed: \\\"out of stock\\\"",
        ),
        ("TASK_STATE_REJECTED", "not my trade", "was refused there"),
        (
            "TASK_STATE_AUTH_REQUIRED",
            "sign in",
            "asks its caller to sign in",
        ),
        (
            "TASK_STATE_INPUT_REQUIRED",
            "Which colour?",
            "asks its caller something: \\\"Which colour?\\\"",
        ),
        ("TASK_STATE_COMPLETED", "", "handed nothing over"),
        ("TASK_STATE_WORKING", "", "still under way after 2s"),
    ] {
        let (base, sent) = other(card("1.0"), move |m, p, n| match m {
            "GetTask" => Some(task(state, json!({}))),
            _ => ends(state, say)(m, p, n),
        });
        let (out, reasons, _) = hand(&base, "Text", "timeout: 2s", "badly.jsonl");
        assert!(matches!(&out, Outcome::Failed(_)), "{state}: {out:?}");
        assert!(reasons.contains(why), "{state}: {why}\n{reasons}");
        // What is left under way there is told to stop.
        let left = matches!(
            state,
            "TASK_STATE_AUTH_REQUIRED" | "TASK_STATE_INPUT_REQUIRED" | "TASK_STATE_WORKING"
        );
        let stopped = sent
            .lock()
            .unwrap()
            .iter()
            .any(|(m, _, p)| m == "CancelTask" && p["id"] == "T1");
        assert_eq!(stopped, left, "{state}");
    }
}

#[test]
fn a_card_sends_no_task_elsewhere() {
    let mut far = card("1.0");
    far["supportedInterfaces"][1]["url"] = json!("https://desk.other.example/rpc");
    let (base, sent) = other(far, |_, _, _| None);
    let (_, why, _) = hand(&base, "Text", "key: A2A_TEST_KEY", "elsewhere.jsonl");
    assert!(why.contains("another host"), "{why}");
    assert!(sent.lock().unwrap().is_empty());
    let mut only = card("1.0");
    only["supportedInterfaces"].as_array_mut().unwrap().pop();
    let (base, _) = other(only, |_, _, _| None);
    let (_, why, _) = hand(&base, "Text", "", "grpc.jsonl");
    assert!(why.contains("over GRPC 1.0"), "{why}");
}

/// A run that hands one task to the agent at `base`, and answers what it
/// asks by a workflow of its own.
fn answering(base: &str, answers: &str, name: &str) -> (Outcome, String) {
    std::env::set_var("A2A_TEST_KEY", "s3cret");
    let src = format!(
        r#"
use roles {{ owner }}
agent desk(item: Text) {{
  provider: remote
  url: "{base}"
  key: A2A_TEST_KEY
  timeout: 20s
  on fail {{ notify owner "nothing came"  abort }}
}}
workflow reply(question: Text, choices: List<Text>, order: Text) -> Text {{
  {answers}
}}
main(item: Text = "cup") {{
  access {{ decide: [owner] }}
  task quote -> q: Text {{ by: desk(item)  goal: "Price it"  questions: reply(order: "o7")  ensure q.exists }}
  return "{{q}}"
}}"#
    );
    let journal = scratch(name);
    let out = Engine::live(&accepted(&src))
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    (out, std::fs::read_to_string(&journal).unwrap())
}

fn asking(which: &str, say: &str) -> Value {
    json!({"status": {"state": "TASK_STATE_INPUT_REQUIRED", "message":
        {"messageId": which, "role": "ROLE_AGENT", "parts": [{"text": say}]}}})
}

/// What it asks is answered by the program, in the same task: once, although
/// it is still seen to ask for a moment after.
#[test]
fn what_it_asks_is_answered_in_the_same_task() {
    let seen = std::cell::Cell::new(0);
    let (base, sent) = other(card("1.0"), move |method, params, _| {
        let said = params["message"]["parts"][0]["text"].as_str().unwrap_or("");
        let colour = || task("TASK_STATE_INPUT_REQUIRED", asking("m1", "Which colour?"));
        let size = || task("TASK_STATE_INPUT_REQUIRED", asking("m2", "Which size?"));
        let now = seen.get();
        match method {
            "SendMessage" => {
                seen.set(match said {
                    "blue for o7" => 1,
                    "big" => 3,
                    _ => 0,
                });
                Some(json!({"task": if seen.get() == 3 { size() } else { colour() }}))
            }
            "GetTask" => {
                seen.set(if now == 1 || now == 3 { now + 1 } else { now });
                Some(match now {
                    0 | 1 => colour(),
                    2 | 3 => size(),
                    _ => task(
                        "TASK_STATE_COMPLETED",
                        json!({"artifacts": [{"artifactId": "a", "parts": [{"text": "21, blue and big"}]}]}),
                    ),
                })
            }
            _ => None,
        }
    });
    let (out, journal) = answering(
        &base,
        r#"if question == "Which colour?" { return "blue for {order}" }
  ensure question == "Which size?"
  ensure choices.is_empty
  return "big""#,
        "answers.jsonl",
    );
    assert!(
        matches!(&out, Outcome::Done(v) if v == "21, blue and big"),
        "{out:?}\n{journal}"
    );
    let sent = sent.lock().unwrap();
    let told: Vec<&Value> = (sent.iter().filter(|(m, ..)| m == "SendMessage"))
        .map(|(_, _, p)| &p["message"])
        .collect();
    assert_eq!(told.len(), 3, "{told:#?}");
    assert!(told[0]["taskId"].is_null());
    for m in &told[1..] {
        assert_eq!(
            (&m["taskId"], &m["contextId"]),
            (&json!("T1"), &json!("C1"))
        );
        assert_eq!(m["parts"].as_array().unwrap().len(), 1, "{m}");
    }
    assert_ne!(told[1]["messageId"], told[2]["messageId"]);
    assert!(!sent.iter().any(|(m, ..)| m == "CancelTask"));
}

#[test]
fn and_in_the_version_before() {
    let old = json!({"name": "Desk", "description": "d", "version": "1", "protocolVersion": "0.3.0",
        "url": "BASE/rpc", "skills": [], "capabilities": {}, "defaultInputModes": ["text/plain"]});
    let (base, sent) = other(old, |method, params, _| {
        let at = |s: Value| json!({"kind": "task", "id": "T1", "contextId": "C1", "status": s});
        match method {
            "message/send" if params["message"]["taskId"] == "T1" => {
                let mut done = at(json!({"state": "completed"}));
                done["artifacts"] =
                    json!([{"artifactId": "a", "parts": [{"kind": "text", "text": "21"}]}]);
                Some(done)
            }
            "message/send" | "tasks/get" => Some(at(
                json!({"state": "input-required", "message": {"kind": "message",
                "messageId": "m1", "role": "agent", "parts": [{"kind": "text", "text": "Which colour?"}]}}),
            )),
            _ => None,
        }
    });
    let (out, journal) = answering(&base, r#"return "blue""#, "answers-older.jsonl");
    assert!(
        matches!(&out, Outcome::Done(v) if v == "21"),
        "{out:?}\n{journal}"
    );
    let sent = sent.lock().unwrap();
    let (.., p) = (sent.iter().rfind(|(m, ..)| m == "message/send")).unwrap();
    let m = &p["message"];
    assert_eq!(
        (&m["kind"], &m["role"]),
        (&json!("message"), &json!("user"))
    );
    assert_eq!(m["contextId"], "C1");
    assert_eq!(m["parts"], json!([{"kind": "text", "text": "blue"}]));
}

/// No answer, or no end of questions: the task there is told to stop, and
/// the attempt says why.
#[test]
fn a_question_that_cannot_be_answered_ends_the_task_there() {
    let asks = |n: usize| {
        let which = format!("m{n}");
        json!({"task": task("TASK_STATE_INPUT_REQUIRED", asking(&which, "Which colour?"))})
    };
    let (base, sent) = other(card("1.0"), move |method, _, _| match method {
        "SendMessage" | "CancelTask" => Some(asks(1)),
        "GetTask" => Some(asks(1)["task"].clone()),
        _ => None,
    });
    let (out, journal) = answering(&base, r#"fail "nobody knows""#, "no-answer.jsonl");
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(
        journal.contains("asks could not be answered") && journal.contains("nobody knows"),
        "{journal}"
    );
    let count = |sent: &Sent, method: &str| {
        let sent = sent.lock().unwrap();
        sent.iter().filter(|(m, ..)| m == method).count()
    };
    assert_eq!(
        (count(&sent, "SendMessage"), count(&sent, "CancelTask")),
        (1, 1)
    );

    let n = std::cell::Cell::new(0);
    let (base, sent) = other(card("1.0"), move |method, _, _| match method {
        "SendMessage" => {
            n.set(n.get() + 1);
            Some(asks(n.get()))
        }
        "GetTask" | "CancelTask" => Some(asks(n.get())["task"].clone()),
        _ => None,
    });
    let (out, journal) = answering(&base, r#"return "blue""#, "no-end.jsonl");
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(
        journal.contains("asked more than 12 questions"),
        "{journal}"
    );
    assert_eq!(
        (count(&sent, "SendMessage"), count(&sent, "CancelTask")),
        (13, 1)
    );
}

/// Who answers is a workflow that is given the question and returns a text,
/// and what is asked is a text from outside.
#[test]
fn who_answers_is_held_to_the_question() {
    let refused = |by: &str, questions: &str, more: &str| {
        let src = format!(
            r#"
use roles {{ owner }}
agent desk {{ provider: remote  url: "http://desk.example"  on fail {{ notify owner "x"  abort }} }}
agent clerk {{ provider: anthropic  model: "claude-haiku-5-5"  on fail {{ notify owner "x"  abort }} }}
tools mail {{ command: "mailer"  tool send(to: Text) -> Text acts "Sends a mail." }}
{more}
main() {{
  access {{ decide: [owner] }}
  task quote -> q: Text {{ by: {by}  goal: "Price it"  questions: {questions}  ensure q.exists }}
  return "{{q}}"
}}"#
        );
        match Program::parse(&src) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    let good = "workflow reply(question: Text) -> Text { return \"blue\" }";
    assert_eq!(refused("desk", "reply", good), "");
    for (by, questions, more, why) in [
        (
            "clerk",
            "reply",
            good,
            "asks by calling a tool: `tools: [reply]`",
        ),
        ("desk", "nobody", good, "names a workflow of the program"),
        (
            "desk",
            "\"blue\"",
            good,
            "names the workflow of the program",
        ),
        (
            "desk",
            "reply",
            "workflow reply(n: Int) -> Text { return \"blue\" }",
            "no input that is a `Text`",
        ),
        (
            "desk",
            "reply",
            "workflow reply(question: Text) -> Int { return 1 }",
            "it returns the answer, a `Text`",
        ),
        (
            "desk",
            "reply",
            "workflow reply(question: Text, order: Int) -> Text { return \"{order}\" }",
            "nothing gives it its `order`",
        ),
        (
            "desk",
            "reply",
            "workflow reply(question: Text) -> Text { call send(to: question)  return \"sent\" }",
            "what the agent of task `quote` asks",
        ),
    ] {
        let said = refused(by, questions, more);
        assert!(said.contains(why), "{why}:\n{said}");
    }
}

/// Leash on both sides, as two strangers: the root of a server is no
/// endpoint of Leash's own contract, so only the card says what it is.
#[test]
fn a_workflow_is_handed_a_task_by_another_over_the_protocol() {
    let base = serve(
        r#"
use roles { owner, visitor }
type Quote { item: Text, total: Int }
workflow quote(item: Text) -> Quote {
  expose "/quote" as visitor { open: yes  a2a: yes }
  access { decide: [owner] }
  let total = item.len * 7
  ensure total > 0
  return Quote { item: item, total: total }
}"#,
        "one-runs",
    );
    let (out, why, _) = hand(&base, "Quote", "", "both.jsonl");
    assert!(
        matches!(&out, Outcome::Done(v) if v.to_string().contains("21")),
        "{out:?}\n{why}"
    );
}
