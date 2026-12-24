//! A model that cannot be had in the middle of its work: the next attempt
//! goes on from there. And `timeout:` on an agent, for one answer of a model.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn request(s: &std::net::TcpStream) -> (String, Value) {
    let mut r = BufReader::new(s);
    let (mut first, mut length) = (String::new(), 0);
    r.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).unwrap();
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    (path, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// What the second request to the model meets.
#[derive(Clone, Copy, PartialEq)]
enum Meets {
    Down,
    /// It goes on for ever, and never rests.
    Endless,
    /// The connection is closed in the middle of the answer.
    Cut,
    /// Nothing: the model is there each time. It looks, hands in one word
    /// too few, and three words once it is told.
    Nothing,
}

type Heard = Arc<Mutex<Vec<(String, Value)>>>;

/// A model that looks something up and then says what it found, and the
/// service it looks it up in.
fn service(meets: Meets) -> (u16, Heard) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let heard: Heard = Arc::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let heard = heard.clone();
            std::thread::spawn(move || {
                let (path, body) = request(&s);
                let nth = {
                    let mut all = heard.lock().unwrap();
                    let of = path.split('?').next().unwrap_or("").to_string();
                    let nth = all.iter().filter(|(p, _)| *p == of).count();
                    all.push((of, body.clone()));
                    nth
                };
                let mut out = &s;
                let mut say = |t: &str| {
                    out.write_all(t.as_bytes())
                        .and_then(|_| out.flush())
                        .is_ok()
                };
                let whole = |v: &Value| {
                    let v = v.to_string();
                    format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{v}", v.len())
                };
                if !path.contains("completions") {
                    say(&whole(&json!("the lamp is in the attic")));
                    return;
                }
                let call = |name: &str, args: Value| {
                    json!({"choices": [{"message": {"content": null, "tool_calls": [
                        {"id": "c1", "type": "function", "function": {"name": name, "arguments": args.to_string()}}
                    ]}}], "usage": {"prompt_tokens": 10, "completion_tokens": 5}})
                };
                if meets == Meets::Nothing {
                    let read = body["messages"].to_string();
                    let next = match () {
                        _ if read.contains("was refused") || read.contains("rejected") => {
                            call("submit", json!({"said": "in the attic"}))
                        }
                        _ if read.contains("the lamp is in the attic") => {
                            call("submit", json!({"said": "upstairs"}))
                        }
                        _ => call("look", json!({"q": "lamp"})),
                    };
                    say(&whole(&next));
                    return;
                }
                match nth {
                    0 => say(&whole(&call("look", json!({"q": "lamp"})))),
                    1 => match meets {
                        Meets::Down => say("HTTP/1.1 503 Service Unavailable\r\nconnection: close\r\ncontent-length: 4\r\n\r\ndown"),
                        Meets::Endless => {
                            say("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n");
                            for _ in 0..100 {
                                std::thread::sleep(Duration::from_millis(100));
                                if !say(" ") {
                                    break;
                                }
                            }
                            true
                        }
                        Meets::Nothing => true,
                        Meets::Cut => say("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: 5000\r\n\r\n{\"choices\""),
                    },
                    _ => say(&whole(&call("submit", json!({"said": "in the attic"})))),
                };
            });
        }
    });
    (port, kept)
}

fn journal() -> String {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("leash-going-on-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join(format!("{n}.jsonl")).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&at);
    at
}

fn source(port: u16, on_agent: &str, on_task: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent a {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  model: "m"  key: NONE  {on_agent} }}
agent b {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  model: "n"  key: NONE }}
api house {{ url: "http://127.0.0.1:{port}"  tool look(q: Text) -> Text reads get "/look" "Looks for a thing." }}
main() -> Text {{
  agent: a
  task find -> said: Text {{
    goal: "Say where the lamp is."
    tools: [look]
    ensure said.words >= 1
    {on_task}
  }}
  return said
}}
"#
    )
}

fn play(src: &str) -> (Outcome, String) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let at = journal();
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    (out, std::fs::read_to_string(at).unwrap())
}

fn asked(heard: &Heard, path: &str) -> Vec<Value> {
    let all = heard.lock().unwrap();
    let its = all.iter().filter(|(p, _)| p.ends_with(path));
    its.map(|(_, b)| b.clone()).collect()
}

