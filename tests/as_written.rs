//! `prompt:` in place of `goal:`: the model is sent the words as they are
//! written, and what it answers in words is the result.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What was sent; `null` of a tool's own request, which has no body.
fn request(s: &std::net::TcpStream) -> Value {
    let mut r = BufReader::new(s);
    let mut length = 0;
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
    serde_json::from_slice(&body).unwrap_or(Value::Null)
}

/// A model that gives these messages in turn, and keeps what it was sent.
fn model(answers: Vec<Value>) -> (u16, Arc<Mutex<Vec<Value>>>) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(vec![]));
    let kept = asked.clone();
    std::thread::spawn(move || {
        let mut left = answers.into_iter();
        for s in at.incoming().flatten() {
            let sent = request(&s);
            let of_a_tool = sent.is_null();
            if !of_a_tool {
                kept.lock().unwrap().push(sent);
            }
            let v = if of_a_tool {
                json!(42)
            } else {
                let m = left
                    .next()
                    .expect("asked more often than there are answers");
                json!({"choices": [{"message": m, "finish_reason": "stop"}], "usage": {"prompt_tokens": 7, "completion_tokens": 3}})
            };
            let v = v.to_string();
            let mut out = &s;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}",
                v.len()
            );
        }
    });
    (port, asked)
}

fn words(said: &str) -> Value {
    json!({"role": "assistant", "content": said})
}

fn calls(name: &str, args: Value) -> Value {
    json!({"role": "assistant", "content": null, "tool_calls": [
        {"id": "c-1", "type": "function", "function": {"name": name, "arguments": args.to_string()}}]})
}

struct Played {
    out: Outcome,
    asked: Vec<Value>,
    events: Vec<Value>,
}

impl Played {
    fn text(&self) -> &str {
        match &self.out {
            Outcome::Done(v) => v.as_str().unwrap_or_else(|| panic!("{v}")),
            _ => panic!("{:?}", self.out),
        }
    }
    fn kinds(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter_map(|e| e["kind"].as_str())
            .collect()
    }
}

