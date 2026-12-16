//! A judge behind the `http` door is shown what the task was given. A
//! classifier that judges "the class fits the reply" needs the customer's own
//! reply, which the result holds at most a piece of. A model's judge
//! (`anthropic`, `openai`, `local`) is shown the result alone, as it always
//! was: the inputs travel only in the `http` contract's `inputs` field, which
//! no model door reads. Played for real: the agents are a stub that writes
//! down every turn it is sent.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// An agent behind a URL. A task's turn is answered with `submit`; a judge's
/// turn with a verdict: yes and sure from the classifier (`/laya`), yes from
/// the other (`/model`). Every turn's body is kept, by path.
type Turns = Arc<Mutex<Vec<(String, Value)>>>;

fn agents() -> (u16, Turns) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut length, mut path) = (0, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if path.is_empty() {
                    path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            if reader.read_exact(&mut body).is_err() {
                continue;
            }
            let turn: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let tools: Vec<String> = turn["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t["name"].as_str().map(String::from))
                .collect();
            let answer = if tools.iter().any(|t| t == "verdict") {
                json!({"text": "", "calls": [{"name": "verdict", "args": {"pass": true, "sure": path == "/laya"}}]})
            } else {
                json!({"text": "", "calls": [{"name": "submit", "args": {"read": {"class": "unsubscribe", "quote": "remove me"}}}]})
            };
            sink.lock().unwrap().push((path, turn));
            let out = answer.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
                out.len()
            );
        }
    });
    (port, seen)
}

fn program(port: u16, judges: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "leash-http-judge-{}-{}",
        std::process::id(),
        judges.replace(", ", "-")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = format!(
        r#"
agent reader {{ provider: http  url: "http://127.0.0.1:{port}/reader" }}
agent laya   {{ provider: http  url: "http://127.0.0.1:{port}/laya" }}
agent model  {{ provider: http  url: "http://127.0.0.1:{port}/model" }}
type Read {{ class: Text, quote: Text untrusted }}

workflow main(excerpt: Text untrusted, account: Text) -> Text {{
  agent: reader
  read: Read = task sort {{
    goal: "Say the class of this reply.\n\n{{excerpt}}"
    ensure read.quote.words <= 60 else "a short quote"
    ensure judge by [{judges}] cascade "The class fits the reply."
  }}
  return read.class
}}
"#
    );
    std::fs::write(dir.join("main.leash"), src).unwrap();
    dir
}

fn run(dir: &std::path::Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .args([
            "run",
            "main.leash",
            "main",
            "excerpt=Please remove me from your list, I never asked for this.",
            "account=acct-7",
        ])
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn a_judge_behind_http_is_given_the_task_s_inputs_and_a_sure_yes_ends_the_asking() {
    let (port, seen) = agents();
    let dir = program(port, "laya, model");
    let said = run(&dir);
    assert!(said.contains("unsubscribe"), "{said}");
    let turns = seen.lock().unwrap().clone();
    let laya: Vec<&Value> = turns
        .iter()
        .filter(|(p, _)| p == "/laya")
        .map(|(_, t)| t)
        .collect();
    assert_eq!(laya.len(), 1, "{turns:?}");
    // What the goal names, and nothing it does not: the account is not shown.
    assert_eq!(
        laya[0]["inputs"],
        json!({"excerpt": "Please remove me from your list, I never asked for this."}),
        "{}",
        laya[0]
    );
    // Sure, it ends the asking: the model is never asked.
    assert!(!turns.iter().any(|(p, _)| p == "/model"), "{turns:?}");
}

#[test]
fn every_judge_behind_http_is_given_the_inputs_wherever_it_stands_in_the_cascade() {
    let (port, seen) = agents();
    // The classifier last: it is not asked whether it is sure, so the model
    // first is asked as a cascade's first judge is, and says it is not sure.
    let dir = program(port, "model, laya");
    let said = run(&dir);
    assert!(said.contains("unsubscribe"), "{said}");
    let turns = seen.lock().unwrap().clone();
    let model: Vec<&Value> = turns
        .iter()
        .filter(|(p, _)| p == "/model")
        .map(|(_, t)| t)
        .collect();
    assert_eq!(model.len(), 1, "{turns:?}");
    // Both are behind `http` here: the door decides, not the place.
    assert!(model[0]["inputs"]["excerpt"].is_string(), "{}", model[0]);
    let laya = turns.iter().find(|(p, _)| p == "/laya").map(|(_, t)| t);
    let laya = laya.expect("the last judge is asked after an unsure one");
    assert!(laya["inputs"]["excerpt"].is_string(), "{laya}");
}
