//! `streams: [answer]` in an `expose`: a caller is sent what a task writes
//! while it is written, where it belongs among the run's events, and nothing
//! else of what a model says.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const KEY: &str = "sk-verysecret-0123456789";

/// A model that writes a word at a time what the goal asks it to: `say: a|b`.
/// `first: x|y` before that is what it writes the first time it is asked.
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

fn turn(s: TcpStream) {
    let mut r = BufReader::new(&s);
    let (mut line, mut length) = (String::new(), 0);
    while r.read_line(&mut line).unwrap_or(0) > 2 {
        let l = line.to_ascii_lowercase();
        if let Some(n) = l.strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["stream"], true, "asked for in pieces");
    let said = body["messages"].to_string();
    let has = |t: &str| said.contains(t);
    let script = |of: &str| -> Vec<String> {
        let from = said.find(of).unwrap() + of.len();
        let line = said[from..].split(" ;").next().unwrap();
        line.split('|').map(str::to_string).collect()
    };
    let again = has("say yes");
    let words = match has("first: ") && !again && !has("\"role\":\"tool\"") {
        true => script("first: "),
        false => script("say: "),
    };
    let tools: Vec<&str> = body["tools"]
        .as_array()
        .map(|t| {
            t.iter()
                .filter_map(|t| t["function"]["name"].as_str())
                .collect()
        })
        .unwrap_or_default();
    let mut out = &s;
    let mut put = |delta: Value| {
        let d = json!({"choices": [{"index": 0, "delta": delta}]});
        let _ = write!(out, "data: {d}\n\n").and_then(|_| out.flush());
        std::thread::sleep(Duration::from_millis(70));
    };
    let _ = write!(
        &s,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
    );
    let call = |name: &str, args: &str, i: usize| json!({"tool_calls": [{"index": i, "id": format!("c{i}"), "type": "function", "function": {"name": name, "arguments": args}}]});
    let more = |args: &str| json!({"tool_calls": [{"index": 0, "function": {"arguments": args}}]});
    if tools.contains(&"submit") {
        put(call("submit", "", 0));
        words
            .iter()
            .for_each(|w| put(more(&w.replace("\\\"", "\""))));
    } else {
        words.iter().for_each(|w| put(json!({"content": w})));
        if tools.contains(&"calc") && !has("\"role\":\"tool\"") {
            put(json!({"reasoning_content": "a thought of its own"}));
            put(call("calc", "{\"expression\": \"6 * 7\"}", 0));
        }
    }
    let _ = write!(&s, "data: [DONE]\n\n");
}

const PROGRAM: &str = r#"
use roles { owner, visitor }
use tools { calc }
agent clerk { provider: openai  model: "m"  url: "http://127.0.0.1:MODEL/v1"  key: ALOUD_TEST_KEY }
agent nobody { provider: openai  model: "m"  url: "http://127.0.0.1:9/v1"  key: ALOUD_TEST_KEY  tries: 1 }
agent quiet { provider: openai  model: "m"  url: "http://127.0.0.1:MODEL/v1"  record: result }
type Whale { name: Text, metres: Int }
type Whales { all: List<Whale> }

workflow note(of: Text) -> Text {
  agent: clerk
  on fail { retry 1  notify owner "x"  abort }
  task jot -> n: Text { prompt: "say: |{of}|| noted ;"  ensure n.exists }
  return n
}

workflow desk(q: Text) -> Text {
  expose "/desk" as visitor { open: yes  a2a: yes  origins: ["https://app.example.com"]  streams: [answer, left, right, note.jot] }
  expose "/plain" as visitor { open: yes }
  access { decide: [owner] }
  agent: clerk
  on fail { retry 1  notify owner "x"  abort }
  if q == "both" {
    task hidden -> h: Text { prompt: "say: to| nobody ;"  ensure h.exists }
    parallel {
      task left -> l: Text { prompt: "say: l1| l2| l3 ;"  ensure l.exists }
      task right -> r: Text { prompt: "say: r1| r2| r3 ;"  ensure r.exists }
    }
    run note(of: "one") -> n
    return "{l}/{r}/{n}/{h}"
  }
  task answer -> a: Text {
    prompt: "{q} ;"
    tools: [calc when q.contains("42")]
    ensure !a.contains("not know") else "say yes"
  }
  return a
}