fn play(settings: &str, rest: &str, answers: Vec<Value>, inputs: Value) -> Played {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir: PathBuf =
        std::env::temp_dir().join(format!("leash-as-written-{}/{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (port, asked) = model(answers);
    let src = format!(
        "use roles {{ owner }}\nagent writer {{\n  provider: openai\n  model: \"m-1\"\n  url: \"http://127.0.0.1:{port}/v1\"\n{settings}\n}}\n{rest}\n"
    );
    let src = src.replace("PORT", &port.to_string());
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(&dir.to_string_lossy())
        .unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let journal = dir.join("j.jsonl").to_string_lossy().to_string();
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap()
        .outcome;
    let text = std::fs::read_to_string(&journal).unwrap();
    let events = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let asked = asked.lock().unwrap().clone();
    Played { out, asked, events }
}

#[test]
fn the_words_go_as_they_are_and_the_answer_is_the_result() {
    let p = play(
        "",
        r#"
main(topic: Text) -> Text {
  agent: writer
  task joke -> said: Text {
    prompt: "Tell a joke about {topic}."
    ensure said.len < 200
  }
  return said
}"#,
        vec![words("  Why did the crab blush?\n")],
        json!({"topic": "crabs"}),
    );
    assert_eq!(p.text(), "Why did the crab blush?");
    assert_eq!(p.asked.len(), 1);
    let sent = &p.asked[0];
    assert_eq!(
        sent["messages"],
        json!([{"role": "user", "content": "Tell a joke about crabs."}])
    );
    assert!(sent.get("tools").is_none(), "{sent}");
    assert!(sent.get("response_format").is_none(), "{sent}");
    assert!(!p.kinds().contains(&"output.taken"), "{:?}", p.kinds());
}

#[test]
fn a_model_that_answers_in_json_elsewhere_answers_in_words_here() {
    let p = play(
        "  tool_calls: json\n  system: \"You are brief.\"",
        r#"
main() -> Text {
  agent: writer
  task joke -> said: Text {
    prompt: "Tell a joke."
    ensure said.exists
  }
  return said
}"#,
        vec![words("{\"a\": 1} is a joke")],
        json!({}),
    );
    assert_eq!(p.text(), "{\"a\": 1} is a joke");
    assert_eq!(
        p.asked[0]["messages"],
        json!([{"role": "system", "content": "You are brief."}, {"role": "user", "content": "Tell a joke."}])
    );
    assert!(p.asked[0].get("response_format").is_none());
}

const LOOKUP: &str = r#"
api sums {
  url: "http://127.0.0.1:PORT"
  tool twice(n: Int) -> Int reads get "/twice/{n}" "Twice a number."
}
"#;

#[test]
fn with_tools_it_works_until_it_answers_in_words() {
    let p = play(
        "",
        &format!(
            "{LOOKUP}{}",
            r#"
main() -> Text {
  agent: writer
  task sum -> said: Text {
    prompt: "What is twice 21?"
    tools: [twice]
    ensure said.contains("42") else "say the number"
  }
  return said
}"#
        ),
        vec![
            calls("twice", json!({"n": 21})),
            words("It is a lot."),
            words("It is 42."),
        ],
        json!({}),
    );
    assert_eq!(p.text(), "It is 42.");
    let names: Vec<&str> = p.asked[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["function"]["name"].as_str())
        .collect();
    assert_eq!(names, ["twice"], "neither `submit` nor `calc`");
    // Refused, it is told what it does not meet, and not of a tool it lacks.
    let last = p.asked.last().unwrap()["messages"].to_string();
    assert!(last.contains("say the number"), "{last}");
    assert!(!last.contains("submit"), "{last}");
}

#[test]
fn an_answer_too_long_is_shown_back_as_the_words_it_was() {
    let p = play(
        "",
        r#"
main() -> Text {
  agent: writer
  task joke -> said: Text {
    prompt: "Tell a joke."
    ensure said.len < 12
  }
  return said
}"#,
        vec![words("a \"long\" joke of many words"), words("a joke")],
        json!({}),
    );
    assert_eq!(p.text(), "a joke");
    let again = p.asked[1]["messages"][0]["content"].as_str().unwrap();
    assert!(again.starts_with("Tell a joke.\n\nYour earlier"), "{again}");
    assert!(
        again.ends_with(":\n\na \"long\" joke of many words"),
        "{again}"
    );
    assert!(!again.contains("JSON"), "{again}");
}

#[test]
fn what_is_not_a_text_is_handed_in_as_ever_with_no_word_added() {
    let p = play(
        "",
        r#"
type Joke { setup: Text, punchline: Text }
main() -> Text {
  agent: writer
  task joke -> j: Joke {
    prompt: "Tell a joke."
    ensure j.setup.exists
  }
  return j.punchline
}"#,
        vec![calls(
            "submit",
            json!({"j": {"setup": "Why?", "punchline": "Because."}}),
        )],
        json!({}),
    );
    assert_eq!(p.text(), "Because.");
    assert_eq!(
        p.asked[0]["messages"],
        json!([{"role": "user", "content": "Tell a joke."}])
    );
    assert_eq!(p.asked[0]["tools"].as_array().unwrap().len(), 1);
}

#[test]
fn what_the_task_itself_names_still_goes_beside_the_words() {
    let p = play(
        "",
        r#"
main(note: Text) -> Text {
  agent: writer
  let kept = "on file: {note}"
  task sum -> said: Text {
    prompt: "Sum up. It must meet:\n{checks}"
    reads: [kept]
    ensure said.len < 40
  }
  return said
}"#,
        vec![words("short")],
        json!({"note": "n-1"}),
    );
    assert_eq!(p.text(), "short");
    let sent = p.asked[0]["messages"][0]["content"].as_str().unwrap();
    assert!(
        sent.starts_with("Sum up. It must meet:\n- said.len < 40"),
        "{sent}"
    );
    assert!(sent.contains("on file: n-1"), "{sent}");
    assert!(!sent.contains("submit"), "{sent}");
}

#[test]
fn nothing_said_is_none_where_the_result_may_be_missing() {
    let src = r#"
main() -> Text {
  agent: writer
  task look -> said: Text? {
    prompt: "What is on the page? Say nothing if it is blank."
    ensure (said ?? "").len < 9
  }
  return said ?? "blank"
}"#;
    assert_eq!(play("", src, vec![words("")], json!({})).text(), "blank");
    assert_eq!(play("", src, vec![words("a")], json!({})).text(), "a");
}

const TOLD: &str = r#"
use roles { owner }
agent writer { provider: openai model: "m-1" }
main(topic: Text) -> Text {
  agent: writer
  task joke -> said: Text {
    prompt: "Tell a joke about {topic}."
    ensure said.len < 20
  }
  return said
}
"#;

#[test]
fn a_test_says_what_it_answers() {
    let tests = r#"
test "it is told these words and no other" {
  run main(topic: "crabs") as owner
  task joke returns "ha"
  expect told joke "Tell a joke about crabs."
  expect !told joke "submit"
  expect !told joke "said.len"
  expect result == "ha"
}
test "too long, then short" {
  run main(topic: "crabs") as owner
  task joke returns "a joke that is too long to be told" then returns "ha"
  expect result == "ha"
}
"#;
    let p =
        Program::parse(&format!("{TOLD}{tests}")).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

#[test]
fn a_task_says_one_or_the_other_once() {
    let refused = |a: &str, b: &str| {
        let src = TOLD.replace(
            "prompt: \"Tell a joke about {topic}.\"",
            &format!("{a}\n    {b}"),
        );
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    let both = refused("goal: \"Tell {topic}\"", "prompt: \"Tell {topic}\"");
    assert!(
        both.contains("or by a `prompt`, sent as it is written"),
        "{both}"
    );
    let twice = refused("prompt: \"Tell {topic}\"", "prompt: \"Tell {topic}\"");
    assert!(twice.contains("says `prompt:` once"), "{twice}");
    let twice = refused("goal: \"Tell {topic}\"", "goal: \"Tell {topic}\"");
    assert!(twice.contains("says `goal:` once"), "{twice}");
}

#[test]
fn in_a_loop_it_is_told_of_the_rounds_only_where_it_says_so() {
    let src = r#"
use roles { owner }
agent writer { provider: openai model: "m-1" }
main() -> Text {
  agent: writer
  kept = repeat up to 3 until said.len < 9 {
    task joke -> said: Text {
      prompt: "Tell a joke.ROUNDS"
      ensure said.exists
    }
    yield said
  }
  return kept
}
test "two rounds" {
  run main() as owner
  task joke returns if round == 1 { "a long joke" } else { "ha" }
  expect result == "ha"
  expect SAID joke "a long joke"
}
"#;
    for (rounds, said) in [("", "!told"), ("\\n{rounds}", "told")] {
        let src = src.replace("ROUNDS", rounds).replace("SAID", said);
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        for t in p.test() {
            assert!(t.failures.is_empty(), "{said}: {:?}", t.failures);
        }
    }
}

#[test]
fn a_workflow_it_may_start_goes_by_its_own_name_and_words() {
    let p = play(
        "",
        r#"
/// Doubles a number.
workflow double(n: Int) -> Text {
  let twice = n * 2
  return "{twice}"
}
main() -> Text {
  agent: writer
  task sum -> said: Text {
    prompt: "Use double on 21."
    tools: [double]
    ensure said.exists
  }
  return said
}"#,
        vec![calls("double", json!({"n": 21})), words("It is 42.")],
        json!({}),
    );
    assert_eq!(p.text(), "It is 42.");
    let f = &p.asked[0]["tools"][0]["function"];
    assert_eq!(f["name"], "double");
    assert_eq!(f["description"], "Doubles a number.");
    assert_eq!(p.asked[1]["messages"][2]["content"], "42");
    // In a test, too.
    let src = r#"
use roles { owner }
agent writer { provider: openai model: "m-1" }
/// Doubles a number.
workflow double(n: Int) -> Text {
  let twice = n * 2
  return "{twice}"
}
main() -> Text {
  agent: writer
  task sum -> said: Text {
    prompt: "Use double on 21."
    tools: [double]
    ensure said.contains("42")
  }
  return said
}
test "it asks for it" {
  run main() as owner
  task sum calls double(n: 21) returns "42 it is"
  expect result == "42 it is"
  expect event tool.returned
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{:?}", t.failures);
    }
}
