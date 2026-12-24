//! What a tool or a model gives back, and how much of it a step is given:
//! all of a long answer, a file whatever it is called, `null`, and an answer
//! that comes whole where pieces were asked for.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;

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

/// How long the text of `/long` is, and the one of `/longer`.
const LONG: usize = 700_000;
const LONGER: usize = 11 * 1024 * 1024;

/// A service, and a model behind it that answers whole, though it was asked
/// for pieces.
fn service() -> u16 {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            std::thread::spawn(move || {
                let (path, body) = request(&s);
                let (kind, said): (&str, Vec<u8>) = match path.as_str() {
                    "/long" => ("text/plain", vec![b'a'; LONG]),
                    "/longer" => ("text/plain", vec![b'a'; LONGER]),
                    "/zip" => ("application/zip", b"PK\x03\x04rest".to_vec()),
                    "/csv" => ("text/csv", b"a,b\n1,2\n".to_vec()),
                    "/where" => (
                        "application/json",
                        b"\"https://files.example/a.csv\"".to_vec(),
                    ),
                    "/null" => ("application/json", b"null".to_vec()),
                    p if p.contains("chat/completions") => {
                        assert_eq!(body["stream"], true, "asked for in pieces");
                        let f = json!({"name": "submit", "arguments": "{\"r\": {\"said\": \"whole\"}}"});
                        let call = json!([{"id": "c-1", "type": "function", "function": f}]);
                        let m = json!({"role": "assistant", "content": null, "tool_calls": call});
                        let v = json!({"choices": [{"message": m, "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 7, "completion_tokens": 3}});
                        ("application/json", v.to_string().into_bytes())
                    }
                    _ => ("application/json", b"\"ok\"".to_vec()),
                };
                let mut out = &s;
                let _ = write!(
                    out,
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    said.len()
                );
                let _ = out.write_all(&said);
            });
        }
    });
    port
}

fn play(src: &str) -> (Outcome, Vec<Value>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let name = format!("leash-back-{}/{n}", std::process::id());
    let dir: PathBuf = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let p = Program::load(&dir.to_string_lossy()).unwrap_or_else(|e| {
        panic!("refused:\n{}\n{src}", e.join("\n"));
    });
    let journal = dir.join("j.jsonl").to_string_lossy().to_string();
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let text = std::fs::read_to_string(&journal).unwrap();
    let all = text.lines().map(|l| serde_json::from_str(l).unwrap());
    (out, all.collect())
}

/// A program with these tools, whose only workflow is this.
fn with(port: u16, tools: &str, body: &str) -> (Outcome, Vec<Value>) {
    play(&format!(
        "use roles {{ owner }}\napi s {{\n  url: \"http://127.0.0.1:{port}\"\n{tools}\n}}\nmain() -> Text {{\n{body}\n}}\n"
    ))
}

fn done(out: &Outcome) -> &str {
    match out {
        Outcome::Done(v) => v.as_str().unwrap_or_else(|| panic!("{v}")),
        _ => panic!("{out:?}"),
    }
}

#[test]
fn a_step_is_given_the_whole_of_a_long_answer_or_fails() {
    let port = service();
    let tools = r#"  tool long() -> Text reads get "/long" "Long."
  tool longer() -> Text reads get "/longer" "Longer.""#;
    let (out, _) = with(port, tools, "call long() -> r: Text\nreturn \"{r.len}\"");
    assert_eq!(done(&out), LONG.to_string());

    // Nothing is cut without a word: the program would take it for the whole.
    let (out, _) = with(port, tools, "call longer() -> r: Text\nreturn \"{r.len}\"");
    assert!(
        matches!(&out, Outcome::Failed(why) if why.contains("more than 10 MB, the most a step is given")),
        "{out:?}"
    );
}

#[test]
fn a_tool_that_gives_a_file_keeps_whatever_comes_as_one() {
    let port = service();
    let tools = r#"  tool zip() -> File reads get "/zip" "A zip."
  tool csv() -> File reads get "/csv" "A table."
  tool place() -> File reads get "/where" "Where the file is."
  tool words() -> Text reads get "/csv" "The table as text.""#;
    let (out, all) = with(port, tools, "call zip() -> r: File\nreturn \"{r}\"");
    assert!(done(&out).ends_with(".zip"), "{out:?}\n{all:?}");
    assert_eq!(std::fs::read(done(&out)).unwrap(), b"PK\x03\x04rest");

    // `text/csv` would be text for a tool that gives one.
    let (out, _) = with(port, tools, "call csv() -> r: File\nreturn \"{r}\"");
    assert_eq!(std::fs::read(done(&out)).unwrap(), b"a,b\n1,2\n");
    let (out, _) = with(port, tools, "call words() -> r: Text\nreturn r");
    assert_eq!(done(&out), "a,b\n1,2\n");

    // An address in place of the file is that address.
    let (out, _) = with(port, tools, "call place() -> r: File\nreturn \"{r}\"");
    assert_eq!(done(&out), "https://files.example/a.csv");
}

#[test]
fn null_is_none_where_there_may_be_none() {
    let port = service();
    let tools = r#"  tool perhaps() -> Text? reads get "/null" "Perhaps.""#;
    let body = "call perhaps() -> r: Text?\nif r == none { return \"none\" }\nreturn \"[{r}]\"";
    let (out, _) = with(port, tools, body);
    assert_eq!(done(&out), "none");
}

#[test]
fn a_model_that_does_not_stream_is_read_at_once() {
    let port = service();
    let (out, all) = play(&format!(
        r#"use roles {{ owner }}
type Said {{ said: Text }}
agent a {{ provider: openai  model: "small"  url: "http://127.0.0.1:{port}/v1" }}
main() -> Text {{
  task t -> r: Said {{ by: a  goal: "Say something"  quiet: 5s  ensure r.said != "" }}
  return r.said
}}
"#
    ));
    assert_eq!(done(&out), "whole", "{all:#?}");
    let turns = all.iter().filter(|e| e["kind"] == "agent.turn").count();
    assert_eq!(turns, 1, "asked once, and heard");
}
