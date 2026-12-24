//! A maker's key (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`) is sent to the maker only: an agent
//! with a `url:` of its own is asked with the key it names, or with none. A test binary of its
//! own: it sets the process's environment, which no other test may see.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

use leash::{Engine, Outcome, Program};
use serde_json::json;

/// A model's server of either protocol, which keeps the header lines it was sent.
fn model_server(code: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(vec![]));
    let keep = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let (mut length, mut head) = (0, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            keep.lock().unwrap().push(head.clone());
            let reply = match head.contains("/chat/completions") {
                true => json!({"choices": [{"message": {"role": "assistant", "content": "Hello"},
                    "finish_reason": "stop"}], "usage": {"prompt_tokens": 3, "completion_tokens": 1}}),
                false => json!({"content": [{"type": "text", "text": "Hello"}], "stop_reason": "end_turn",
                    "usage": {"input_tokens": 3, "output_tokens": 1}}),
            }
            .to_string();
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (url, seen)
}

fn run(agent: &str) -> Outcome {
    let src = format!(
        "agent a {{ {agent} }}\nmain() -> Text {{\n  agent: a\n  task reply -> t: Text {{ prompt: \"Hi\"  ensure t != \"\" }}\n  return t\n}}\n"
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    Engine::live(&p)
        .run(None, &json!({}), &json!({}), "")
        .unwrap()
        .outcome
}

#[test]
fn a_makers_key_goes_to_the_maker_only() {
    std::env::set_var("OPENAI_API_KEY", "sk-of-the-maker");
    std::env::set_var("ANTHROPIC_API_KEY", "sk-of-the-maker");
    std::env::set_var("OTHER_KEY", "sk-of-this-server");
    let (url, seen) = model_server("200 OK");
    std::env::set_var("MODEL_URL", &url);
    let last = || seen.lock().unwrap().last().cloned().unwrap_or_default();

    // Written in the program or held in a variable, the address is another's.
    for at in [format!("\"{url}\""), "MODEL_URL".into()] {
        for (provider, model) in [("openai", "llama3.2"), ("anthropic", "claude-haiku-5-5")] {
            let agent = format!("provider: {provider}  url: {at}  model: \"{model}\"");
            let out = run(&agent);
            assert!(matches!(&out, Outcome::Done(v) if v == "Hello"), "{out:?}");
            assert!(!last().contains("sk-"), "{}", last());
            // The key it names is sent there.
            run(&format!("{agent}  key: OTHER_KEY"));
            assert!(last().contains("sk-of-this-server"), "{}", last());
        }
    }

    // A server that wants one is answered with how to name it.
    let (shut, _) = model_server("401 Unauthorized");
    let out = run(&format!("provider: openai  url: \"{shut}\"  model: \"m\""));
    let Outcome::Failed(why) = &out else {
        panic!("{out:?}")
    };
    assert!(
        why.contains("No key was sent") && why.contains("`key: NAME`"),
        "{why}"
    );
}

#[test]
fn which_addresses_are_the_makers_own() {
    let var = |agent: &str| {
        let src = format!("agent a {{ {agent} }}\nmain() -> Text {{\n  agent: a\n  task t -> t: Text {{ prompt: \"Hi\"  ensure t != \"\" }}\n  return t\n}}\n");
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
        p.file.agents[0].key_var().map(str::to_string)
    };
    let of = |url: &str| var(&format!("provider: openai  model: \"m\"  url: \"{url}\""));
    assert_eq!(
        var("provider: openai  model: \"m\"").as_deref(),
        Some("OPENAI_API_KEY")
    );
    for own in ["https://api.openai.com/v1", "https://eu.api.openai.com/v1"] {
        assert_eq!(of(own).as_deref(), Some("OPENAI_API_KEY"), "{own}");
    }
    for other in [
        "http://api.openai.com/v1",
        "https://api.openai.com.example.org/v1",
        "https://notopenai.com/v1",
        "https://example.org/openai.com",
        "https://openai.com@example.org/v1",
        "https://openrouter.ai/api/v1",
    ] {
        assert_eq!(of(other), None, "{other}");
    }
}