#[test]
fn the_next_attempt_goes_on_where_the_model_was_lost() {
    for (meets, on_agent) in [
        (Meets::Down, "tries: 1"),
        (Meets::Cut, "tries: 1"),
        (Meets::Endless, "timeout: 1s"),
    ] {
        let (port, heard) = service(meets);
        let began = Instant::now();
        let (out, journal) = play(&source(port, on_agent, "on fail transient { retry 1 }"));
        assert!(
            matches!(&out, Outcome::Done(v) if v == "in the attic"),
            "{out:?}\n{journal}"
        );
        assert!(began.elapsed() < Duration::from_secs(8));
        // What it had found is not looked up again, nor asked of the model.
        assert_eq!(asked(&heard, "/look").len(), 1, "{journal}");
        let models = asked(&heard, "/completions");
        assert_eq!(models.len(), 3, "{journal}");
        // The question nobody answered is put again as it was: not a word of
        // the failure, which was none of the model's.
        assert_eq!(models[1]["messages"], models[2]["messages"]);
        assert!(models[2].to_string().contains("in the attic"), "{journal}");
        assert!(journal.contains(r#""goes_on":"a""#), "{journal}");
        // Two turns were paid for, and not three.
        assert_eq!(journal.matches(r#""replayed":true"#).count(), 1);
    }
}

#[test]
fn an_answer_that_takes_too_long_is_a_passing_failure() {
    let (port, _) = service(Meets::Endless);
    let (out, _) = play(&source(
        port,
        "timeout: 1s",
        "on fail { notify owner \"lost\" then abort }",
    ));
    assert!(
        matches!(&out, Outcome::Failed(why) if why.contains("its answer was not done within 1s (`timeout`)")),
        "{out:?}"
    );
}

#[test]
fn another_agent_begins_from_the_beginning() {
    let (port, heard) = service(Meets::Down);
    let (out, journal) = play(&source(
        port,
        "tries: 1",
        "on fail { escalate to b then notify owner \"lost\" then abort }",
    ));
    assert!(matches!(&out, Outcome::Done(_)), "{out:?}\n{journal}");
    let models = asked(&heard, "/completions");
    // What the first one said and called is not put in its mouth.
    assert_eq!(models[2]["model"], "n");
    let messages = models[2]["messages"].as_array().unwrap();
    assert!(messages.iter().all(|m| m["role"] != "assistant"));
}

#[test]
fn a_test_plays_it_and_a_recorded_run_is_a_test_of_it() {
    let (port, _) = service(Meets::Down);
    let src = source(port, "tries: 1", "on fail transient { retry 1 }");
    let with = format!(
        r#"{src}
test "it goes on" {{
  run main() as owner
  tool look returns "the lamp is in the attic"
  task find calls look(q: "lamp") then fails "503" then returns "in the attic"
  expect called look 1 time
  expect result == "in the attic"
}}
"#
    );
    let p = Program::parse(&with).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let failures = p.test().remove(0).failures;
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn a_timeout_is_not_for_a_model_that_draws() {
    let said = Program::parse(
        "use roles { owner }\nagent d { provider: openai  model: \"m\"  key: K  does: text_to_image  timeout: 1m }\nmain() -> Text { return \"x\" }\n",
    );
    let said = said.map(|_| ()).unwrap_err().join("\n");
    assert!(
        said.contains("`timeout` is how long one answer of a model may take"),
        "{said}"
    );
}

const THREE: &str = "ensure said.words >= 3 else \"three words\"";

/// The messages of the third request, as they were sent.
fn third(heard: &Heard) -> Vec<Value> {
    let models = asked(heard, "/completions");
    assert!(models.len() >= 3, "{models:?}");
    models[2]["messages"].as_array().unwrap().clone()
}

#[test]
fn a_refused_result_is_mended_where_it_was_handed_in() {
    for on_fail in [
        "on fail output { retry 1 in place }",
        "on fail { retry 1 in place then notify owner \"lost\" then abort }",
    ] {
        let (port, heard) = service(Meets::Nothing);
        let (out, journal) = play(&source(port, "", &format!("{THREE}\n{on_fail}")));
        assert!(
            matches!(&out, Outcome::Done(v) if v == "in the attic"),
            "{out:?}\n{journal}"
        );
        // What it had found is not looked up again.
        assert_eq!(asked(&heard, "/look").len(), 1, "{journal}");
        let models = asked(&heard, "/completions");
        assert_eq!(models.len(), 3, "{journal}");
        // All it had read stands as it was, and the refusal answers its call.
        let (before, now) = (models[1]["messages"].as_array().unwrap(), third(&heard));
        assert_eq!(before[..], now[..before.len()]);
        let last = &now[now.len() - 1];
        assert_eq!(
            (now.len(), &last["role"]),
            (before.len() + 2, &json!("tool"))
        );
        let said = last["content"].as_str().unwrap();
        assert!(said.contains("`said` was refused: ") && said.contains("three words"));
        assert!(!now[1].to_string().contains("earlier attempts"));
        // It is an attempt like another: refused, and on record.
        assert_eq!(
            journal.matches(r#""kind":"task.attempt_failed""#).count(),
            1
        );
    }
}

#[test]
fn without_a_word_of_it_another_conversation_begins() {
    let (port, heard) = service(Meets::Nothing);
    let on = format!("{THREE}\non fail output {{ retry 1 }}");
    let (out, journal) = play(&source(port, "", &on));
    assert!(matches!(&out, Outcome::Done(_)), "{out:?}\n{journal}");
    let now = third(&heard);
    assert!(now.iter().all(|m| m["role"] != "assistant"), "{now:?}");
    assert!(now[1].to_string().contains("earlier attempts"), "{now:?}");
}

#[test]
fn another_agent_is_told_what_was_refused_in_place() {
    let (port, heard) = service(Meets::Nothing);
    let on = format!(
        "{THREE}\nensure said.words != 3 else \"not that\"\non fail {{ retry 1 in place then escalate to b then notify owner \"lost\" then abort }}"
    );
    let (out, journal) = play(&source(port, "", &on));
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}\n{journal}");
    let models = asked(&heard, "/completions");
    let first_of_b = models.iter().find(|m| m["model"] == "n").unwrap();
    let messages = first_of_b["messages"].as_array().unwrap();
    assert!(messages.iter().all(|m| m["role"] != "assistant"));
    let told = messages.last().unwrap()["content"].as_str().unwrap();
    assert!(
        told.contains("- attempt 1: ") && told.contains("- attempt 2: "),
        "{told}"
    );
}

/// The process dies just after the result was refused: another goes on in the
/// same conversation, and pays for the last answer alone.
#[test]
fn a_run_cut_after_a_refusal_goes_on_in_place() {
    let (port, heard) = service(Meets::Nothing);
    let on = format!("{THREE}\non fail output {{ retry 1 in place }}");
    let src = source(port, "", &on);
    let p = Program::parse(&src).unwrap();
    let (_, whole) = play(&src);
    let upto = whole.find("task.attempt_failed").unwrap();
    let upto = upto + whole[upto..].find('\n').unwrap() + 1;
    let at = journal();
    std::fs::write(&at, &whole[..upto]).unwrap();
    let before = asked(&heard, "/completions").len();
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(&out, Outcome::Done(v) if v == "in the attic"));
    assert_eq!(asked(&heard, "/completions").len(), before + 1);
    assert_eq!(asked(&heard, "/look").len(), 1);
}

#[test]
fn a_test_plays_a_refusal_in_place() {
    let on = format!("{THREE}\non fail output {{ retry 2 in place }}");
    let src = source(9, "", &on);
    let with = format!(
        r#"{src}
test "it is mended" {{
  run main() as owner
  tool look returns "the lamp is in the attic"
  task find calls look(q: "lamp") then returns "upstairs" then returns "in the attic"
  expect called look 1 time
  expect result == "in the attic"
}}
"#
    );
    let p = Program::parse(&with).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let failures = p.test().remove(0).failures;
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn only_a_result_is_mended_in_place() {
    for on in [
        "on fail transient { retry 2 in place }",
        "on fail transient | output { retry 2 in place }",
    ] {
        let said = Program::parse(&source(9, "", on)).err();
        let refused = said.is_some_and(|e| e.join("\n").contains("`in place` is for a result"));
        assert_eq!(refused, !on.contains("output"), "{on}");
    }
}

/// What an agent called in an earlier turn goes back to its provider as the
/// calls they were, each with its answer, and not as words of the user's.
#[test]
fn earlier_calls_go_back_as_calls() {
    let kept = r#"- house.look with {"q":"lamp"}: answered "attic,\n- house.look with {}: answered \"no\""
- house.look with {"q":"box"}: failed, "down""#;
    let turn = |calls: Value| json!([{"user": "Where?", "assistant": "Attic.", "calls": calls}]);
    let program = |provider: &str, port: u16| {
        format!(
            r#"use roles {{ owner }}
agent a {{ provider: {provider}  url: "http://127.0.0.1:{port}"  model: "m"  key: NONE }}
api house {{ url: "http://127.0.0.1:{port}"  tool look(q: Text) -> Text reads get "/look" "Looks for a thing." }}
type Turn {{ user: Text, assistant: Text, calls: Text? }}
main(before: List<Turn>) -> Text {{
  agent: a
  on fail {{ notify owner "lost" then abort }}
  task say -> said: Text {{ goal: "Which box?"  history: before  tools: [look]  ensure said.words >= 1 }}
  return said
}}
"#
        )
    };
    let sent = |provider: &str, calls: Value| -> Vec<Value> {
        let (port, heard) = service(Meets::Down);
        let p = Program::parse(&program(provider, port)).unwrap_or_else(|e| panic!("{e:?}"));
        let engine = Engine::live(&p).without_sleeping().journal(&journal());
        let _ = engine.run(None, &json!({"before": turn(calls)}), &json!({}), "owner");
        let all = heard.lock().unwrap();
        let (_, first) = all.iter().find(|(_, b)| b["messages"].is_array()).unwrap();
        first["messages"].as_array().unwrap().clone()
    };

    let m = sent("anthropic", json!(kept));
    assert_eq!(m.len(), 5, "{m:?}");
    assert_eq!(m[0], json!({"role": "user", "content": "Where?"}));
    let (made, had) = (&m[1]["content"], &m[2]["content"]);
    assert_eq!(m[1]["role"], "assistant");
    assert_eq!(
        (&made[0]["type"], &made[0]["name"], &made[0]["input"]),
        (&json!("tool_use"), &json!("look"), &json!({"q": "lamp"}))
    );
    assert_eq!(made.as_array().unwrap().len(), 2);
    assert_eq!(had[0]["tool_use_id"], made[0]["id"]);
    // An answer of several lines says nothing of another call.
    let said = had[0]["content"].as_str().unwrap();
    assert!(said.starts_with("attic,\n- house.look with {}"), "{said}");
    assert_eq!(
        (&had[0]["is_error"], &had[1]["is_error"]),
        (&json!(false), &json!(true))
    );
    assert!(m[3]["content"].to_string().contains("Attic."), "{m:?}");
    assert!(m[4]["content"].to_string().contains("Which box?"), "{m:?}");

    let m = sent("openai", json!(kept));
    let roles: Vec<&str> = m.iter().filter_map(|m| m["role"].as_str()).collect();
    assert_eq!(
        roles[roles.len() - 6..],
        ["user", "assistant", "tool", "tool", "assistant", "user"]
    );
    let at = roles.iter().position(|r| *r == "tool").unwrap();
    let call = &m[at - 1]["tool_calls"][0];
    assert_eq!(call["function"]["arguments"], r#"{"q":"lamp"}"#);
    assert_eq!(m[at]["tool_call_id"], call["id"]);

    // So does a list that says who speaks: an agent's words go in one message
    // with its calls, as its provider has them.
    let said = json!([
        {"role": "user", "text": "Where?", "calls": []},
        {"role": "assistant", "text": "Let me look.", "calls": [
            {"tool": "house.look", "input": r#"{"q":"lamp"}"#, "answer": "attic", "ok": true, "failed": null},
            {"tool": "house.look", "input": r#"{"q":"box"}"#, "answer": "", "ok": false, "failed": "down"}]},
        {"role": "assistant", "text": "Attic.", "calls": []}
    ]);
    let by_role = |provider: &str| -> Vec<Value> {
        let (port, heard) = service(Meets::Down);
        let src = program(provider, port).replace(
            "type Turn { user: Text, assistant: Text, calls: Text? }",
            "type Side = \"user\" | \"assistant\"\ntype Turn { role: Side, text: Text, calls: List<TaskCall> }",
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let engine = Engine::live(&p).without_sleeping().journal(&journal());
        let _ = engine.run(None, &json!({"before": said}), &json!({}), "owner");
        let all = heard.lock().unwrap();
        let (_, first) = all.iter().find(|(_, b)| b["messages"].is_array()).unwrap();
        first["messages"].as_array().unwrap().clone()
    };
    let m = by_role("anthropic");
    let roles: Vec<&str> = m.iter().filter_map(|m| m["role"].as_str()).collect();
    assert_eq!(
        roles,
        ["user", "assistant", "user", "assistant", "user"],
        "{m:?}"
    );
    let made = &m[1]["content"];
    assert_eq!(made[0], json!({"type": "text", "text": "Let me look."}));
    assert_eq!(made[1]["input"], json!({"q": "lamp"}));
    assert_eq!(
        (&made[1]["type"], &made[2]["type"]),
        (&json!("tool_use"), &json!("tool_use"))
    );
    assert_eq!(m[2]["content"][1]["tool_use_id"], made[2]["id"]);
    assert_eq!(m[2]["content"][1]["is_error"], true);
    let m = by_role("openai");
    let at = m.iter().position(|m| m["role"] == "tool").unwrap();
    assert_eq!(m[at - 1]["content"], "Let me look.");
    assert_eq!(m[at - 1]["tool_calls"].as_array().unwrap().len(), 2);
    assert_eq!(m[at + 1]["tool_call_id"], m[at - 1]["tool_calls"][1]["id"]);
    assert_eq!(m[at + 2]["content"], "Attic.");

    // Words of the program's own, and what was kept by an older engine, are
    // told as words.
    for old in [
        "looked twice",
        r#"- house.look with {"q":"lamp"}: answered attic"#,
    ] {
        let m = sent("anthropic", json!(old));
        assert_eq!(m.len(), 3, "{m:?}");
        assert!(m[0].to_string().contains("What you called then"), "{m:?}");
    }
}