workflow chat(q: Text) -> Text {
  route post "/chat" as visitor { open: yes  streams: say  reply: text  origins: ["https://app.example.com"] }
  route get "/chat/{q}" as visitor { open: yes  streams: say }
  agent: clerk
  on fail { retry 1  notify owner "x"  abort }
  if q == "short" { return "Nothing was asked of a model." }
  if q == "wrong" { fail "that is not it" }
  task say -> a: Text {
    prompt: "{q} ;"
    ensure !a.contains("not know") else "say yes"
  }
  if a.contains("ask") { ask owner -> ok: Approval { label: "This?" } }
  return a
}

workflow lost(q: Text) -> HttpReply {
  route get "/gone/{q}" as visitor { open: yes  streams: say }
  expose "/lost" as visitor { open: yes  streams: say }
  agent: nobody
  on fail { notify owner "x"  abort }
  if q == "none" { return HttpReply { status: 422  body: "a question, please" } }
  task say -> a: Text { prompt: "{q} ;"  ensure a.exists }
  return HttpReply { status: 200  body: a }
}

workflow spotted() -> Whales {
  expose "/whales" as visitor { open: yes  streams: spot }
  expose "/kept" as visitor { key: ALOUD_TEST_KEY }
  access { decide: [owner] }
  agent: clerk
  on fail { retry 1  notify owner "x"  abort }
  task spot -> w: Whales {
    goal: "say: \{\"all\": [|\{\"name\": \"Blue\", |\"metres\": 2|9}, |\{\"name\": \"Fi|n\", \"metres\": 20}]|} ;"
    ensure w.all.len > 0
  }
  return w
}
"#;

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-aloud-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().to_string()
}

fn parsed(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn server() -> (String, String) {
    static AT: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    AT.get_or_init(|| {
        std::env::set_var("ALOUD_TEST_KEY", KEY);
        let port = support_port::free_port();
        let runs = scratch("runs");
        let program = parsed(&PROGRAM.replace("MODEL", &model().to_string()));
        let at = runs.clone();
        std::thread::spawn(move || {
            leash::serve::serve(program, &at, &format!("127.0.0.1:{port}")).unwrap();
        });
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        (format!("http://127.0.0.1:{port}"), runs)
    })
    .clone()
}

/// The events of an answer that is a stream, each with its id, as they come.
fn events(r: ureq::Response, until: impl Fn(&Value) -> bool) -> Vec<(Option<usize>, Value)> {
    let (mut out, mut id) = (vec![], None);
    for line in BufReader::new(r.into_reader()).lines() {
        let line = line.unwrap();
        if let Some(n) = line.strip_prefix("id: ") {
            id = n.parse().ok();
        } else if let Some(d) = line.strip_prefix("data: ") {
            let v: Value = serde_json::from_str(d).unwrap();
            let last = until(&v);
            out.push((id.take(), v));
            if last {
                break;
            }
        }
    }
    out
}

/// A run begun and followed in one request.
fn asked(path: &str, inputs: Value) -> Vec<Value> {
    let (base, _) = server();
    let r = ureq::post(&format!("{base}{path}"))
        .set("accept", "text/event-stream")
        .timeout(Duration::from_secs(20))
        .send_string(&json!({"inputs": inputs}).to_string())
        .unwrap();
    assert!(r.header("location").unwrap().starts_with(path));
    events(r, |_| false).into_iter().map(|(_, v)| v).collect()
}

/// What a page that follows the rules holds of each step when it is over:
/// `begins` empties it, `taken_back` too.
fn held(all: &[Value]) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for v in all {
        let at = v["path"].as_str().unwrap_or("").to_string();
        match v["type"].as_str().unwrap() {
            "token" => {
                let had: &mut String = out.entry(at).or_default();
                if v["begins"] == true {
                    had.clear();
                }
                had.push_str(v["text"].as_str().unwrap());
            }
            "taken_back" => {
                out.insert(at, String::new());
            }
            _ => {}
        }
    }
    out
}

fn kinds(all: &[Value]) -> Vec<&str> {
    let mut out: Vec<&str> = all.iter().map(|v| v["type"].as_str().unwrap()).collect();
    out.dedup();
    out
}

