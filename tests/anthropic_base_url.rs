//! `ANTHROPIC_BASE_URL` stands in for an Anthropic agent that names no `url`, and an agent
//! that names one keeps its own. A test binary of its own: it sets the process's environment,
//! which no other test may see.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

/// A Messages server that hands in `answer` and counts what it was asked.
fn model_server(answer: &'static str) -> (String, Arc<Mutex<usize>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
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
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            *count.lock().unwrap() += 1;
            let reply = if body["output_config"].is_object() || body["tools"].is_null() {
                json!({"content": [{"type": "text", "text": json!({"answer": answer}).to_string()}],
                    "stop_reason": "end_turn", "usage": {"input_tokens": 9, "output_tokens": 4}})
            } else {
                json!({"content": [{"type": "tool_use", "id": "c1", "name": "submit", "input": {"answer": answer}}],
                    "stop_reason": "tool_use", "usage": {"input_tokens": 9, "output_tokens": 4}})
            }
            .to_string();
            // Asked for in pieces: a turn that kept seven tokens of what it
            // was sent, and read two from before.
            let said = json!({"answer": answer}).to_string();
            let pieces = [
                json!({"type": "message_start", "message": {"usage": {"input_tokens": 9, "cache_read_input_tokens": 2,
                    "cache_creation_input_tokens": 7, "output_tokens": 1}}}),
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": said}}),
                json!({"type": "content_block_stop", "index": 0}),
                json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 4}}),
                json!({"type": "message_stop"}),
            ];
            let (kind, reply) = match body["stream"] == true {
                true => (
                    "text/event-stream",
                    (pieces.iter())
                        .map(|p| format!("event: {}\ndata: {p}\n\n", p["type"].as_str().unwrap()))
                        .collect(),
                ),
                false => ("application/json", reply),
            };
            let mut out = &stream;
            write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    (url, asked)
}

fn program(agent: &str) -> Program {
    let src = format!(
        r#"use roles {{ owner }}
{agent}
workflow main() -> Text {{
  agent: writer
  return task "Say a word"
}}
"#
    );
    let dir = std::env::temp_dir().join(format!("leash-base-url-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

/// `work(say).tokens_in`: what the task was sent and what it wrote, as the
/// server counted it, for a program that shows it or stops at it.
#[test]
fn a_program_reads_how_many_tokens_a_task_used() {
    let (url, asked) = model_server("a word");
    std::env::set_var("ANTHROPIC_API_KEY", "test");
    let src = format!(
        r#"use roles {{ owner }}
agent writer {{ provider: anthropic model: "m" url: "{url}" }}
workflow main() -> Text {{
  agent: writer
  task word -> answer: Text {{ goal: "Say a word"  ensure !answer.is_blank }}
  let w = work(word)
  return "{{w.turns}} {{w.tokens_in}} {{w.tokens_out}}"
}}
"#
    );
    let dir = std::env::temp_dir().join(format!("leash-tokens-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), 1);
    let want = json!("1 18 4");
    assert!(
        matches!(&r.outcome, Outcome::Done(v) if v == &want),
        "{want}: {:?}",
        r.outcome
    );
}

#[test]
fn the_base_url_stands_in_only_for_an_agent_that_names_none() {
    let (env_url, env_asked) = model_server("from the variable");
    let (own_url, own_asked) = model_server("from its own url");
    std::env::set_var("ANTHROPIC_API_KEY", "test");
    std::env::set_var("ANTHROPIC_BASE_URL", &env_url);

    let p = program(r#"agent writer { provider: anthropic model: "m" }"#);
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Done(v) if v == &json!("from the variable")),
        "{:?}",
        r.outcome
    );
    assert!(*env_asked.lock().unwrap() >= 1);

    let p = program(&format!(
        r#"agent writer {{ provider: anthropic model: "m" url: "{own_url}" }}"#
    ));
    let before = *env_asked.lock().unwrap();
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Done(v) if v == &json!("from its own url")),
        "{:?}",
        r.outcome
    );
    assert!(*own_asked.lock().unwrap() >= 1);
    assert_eq!(
        *env_asked.lock().unwrap(),
        before,
        "its own url was passed over"
    );
}
