//! `web_search { protocol: anthropic }`: the search a model's provider makes
//! inside the model's turn. The engine offers it, hears of it, and keeps what
//! it looked for and found on record, in the cost and in the checks.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Heard = Arc<Mutex<Vec<Value>>>;

/// A model server that answers with these messages, one after the other, as
/// a stream where it is asked for one. Past the last it answers nothing.
fn server(replies: Vec<Value>) -> (String, Heard) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heard: Heard = Default::default();
    let sink = heard.clone();
    std::thread::spawn(move || {
        let mut left = replies.into_iter();
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let flows = body["stream"] == true;
            sink.lock().unwrap().push(body);
            let Some(reply) = left.next() else {
                let _ = write!(
                    &stream,
                    "HTTP/1.1 418 No\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                continue;
            };
            let (kind, text) = match flows {
                true => ("text/event-stream", as_events(&reply)),
                false => ("application/json", reply.to_string()),
            };
            let _ = write!(&stream, "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
        }
    });
    (url, heard)
}

/// A message as the pieces it is streamed in: what a tool is given comes as
/// text, and a citation after the words it is of.
fn as_events(m: &Value) -> String {
    let mut out = String::new();
    let mut say = |v: Value| {
        out.push_str(&format!(
            "event: {}\ndata: {v}\n\n",
            v["type"].as_str().unwrap()
        ))
    };
    say(
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 1, "output_tokens": 1}}}),
    );
    for (i, b) in m["content"].as_array().unwrap().iter().enumerate() {
        let mut begins = b.clone();
        let mut deltas = vec![];
        match b["type"].as_str().unwrap() {
            "text" => {
                begins = json!({"type": "text", "text": ""});
                deltas.push(json!({"type": "text_delta", "text": b["text"]}));
                for c in b["citations"].as_array().into_iter().flatten() {
                    deltas.push(json!({"type": "citations_delta", "citation": c}));
                }
            }
            "tool_use" | "server_tool_use" => {
                begins["input"] = json!({});
                deltas.push(
                    json!({"type": "input_json_delta", "partial_json": b["input"].to_string()}),
                );
            }
            _ => {}
        }
        say(json!({"type": "content_block_start", "index": i, "content_block": begins}));
        for d in deltas {
            say(json!({"type": "content_block_delta", "index": i, "delta": d}));
        }
        say(json!({"type": "content_block_stop", "index": i}));
    }
    say(
        json!({"type": "message_delta", "delta": {"stop_reason": m["stop_reason"]}, "usage": m["usage"]}),
    );
    say(json!({"type": "message_stop"}));
    out
}

fn message(stop: &str, content: Value) -> Value {
    json!({"content": content, "stop_reason": stop,
        "usage": {"input_tokens": 1000, "output_tokens": 100, "server_tool_use": {"web_search_requests": 1}}})
}

fn asks(id: &str, query: &str) -> Value {
    json!({"type": "server_tool_use", "id": id, "name": "web_search", "input": {"query": query}})
}

fn finds(id: &str, pages: &[(&str, &str)]) -> Value {
    let all: Vec<Value> = pages
        .iter()
        .map(|(title, url)| json!({"type": "web_search_result", "title": title, "url": url, "page_age": "May 2, 2026", "encrypted_content": "Zm9vYmFy"}))
        .collect();
    json!({"type": "web_search_tool_result", "tool_use_id": id, "content": all})
}

fn cites(text: &str, url: &str, said: &str) -> Value {
    json!({"type": "text", "text": text, "citations": [
        {"type": "web_search_result_location", "url": url, "title": "t", "encrypted_index": "aW5kZXg=", "cited_text": said}]})
}

fn hands_in(id: &str, input: Value) -> Value {
    json!({"type": "tool_use", "id": id, "name": "submit", "input": input})
}

const TOWER: &str = "https://en.wikipedia.org/wiki/Eiffel_Tower";

fn program(url: &str, block: &str, task: &str) -> Program {
    program_with(url, block, task, "")
}