#[test]
fn a_caller_is_sent_the_words_as_they_are_written() {
    let all = asked("/desk", json!({"q": "say: Good| morning|, Ana"}));
    assert_eq!(
        kinds(&all),
        ["started", "step", "token", "step", "done"],
        "{all:?}"
    );
    assert_eq!(held(&all)["answer"], "Good morning, Ana");
    let tokens: Vec<&Value> = all.iter().filter(|v| v["type"] == "token").collect();
    assert!(tokens.len() >= 2, "in pieces: {tokens:?}");
    assert!(tokens.iter().skip(1).all(|t| t["begins"] == false));
    let done = all.iter().find(|v| v["state"] == "done").unwrap();
    assert_eq!(done["result"], "Good morning, Ana");
    assert_eq!(all.last().unwrap()["result"], "Good morning, Ana");
    // Where nobody said so, the caller hears nothing before the end.
    let all = asked("/plain", json!({"q": "say: Good| morning"}));
    assert_eq!(kinds(&all), ["started", "step", "done"], "{all:?}");
    assert!(
        all.iter()
            .all(|v| v["state"].is_null() || v["result"].is_null()),
        "{all:?}"
    );
}

/// Which texts nobody checks is for who has the key: it names the program's
/// steps, and a door that is open is anybody's.
#[test]
fn an_open_door_does_not_say_what_nobody_checks() {
    let (base, _) = server();
    let of = |path: &str| -> Value {
        let r = ureq::post(&format!("{base}{path}?wait=20"))
            .set("authorization", &format!("Bearer {KEY}"))
            .timeout(Duration::from_secs(20))
            .send_string("{}")
            .unwrap();
        serde_json::from_str(&r.into_string().unwrap()).unwrap()
    };
    let (open, kept) = (of("/whales"), of("/kept"));
    assert_eq!(
        (&open["state"], &kept["state"]),
        (&json!("done"), &json!("done")),
        "{open} {kept}"
    );
    assert!(open.get("unchecked").is_none(), "{open}");
    assert!(kept["unchecked"].is_array(), "{kept}");
    let heard = asked("/whales", json!({}));
    assert!(
        heard.iter().all(|v| v.get("unchecked").is_none()),
        "{heard:?}"
    );
}

#[test]
fn each_turn_begins_anew_and_a_tool_is_not_told() {
    let all = asked(
        "/desk",
        json!({"q": "first: One| moment. ;\nsay: It| is| 42."}),
    );
    let begun: Vec<(u64, &str)> = all
        .iter()
        .filter(|v| v["begins"] == true)
        .map(|v| (v["turn"].as_u64().unwrap(), v["text"].as_str().unwrap()))
        .collect();
    assert_eq!(begun.len(), 2, "{all:?}");
    assert!(
        begun[0].0 < begun[1].0 && begun[0].1.starts_with("One") && begun[1].1.starts_with("It")
    );
    assert_eq!(held(&all)["answer"], "It is 42.");
    let text = json!(all).to_string();
    assert!(
        !text.contains("calc") && !text.contains("thought"),
        "{text}"
    );
}

#[test]
fn an_answer_its_checks_refuse_is_taken_back() {
    let all = asked(
        "/desk",
        json!({"q": "first: I| would| not| know ;\nsay: Yes|, it| is"}),
    );
    assert_eq!(
        kinds(&all),
        [
            "started",
            "step",
            "token",
            "taken_back",
            "step",
            "token",
            "step",
            "done"
        ],
        "{all:?}"
    );
    let back = all.iter().position(|v| v["type"] == "taken_back").unwrap();
    assert_eq!(held(&all[..back])["answer"], "I would not know");
    assert_eq!(all[back]["attempt"], 1);
    assert_eq!(all[back + 2]["attempt"], 2);
    assert_eq!(held(&all)["answer"], "Yes, it is");
}

#[test]
fn tasks_that_write_at_once_are_told_apart_and_the_others_kept() {
    let all = asked("/desk", json!({"q": "both"}));
    let got = held(&all);
    let whole: Vec<(&str, &str)> = got.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        whole,
        [
            ("left", "l1 l2 l3"),
            ("note/jot", "one noted"),
            ("right", "r1 r2 r3")
        ],
        "{all:?}"
    );
    // Each piece comes while its step is under way.
    let mut open = vec![];
    for v in &all {
        let step = v["step"].as_str().unwrap_or("");
        match (v["type"].as_str().unwrap(), v["state"].as_str()) {
            ("step", Some("started")) => open.push(step),
            ("step", _) => open.retain(|s| *s != step),
            ("token", _) => assert!(open.contains(&step), "{step}: {all:?}"),
            _ => {}
        }
    }
    // What `hidden` wrote is in no event before the result, and in no file.
    let before = json!(&all[..all.len() - 1]).to_string();
    assert!(!before.contains("nobody"), "{before}");
    let id = all[0]["run"].as_str().unwrap();
    let kept = std::fs::read_to_string(format!("{}/{id}.jsonl.stream", server().1)).unwrap();
    assert!(kept.contains("l2") && !kept.contains("nobody"), "{kept}");
}

