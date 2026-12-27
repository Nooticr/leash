//! `record: result`, on an agent: what it was asked, what it said and what
//! its tools answered are not in the run's journal.

use leash::{Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

type Heard = Arc<Mutex<Vec<String>>>;

/// A model that looks a customer up, then hands in what it found; and the
/// service it looks them up in.
fn model() -> (u16, Heard) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let heard: Heard = Default::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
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
            let body = String::from_utf8_lossy(&body).to_string();
            kept.lock()
                .unwrap()
                .push(format!("{} {body}", first.trim()));
            let call = |name: &str, args: Value| json!([{"id": "1", "type": "function", "function": {"name": name, "arguments": args.to_string()}}]);
            let said = if first.contains("/look") {
                json!({"text": "SECRET-ANSWER lives in Lyon"})
            } else if body.contains("SECRET-ANSWER") {
                json!({"choices": [{"message": {"content": "SECRET-THOUGHT", "tool_calls": call("submit", json!({"out": "Lyon"}))}}], "usage": {"prompt_tokens": 7, "completion_tokens": 3}})
            } else {
                json!({"choices": [{"message": {"content": "SECRET-THOUGHT", "tool_calls": call("look", json!({"who": "SECRET-NAME"}))}}], "usage": {"prompt_tokens": 7, "completion_tokens": 3}})
            }
            .to_string();
            let mut out = &s;
            let _ = write!(
                out,
                "HTTP/1.1 200 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
                said.len()
            );
        }
    });
    (port, heard)
}

fn program(port: u16, record: &str) -> String {
    format!(
        r#"use roles {{ owner }}
api shop {{
  url: "http://127.0.0.1:{port}"
  tool look(who: Text) -> Text get "/look"
  tool send(to: Text) -> Text post "/send" once "Send."
}}
agent helper {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  model: "m"  {record} }}
main(who: Text) -> Text {{
  task find -> out: Text {{
    by: helper
    goal: "Where does SECRET-{{who}} live?"
    tools: [look]
    ensure out.len < 40
  }}
  return out
}}
"#
    )
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("leash-unrecorded-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(src: &str, journal: &std::path::Path) -> Outcome {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    leash::Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"who": "ANA"}), &json!({}), "owner")
        .unwrap()
        .outcome
}

#[test]
fn the_words_of_such_an_agent_are_not_in_the_journal() {
    let (port, heard) = model();
    let dir = scratch("words");
    let (all, result) = (dir.join("all.jsonl"), dir.join("result.jsonl"));
    assert!(matches!(run(&program(port, ""), &all), Outcome::Done(_)));
    let whole = std::fs::read_to_string(&all).unwrap();
    for word in ["SECRET-THOUGHT", "SECRET-NAME", "SECRET-ANSWER"] {
        assert!(whole.contains(word), "{word} is kept where nothing is said");
    }
    heard.lock().unwrap().clear();
    let out = run(&program(port, "record: result"), &result);
    assert!(
        matches!(&out, Outcome::Done(v) if v == &json!("Lyon")),
        "{out:?}"
    );
    // The model was asked, and its tool called, as ever.
    assert_eq!(heard.lock().unwrap().len(), 3);
    let kept = std::fs::read_to_string(&result).unwrap();
    for word in [
        "SECRET-THOUGHT",
        "SECRET-NAME",
        "SECRET-ANSWER",
        "Where does",
    ] {
        assert!(!kept.contains(word), "{word}: {kept}");
    }
    // What is left says how it went: the turns, the tool, the tokens.
    let events: Vec<Value> = kept
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let of = |k: &str| events.iter().filter(|e| e["kind"] == k).collect::<Vec<_>>();
    assert_eq!(of("agent.turn").len(), 2);
    assert_eq!(of("agent.turn")[0]["data"]["input_tokens"], 7);
    assert_eq!(of("tool.called")[0]["data"]["tool"], "shop.look");
    assert_eq!(of("tool.called")[0]["data"]["unrecorded"], true);
    assert_eq!(of("tool.returned")[0]["data"]["ok"], true);
    assert_eq!(of("task.done")[0]["data"]["output"], "Lyon");

    // It holds its order, and is read again without the model being asked.
    heard.lock().unwrap().clear();
    let again = run(&program(port, "record: result"), &result);
    assert!(matches!(again, Outcome::Done(_)));
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn a_task_cut_short_is_done_again_from_its_beginning() {
    let (port, heard) = model();
    let dir = scratch("again");
    let journal = dir.join("r.jsonl");
    let src = program(port, "record: result");
    assert!(matches!(run(&src, &journal), Outcome::Done(_)));
    // As if the machine had stopped after the tool answered.
    let text = std::fs::read_to_string(&journal).unwrap();
    let cut: Vec<&str> = text.lines().collect();
    let at = cut
        .iter()
        .position(|l| l.contains("\"tool.returned\""))
        .unwrap();
    std::fs::write(&journal, cut[..=at].join("\n") + "\n").unwrap();
    heard.lock().unwrap().clear();
    let out = run(&src, &journal);
    assert!(
        matches!(&out, Outcome::Done(v) if v == &json!("Lyon")),
        "{out:?}"
    );
    assert_eq!(heard.lock().unwrap().len(), 3, "nothing was taken up");
    let kept = std::fs::read_to_string(&journal).unwrap();
    assert!(!kept.contains("SECRET"), "{kept}");
}

#[test]
fn it_has_no_tool_that_acts() {
    let refused = |src: &str, why: &str| match Program::parse(src) {
        Ok(_) => panic!("it was taken: {why}"),
        Err(e) => assert!(e.iter().any(|m| m.contains(why)), "{}", e.join("\n")),
    };
    refused(
        &program(9, "record: result").replace("tools: [look]", "tools: [look, send]"),
        "is offered `shop.send`, which acts, and may be performed by `helper`, whose calls are not on record",
    );
    refused(
        &program(9, "record: none"),
        "`record` is `all`, what every agent has, or `result`",
    );
    // One made from it is as it is, unless it says otherwise.
    let from = |more: &str| {
        program(9, "record: result")
            .replace(
                "main(",
                &format!("agent other from helper {{ {more} }}\nmain("),
            )
            .replace("by: helper", "by: other")
            .replace("tools: [look]", "tools: [look, send]")
    };
    refused(&from("temperature: 0.1"), "may be performed by `other`");
    assert!(Program::parse(&from("record: all")).is_ok());
}