fn program_with(url: &str, block: &str, task: &str, agent: &str) -> Program {
    let src = format!(
        r#"use roles {{ owner }}
use tools {{ web_search, calc }}
web_search {{ protocol: anthropic {block} }}
agent seeker {{
  provider: anthropic  url: "{url}"  model: "claude-haiku-5-5"
  price {{ input: "1.00"  output: "5.00" }}  {agent}
}}
workflow main(question: Text) -> Text {{
  agent: seeker
  {task}
  return answer
}}"#
    );
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn place(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-searches-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn play(p: &Program, journal: &Path) -> Outcome {
    Engine::live(p)
        .journal(&journal.to_string_lossy())
        .run(
            None,
            &json!({"question": "How tall is it?"}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome
}

fn done(o: Outcome) -> Value {
    match o {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn lines(journal: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(journal).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn of<'a>(all: &'a [Value], kind: &str) -> Vec<&'a Value> {
    all.iter()
        .filter(|e| e["kind"] == kind)
        .map(|e| &e["data"])
        .collect()
}

const ASK: &str = "task find -> answer: Text {
    prompt: \"Answer, from what you find on the web: {question}\"
    tools: [web_search]
    ensure answer.len > 5
  }";

fn a_turn_that_searches() -> Value {
    message(
        "end_turn",
        json!([
            {"type": "text", "text": "I will look for it."},
            asks("srvtoolu_1", "Eiffel Tower height"),
            finds("srvtoolu_1", &[("Eiffel Tower", TOWER), ("Paris", "https://paris.example/")]),
            cites("It is 330 m tall", TOWER, "The tower is 330 metres tall"),
            {"type": "text", "text": ", says Wikipedia."},
        ]),
    )
}

/// One request, and the answer is what the model says once it has read what
/// was found, not what it said before it looked.
#[test]
fn a_model_searches_in_its_own_turn() {
    for quiet in ["", "quiet: 20s\n    "] {
        let (url, heard) = server(vec![a_turn_that_searches()]);
        let task = ASK.replace("ensure", &format!("{quiet}ensure"));
        let p = program(&url, "most: 3  allow: [\"wikipedia.org\"]", &task);
        let at = place("turn").join("r.jsonl");
        assert_eq!(done(play(&p, &at)), "It is 330 m tall, says Wikipedia.");
        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0]["stream"] == true, !quiet.is_empty());
        let mut tool = heard[0]["tools"][0].clone();
        tool.as_object_mut().unwrap().remove("cache_control");
        assert_eq!(
            tool,
            json!({"type": "web_search_20250305", "name": "web_search", "max_uses": 3, "allowed_domains": ["wikipedia.org"]})
        );
        // On record like any call, with who made it, and in the cost: a
        // thousand tokens in, a hundred out, and one search.
        let all = lines(&at);
        let called = of(&all, "tool.called");
        assert_eq!(called.len(), 1);
        assert_eq!(called[0]["tool"], "leash.web_search");
        assert_eq!(called[0]["args"], json!({"query": "Eiffel Tower height"}));
        assert_eq!(called[0]["by"], "model");
        let said = of(&all, "tool.returned")[0]["answer"].as_str().unwrap();
        assert!(
            said.starts_with(&format!("1. Eiffel Tower\n   {TOWER}\n   May 2, 2026\n   The tower is 330 metres tall\n\n2. Paris")),
            "{said}"
        );
        let turn = of(&all, "agent.turn")[0].clone();
        assert_eq!(turn["input_tokens"], 1000);
        assert_eq!(
            turn["money"],
            json!({"currency": "USD", "micros": 1000 + 500 + 10_000})
        );
    }
}

/// What it found is what the checks look in, and what the task requires.
#[test]
fn the_checks_know_what_was_found() {
    let with = "task find -> answer: Text {
    goal: \"Give the address of a page that answers: {question}\"
    tools: [web_search]
    requires: [web_search]
    ensure answer.starts_with(\"https://\")
  }";
    // Handed in before any search, it is asked for the search first.
    let (url, heard) = server(vec![
        message(
            "tool_use",
            json!([hands_in("t1", json!({"answer": "https://made.up/"}))]),
        ),
        message(
            "tool_use",
            json!([
                asks("srvtoolu_2", "tower"),
                finds("srvtoolu_2", &[("Eiffel Tower", TOWER)]),
                hands_in("t2", json!({"answer": TOWER})),
            ]),
        ),
    ]);
    let p = program(&url, "", with);
    let at = place("requires").join("r.jsonl");
    assert_eq!(done(play(&p, &at)), TOWER);
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 2);
    let told = heard[1]["messages"].to_string();
    assert!(told.contains("web_search"), "{told}");
}

/// A turn that pauses is sent back as it stands and goes on: one turn, with
/// what all of it cost, and the blocks whole on the turns after.
#[test]
fn a_turn_that_pauses_is_gone_on_with() {
    for quiet in ["", "quiet: 20s\n    "] {
        let first = json!([
            asks("srvtoolu_1", "a"),
            finds("srvtoolu_1", &[("A", TOWER)]),
        ]);
        let then = json!([
            asks("srvtoolu_2", "b"),
            finds("srvtoolu_2", &[("B", "https://b.example/")]),
        ]);
        let (url, heard) = server(vec![
            message("pause_turn", first.clone()),
            message("pause_turn", then.clone()),
            message(
                "end_turn",
                json!([{"type": "text", "text": "Both were read."}]),
            ),
        ]);
        let p = program(&url, "", &ASK.replace("ensure", &format!("{quiet}ensure")));
        let at = place("pause").join("r.jsonl");
        assert_eq!(done(play(&p, &at)), "Both were read.");
        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), 3);
        let sent = &heard[1]["messages"];
        assert_eq!(sent.as_array().unwrap().len(), 2);
        assert_eq!(sent[1], json!({"role": "assistant", "content": first}));
        // The whole of it so far, as one message.
        let so_far: Vec<Value> = [first, then]
            .iter()
            .flat_map(|c| c.as_array().unwrap().clone())
            .collect();
        let sent = &heard[2]["messages"];
        assert_eq!(sent.as_array().unwrap().len(), 2);
        assert_eq!(sent[1]["content"], json!(so_far));
        let all = lines(&at);
        let turns = of(&all, "agent.turn");
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0]["input_tokens"], 3000);
        assert_eq!(turns[0]["output_tokens"], 300);
        assert_eq!(turns[0]["money"]["micros"], 3000 + 1500 + 20_000);
        assert_eq!(of(&all, "tool.called").len(), 2);
    }
}