#[test]
fn a_record_is_shown_as_far_as_it_has_come() {
    let all = asked("/whales", json!({}));
    let so_far: Vec<&Value> = all
        .iter()
        .filter(|v| v["type"] == "partial")
        .map(|v| &v["value"])
        .collect();
    assert!(so_far.len() >= 3, "{all:?}");
    assert!(
        so_far.contains(&&json!({"all": [{"name": "Blue"}]})),
        "{so_far:?}"
    );
    assert!(
        so_far.iter().all(|v| v["all"][0]["metres"] != 2),
        "half a number: {so_far:?}"
    );
    let whole = json!({"all": [{"name": "Blue", "metres": 29}, {"name": "Fin", "metres": 20}]});
    assert_eq!(so_far.last().unwrap(), &&whole);
    assert_eq!(all.last().unwrap()["result"], whole);
}

#[test]
fn a_reader_who_comes_back_reads_the_answer_from_its_beginning() {
    let (base, _) = server();
    let q = (0..24)
        .map(|n| format!("w{n}"))
        .collect::<Vec<_>>()
        .join("| ");
    let r = ureq::post(&format!("{base}/desk"))
        .send_string(&json!({"inputs": {"q": format!("say: {q}")}}).to_string())
        .unwrap();
    let id = r.into_json::<Value>().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let at = format!("{base}/desk/runs/{id}/events");
    let first = events(ureq::get(&at).call().unwrap(), |v| {
        v["text"].as_str().is_some_and(|t| t.contains("w5"))
    });
    let last = first.iter().rev().find_map(|(n, _)| *n).unwrap();
    let r = ureq::get(&at)
        .set("last-event-id", &last.to_string())
        .call()
        .unwrap();
    let rest: Vec<Value> = events(r, |_| false).into_iter().map(|(_, v)| v).collect();
    assert_eq!(rest[0]["begins"], true, "{rest:?}");
    assert_eq!(held(&rest)["answer"], q.replace('|', ""));
    // Once the step is over it is not sent again: its result was.
    let n = events(ureq::get(&at).call().unwrap(), |v| v["state"] == "done");
    let n = n.last().unwrap().0.unwrap();
    let r = ureq::get(&at)
        .set("last-event-id", &n.to_string())
        .call()
        .unwrap();
    let rest: Vec<Value> = events(r, |_| false).into_iter().map(|(_, v)| v).collect();
    assert_eq!(kinds(&rest), ["done"], "{rest:?}");
}

#[test]
fn a_key_cut_in_two_is_not_sent() {
    let (a, b) = KEY.split_at(9);
    let all = asked(
        "/desk",
        json!({"q": format!("say: It is {a}|{b}| so|sk-v|ery good")}),
    );
    assert_eq!(
        held(&all)["answer"],
        "It is [secret:ALOUD_TEST_KEY] sosk-very good",
        "{all:?}"
    );
    assert!(!json!(&all[..all.len() - 2]).to_string().contains(b));
}

#[test]
fn another_agent_is_sent_it_as_an_artifact_that_grows() {
    let (base, _) = server();
    let ask = |method: &str, version: &str| {
        let message = json!({"messageId": "m", "role": "ROLE_USER", "kind": "message",
            "parts": [{"text": "first: I| would| not| know ;\nsay: Yes|, it| is"}]});
        let r = ureq::post(&format!("{base}/desk/a2a"))
            .set("a2a-version", version)
            .timeout(Duration::from_secs(20))
            .send_string(
                &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": {"message": message}})
                    .to_string(),
            )
            .unwrap();
        events(r, |_| false)
    };
    let all = ask("SendStreamingMessage", "1.0");
    let mut text = String::new();
    let mut seen = vec![];
    for (_, v) in &all {
        let u = &v["result"]["artifactUpdate"];
        if u["artifact"]["artifactId"] != "step-answer" {
            continue;
        }
        if u["append"] != true {
            text.clear();
        }
        text.push_str(u["artifact"]["parts"][0]["text"].as_str().unwrap());
        seen.push(text.clone());
    }
    assert!(
        seen.contains(&"I would".into()) && seen.contains(&"Yes, it".into()),
        "{seen:?}"
    );
    assert!(seen.contains(&String::new()), "taken back: {seen:?}");
    assert_eq!(text, "Yes, it is", "{all:?}");
}

