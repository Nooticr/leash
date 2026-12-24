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