/// A turn that never ends its pauses is given up, and not paid for for ever.
#[test]
fn a_turn_that_only_pauses_is_given_up() {
    let paused = message(
        "pause_turn",
        json!([asks("s", "a"), finds("s", &[("A", TOWER)])]),
    );
    let (url, heard) = server(vec![paused; 40]);
    let p = program(&url, "", ASK);
    let at = place("for-ever").join("r.jsonl");
    match play(&p, &at) {
        Outcome::Failed(why) => assert!(why.contains("paused 10 times"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(heard.lock().unwrap().len() <= 33);
}

/// Asked for beside a tool of the program's, a search is made once that has
/// answered: the answer goes back alone, and what was found comes with the
/// next turn.
#[test]
fn a_search_beside_another_tool_comes_with_the_next_turn() {
    let (url, heard) = server(vec![
        message(
            "tool_use",
            json!([
                asks("srvtoolu_1", "tower height"),
                {"type": "tool_use", "id": "t1", "name": "calc", "input": {"expression": "300 + 30"}},
            ]),
        ),
        message(
            "end_turn",
            json!([
                finds("srvtoolu_1", &[("Eiffel Tower", TOWER)]),
                {"type": "text", "text": "330 metres."},
            ]),
        ),
    ]);
    // Its second turn is its last, which it is told: in the answer, since
    // nothing else may stand beside one.
    let task = ASK.replace("[web_search]", "[web_search, calc]");
    let p = program_with(&url, "", &task, "max_turns: 2");
    let at = place("beside").join("r.jsonl");
    assert_eq!(done(play(&p, &at)), "330 metres.");
    let heard = heard.lock().unwrap();
    let sent = heard[1]["messages"].as_array().unwrap();
    assert_eq!(sent.len(), 3, "{sent:#?}");
    let blocks = sent[2]["content"].as_array().unwrap();
    assert!(
        blocks.iter().all(|b| b["type"] == "tool_result"),
        "{blocks:#?}"
    );
    let told = blocks[0]["content"].as_array().unwrap();
    assert_eq!(told[0]["text"], "330");
    assert!(told[1]["text"].as_str().unwrap().contains("last turn"));
    let all = lines(&at);
    let its: Vec<&Value> = of(&all, "tool.called")
        .into_iter()
        .filter(|d| d["by"] == "model")
        .collect();
    assert_eq!(its.len(), 1);
    assert_eq!(its[0]["args"]["query"], "tower height");
}

/// A search that did not answer is on record as one, and costs nothing.
#[test]
fn a_search_that_fails_is_told_and_not_paid_for() {
    let (url, _) = server(vec![message(
        "end_turn",
        json!([
            asks("srvtoolu_1", "a"),
            {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1", "content": {"type": "web_search_tool_result_error", "error_code": "max_uses_exceeded"}},
            {"type": "text", "text": "I could not look it up."},
        ]),
    )]);
    let p = program(&url, "", ASK);
    let at = place("fails").join("r.jsonl");
    assert_eq!(done(play(&p, &at)), "I could not look it up.");
    let all = lines(&at);
    let r = of(&all, "tool.returned")[0].clone();
    assert_eq!(r["ok"], false);
    assert!(r["result"].as_str().unwrap().contains("`most`"), "{r}");
    assert_eq!(of(&all, "agent.turn")[0]["money"]["micros"], 1500);
}

/// A run played again reads the turn back, searches and all, and asks for
/// nothing.
#[test]
fn a_turn_with_a_search_is_read_back() {
    let task = format!("{ASK}\n  ask owner -> ok: Approval {{ label: \"Send it?\" }}");
    let (url, heard) = server(vec![a_turn_that_searches()]);
    let p = program(&url, "", &task);
    let at = place("again").join("r.jsonl");
    assert!(matches!(play(&p, &at), Outcome::Waiting));
    let before = of(&lines(&at), "tool.called").len();
    assert!(matches!(play(&p, &at), Outcome::Waiting));
    assert_eq!(heard.lock().unwrap().len(), 1);
    assert_eq!(of(&lines(&at), "tool.called").len(), before);
    assert!(p.audit(&at.to_string_lossy()).unwrap().problems.is_empty());
}

/// Picked up in the middle of a task, a run sends the search back as it came,
/// what the provider sealed included.
#[test]
fn a_run_picked_up_in_the_middle_sends_the_search_as_it_came() {
    let said = json!([
        asks("srvtoolu_1", "tower height"),
        finds("srvtoolu_1", &[("Eiffel Tower", TOWER)]),
        cites("It is 330 m tall.", TOWER, "The tower is 330 metres tall"),
        {"type": "tool_use", "id": "t1", "name": "tell", "input": {"what": "330 m"}},
    ]);
    let (url, heard) = server(vec![
        message("tool_use", said.clone()),
        message(
            "end_turn",
            json!([{"type": "text", "text": "She was told."}]),
        ),
    ]);
    let (shop, told) = server(vec![json!("ok")]);
    let src = format!(
        r#"use roles {{ owner }}
use tools {{ web_search }}
web_search {{ protocol: anthropic }}
agent seeker {{ provider: anthropic  url: "{url}"  model: "claude-haiku-5-5" }}
api shop {{ url: "{shop}"  tool tell(what: Text) -> Text once post "/tell" "Tell her." }}
policy {{ approve tool_call shop.tell by owner }}
workflow main(question: Text) -> Text {{
  agent: seeker
  task find -> answer: Text {{
    prompt: "Find it and tell her: {{question}}"
    tools: [web_search, tell]
    ensure answer.len > 5
  }}
  return answer
}}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let at = place("middle").join("r.jsonl");
    assert!(matches!(play(&p, &at), Outcome::Waiting));
    let id = leash::pending(&at.to_string_lossy()).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&at.to_string_lossy(), &id, "approve", None, "owner").unwrap();
    assert_eq!(done(play(&p, &at)), "She was told.");
    assert_eq!(told.lock().unwrap().len(), 1);
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 2);
    let mut back = heard[1]["messages"][1]["content"].clone();
    for b in back.as_array_mut().unwrap() {
        b.as_object_mut().unwrap().remove("cache_control");
    }
    assert_eq!(back, said);
    let all = lines(&at);
    let by_model = |d: &&Value| d["by"] == "model";
    assert_eq!(
        of(&all, "tool.called").into_iter().filter(by_model).count(),
        1
    );
}

/// In a test the search is a tool like any other: the test says what it
/// answers, and no model is asked.
#[test]
fn a_test_says_what_a_search_answers() {
    let src = r#"use roles { owner }
use tools { web_search }
web_search { protocol: anthropic }
agent seeker { provider: anthropic  model: "claude-haiku-5-5" }
workflow main(question: Text) -> Text {
  agent: seeker
  task find -> answer: Text {
    goal: "Answer: {question}"
    tools: [web_search]
    ensure answer.len > 5
  }
  return answer
}
test "it looks it up" {
  tool web_search returns "1. Eiffel Tower\n   https://en.wikipedia.org/wiki/Eiffel_Tower"
  task find calls web_search(query: "tower") then returns "330 metres"
  run main(question: "How tall?") as owner
  expect result == "330 metres"
  expect called web_search 1 time
}"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
}

fn refused(more: &str, task: &str) -> String {
    let src = format!(
        r#"use roles {{ owner }}
use tools {{ web_search }}
agent seeker {{ provider: anthropic  model: "claude-haiku-5-5" }}
agent other {{ provider: openai  model: "gpt-x" }}
{more}
workflow main(question: Text) -> Text {{
  agent: seeker
  {task}
  return answer
}}"#
    );
    match Program::parse(&src) {
        Ok(_) => String::new(),
        Err(e) => e.join("\n"),
    }
}

/// What would have to hold before a call goes out is refused, where the
/// engine hears of the search once it is made.
#[test]
fn what_cannot_hold_a_providers_search_is_refused() {
    let own = "web_search { protocol: anthropic }";
    assert_eq!(refused(own, ASK), "");
    let says = |more: &str, why: &str| {
        let said = refused(&format!("{own}\n{more}"), ASK);
        assert!(said.contains(why), "{more}\n--- said:\n{said}");
    };
    for line in [
        "approve tool_call leash.web_search by owner",
        "limit tool_call leash.web_search to 5",
        "limit tool_call leash.web_search to 40 per hour",
        "gate tool_call leash.web_search { require question.exists }",
    ] {
        says(
            &format!("policy {{ {line} }}"),
            "cannot hold `web_search`: with `protocol: anthropic`",
        );
    }
    // Another provider's agent has no such search.
    let said = refused(own, &ASK.replace("prompt:", "by: other\n    prompt:"));
    assert!(
        said.contains("agent `other` is on `openai`") && said.contains("brave | searxng | tavily"),
        "{said}"
    );
    // Nor does a step of the program.
    let said = refused(own, "call web_search(query: question) -> answer: Text");
    assert!(said.contains("it is a model that searches"), "{said}");
    // The block holds what the search takes, and no more.
    for (block, why) in [
        (
            "web_search { protocol: anthropic  key: K }",
            "there is no service to give a `key` for",
        ),
        (
            "web_search { protocol: anthropic  allow: [\"a.example\"]  deny: [\"b.example\"] }",
            "an `allow` or a `deny`",
        ),
        (
            "web_search { protocol: anthropic  allow: [\"https://a.example/x\"] }",
            "is not a site",
        ),
        (
            "web_search { protocol: anthropic  allow: [\"*.a.example\"] }",
            "write `a.example`",
        ),
        ("web_search { protocol: anthropic  most: 0 }", "one or more"),
        (
            "web_search { url: \"https://s.example\"  protocol: brave  most: 3 }",
            "`limit tool_call leash.web_search to 5`",
        ),
    ] {
        let said = refused(block, ASK);
        assert!(said.contains(why), "{block}\n--- said:\n{said}");
    }
    // What a search costs is said in the agent's own currency.
    let src = r#"use roles { owner }
use tools { web_search }
web_search { protocol: anthropic }
agent seeker { provider: anthropic  model: "m"  price { input: "1.00"  output: "5.00"  currency: EUR } }
workflow main() -> Text { return "x" }"#;
    let said = Program::parse(src).err().unwrap().join("\n");
    assert!(said.contains("searches: \"9.20\""), "{said}");
    Program::parse(&src.replace("currency: EUR", "currency: EUR  searches: \"9.20\"")).unwrap();
}