/// What a route that `streams` sends, piece by piece, and whether it was
/// ended or broken off.
fn words(q: &str) -> (u16, String, Vec<String>, bool) {
    let (base, _) = server();
    let mut s = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let body = json!({ "q": q }).to_string();
    write!(s, "POST /chat HTTP/1.1\r\nhost: x\r\norigin: https://app.example.com\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut r = BufReader::new(s);
    let (mut head, mut line) = (String::new(), String::new());
    while r.read_line(&mut line).unwrap() > 2 {
        head.push_str(&line);
        line.clear();
    }
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let head = head.to_ascii_lowercase();
    if !head.contains("transfer-encoding: chunked") {
        let n = head.split("content-length: ").nth(1).unwrap();
        let mut whole = vec![0; n.split("\r\n").next().unwrap().parse().unwrap()];
        r.read_exact(&mut whole).unwrap();
        return (status, head, vec![String::from_utf8(whole).unwrap()], true);
    }
    let mut out = vec![];
    loop {
        line.clear();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return (status, head, out, false);
        }
        let n = usize::from_str_radix(line.trim(), 16).unwrap();
        let mut piece = vec![0; n + 2];
        r.read_exact(&mut piece).unwrap();
        if n == 0 {
            return (status, head, out, true);
        }
        out.push(String::from_utf8(piece[..n].to_vec()).unwrap());
    }
}

#[test]
fn a_route_sends_the_words_themselves() {
    let (status, head, said, ended) = words("say: Good| morning|, José| and| all");
    assert_eq!((status, ended), (200, true), "{head}");
    assert!(said.len() >= 2, "in pieces: {said:?}");
    assert_eq!(said.concat(), "Good morning, José and all");
    assert!(head.contains("content-type: text/plain; charset=utf-8"));
    assert!(head.contains("access-control-allow-origin: https://app.example.com"));
    // One that asks somebody has said what it had to say.
    let (_, _, said, ended) = words("say: I| ask");
    assert_eq!((said.concat().as_str(), ended), ("I ask", true));
    // Nothing was written: it is answered as any route.
    let (status, head, said, _) = words("short");
    assert_eq!(status, 200, "{head}");
    assert_eq!(said, ["Nothing was asked of a model."]);
    let (status, _, said, _) = words("wrong");
    assert_eq!((status, said.concat().as_str()), (500, "that is not it"));
}

/// What was sent cannot be taken back: the text has no end, and no client
/// takes it for a whole one.
#[test]
fn an_answer_refused_after_it_was_sent_is_broken_off() {
    let (status, _, said, ended) = words("first: I| would| not| know ;\nsay: Yes|, it| is");
    assert_eq!((status, ended), (200, false), "{said:?}");
    assert_eq!(said.concat(), "I would not know");
}

#[test]
fn a_route_that_answers_with_json_sends_events() {
    let (base, _) = server();
    let r = ureq::get(&format!(
        "{base}/chat/first:%20I%7C%20not%20know%20;say:%20Yes%7C,%20it%20is"
    ))
    .timeout(Duration::from_secs(20))
    .call()
    .unwrap();
    assert_eq!(r.header("content-type"), Some("text/event-stream"));
    let all: Vec<Value> = events(r, |_| false).into_iter().map(|(_, v)| v).collect();
    assert!(kinds(&all).contains(&"taken_back"), "{all:?}");
    assert_eq!(held(&all)["say"], "Yes, it is");
    assert_eq!(all.last().unwrap()["result"], "Yes, it is");
}

/// Told to stop, a run does not hear its model out.
#[test]
fn a_model_that_writes_is_cut_off_when_its_run_is_told_to_stop() {
    let (base, _) = server();
    let long = format!("say: {} ;", vec!["word"; 150].join("| "));
    let r = ureq::post(&format!("{base}/desk"))
        .set("accept", "text/event-stream")
        .timeout(Duration::from_secs(20))
        .send_string(&json!({"inputs": {"q": long}}).to_string())
        .unwrap();
    let at = format!("{base}{}", r.header("location").unwrap());
    let told = std::cell::Cell::new(false);
    let all = events(r, |v| {
        if v["type"] == "token" && !told.replace(true) {
            ureq::post(&format!("{at}/cancel"))
                .send_string("{}")
                .unwrap();
        }
        false
    });
    assert_eq!(all.last().unwrap().1["type"], "cancelled");
    let words: String = all.iter().filter_map(|(_, v)| v["text"].as_str()).collect();
    assert!(words.matches("word").count() < 60, "it wrote on: {words}");
}

/// The events of a route are as closed as its answer: a stranger is not told
/// what a model's service said. And its status is its own while nothing is
/// written.
#[test]
fn a_streamed_route_says_no_more_than_another() {
    let (base, _) = server();
    let get = |path: &str| {
        let r = ureq::get(&format!("{base}{path}"))
            .timeout(Duration::from_secs(20))
            .call();
        match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r),
            Err(e) => panic!("{e}"),
        }
    };
    let (code, r) = get("/gone/none");
    assert_eq!(
        (code, r.into_string().unwrap()),
        (422, json!("a question, please").to_string())
    );
    let (code, r) = get("/gone/who");
    assert_eq!(code, 200);
    let all: Vec<Value> = events(r, |_| false).into_iter().map(|(_, v)| v).collect();
    assert_eq!(
        all.last().unwrap(),
        &json!({"type": "failed", "error": "something went wrong here"})
    );
    let r = ureq::post(&format!("{base}/lost?wait=10"))
        .set("prefer", "wait=10")
        .send_string(&json!({"inputs": {"q": "who"}}).to_string())
        .unwrap();
    let v: Value = r.into_json().unwrap();
    let why = v["error"].as_str().unwrap();
    assert!(why.contains("(an address on record) "), "{why}");
    // Followed from where the reader was, by the address too.
    let at = format!("/lost/runs/{}/events", v["id"].as_str().unwrap());
    let all = events(get(&at).1, |_| false);
    let last = all.last().unwrap().0;
    let from = |n: &str| events(get(&format!("{at}?after={n}")).1, |_| false).len();
    let n = last.unwrap();
    assert_eq!(from(&(n - 1).to_string()), 1);
}

#[test]
fn a_page_is_let_send_the_headers_it_asks_for() {
    let (base, _) = server();
    let ask = |origin: &str| {
        let r = ureq::request("OPTIONS", &format!("{base}/desk"))
            .set("origin", origin)
            .set("access-control-request-method", "POST")
            .set(
                "access-control-request-headers",
                "x-trace-id, Content-Type, b@d",
            )
            .call();
        match r {
            Ok(r) => r
                .header("access-control-allow-headers")
                .unwrap_or("")
                .to_string(),
            Err(e) => e.to_string(),
        }
    };
    let ok = ask("https://app.example.com");
    assert!(ok.contains("x-trace-id") && !ok.contains("b@d"), "{ok}");
    assert_eq!(ok.matches("content-type").count(), 1, "{ok}");
    assert!(ask("https://evil.example").contains("403"));
}

#[test]
fn what_streams_names_is_held_to_what_can_be_sent() {
    let with = |from: &str, to: &str| {
        let src = PROGRAM.replace("MODEL", "1").replacen(from, to, 1);
        match Program::parse(&src) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    let list = "[answer, left, right, note.jot]";
    assert_eq!(with(list, "answer"), "");
    let e = with(list, "[anser]");
    assert!(
        e.contains("`anser` is not one") && e.contains("answer"),
        "{e}"
    );
    let e = with(list, "[jot]");
    assert!(e.contains("`note.jot`"), "{e}");
    assert!(with(list, "[answer, answer]").contains("twice"));
    let route = "streams: say  reply: text";
    let e = with(route, "streams: sya  reply: text");
    assert!(e.contains("route post") && e.contains("`sya`"), "{e}");
    let e = with(route, "streams: say  reply: html");
    assert!(e.contains("a page is sent whole"), "{e}");
    let e = with(
        "expose \"/kept\"",
        "route get \"/seen\" as visitor { open: yes  reply: text  streams: spot }\n  expose \"/kept\"",
    );
    assert!(e.contains("`spot` gives no Text"), "{e}");
    let e = with(
        "task spot -> w: Whales {",
        "task spot -> w: Whales {\n    by: quiet",
    );
    assert!(e.contains("is kept nowhere (`record: result`)"), "{e}");
    let e = with(
        "type Whale { name: Text,",
        "type Whale { shot: Image, name: Text,",
    );
    assert!(e.contains("holds a file"), "{e}");
}
