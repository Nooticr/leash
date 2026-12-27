//! What an agent says besides the settings Leash knows: `parameters` its
//! service takes, `metadata` of its own, and `system += ...`, `tools += ...`
//! of a variant. Of a set of tools: how often a call is sent, and metadata.

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

/// What was asked, and at which path.
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// Models of every kind, and a tool server that is busy at every call.
fn service() -> (u16, Asked) {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = on.local_addr().unwrap().port();
    let asked: Asked = Default::default();
    let all = asked.clone();
    std::thread::spawn(move || {
        for s in on.incoming().flatten() {
            let _ = answer(s, &all);
        }
    });
    (port, asked)
}

fn answer(s: TcpStream, asked: &Asked) -> std::io::Result<()> {
    let mut r = BufReader::new(s);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let mut long = 0;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? < 3 {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            long = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; long];
    r.read_exact(&mut body)?;
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    asked.lock().unwrap().push((path.clone(), body.clone()));
    let (status, said) = match path.as_str() {
        "/v1/messages" => (
            200,
            json!({"content": [{"type": "tool_use", "id": "t1", "name": "submit",
                "input": {"t": "Hello."}}],
                "stop_reason": "tool_use", "usage": {"input_tokens": 5, "output_tokens": 5}}),
        ),
        "/chat/completions" | "/v1/chat/completions" => (
            200,
            json!({"choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant",
                "content": null, "tool_calls": [{"id": "t1", "type": "function",
                    "function": {"name": "submit", "arguments": "{\"t\": \"Hello.\"}"}}]}}],
                "usage": {"prompt_tokens": 5, "completion_tokens": 5}}),
        ),
        "/turn" => (
            200,
            json!({"calls": [{"id": "t1", "name": "submit", "args": {"t": "Hello."}}],
                "usage": {"input_tokens": 5, "output_tokens": 5}}),
        ),
        "/mcp" => match body["method"].as_str() {
            Some("initialize") => (
                200,
                json!({"jsonrpc": "2.0", "id": body["id"], "result": {
                    "protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                    "serverInfo": {"name": "x", "version": "1"}}}),
            ),
            Some("tools/call") => (503, json!({"error": "busy"})),
            _ => (202, json!({})),
        },
        _ => (404, json!({})),
    };
    let said = said.to_string();
    write!(
        r.get_mut(),
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
        said.len()
    )
}

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-said-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for (f, text) in files {
        let at = d.join(f);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    d
}

fn run(d: &Path, port: u16, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(["run", ".", "--as", "owner", "--runs", "runs"])
        .args(args)
        .current_dir(d)
        .env("ANTHROPIC_API_KEY", "dummy")
        .env("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}"))
        .env("NO_PROXY", "127.0.0.1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn what_a_service_takes_goes_with_each_request() {
    let (port, asked) = service();
    let src = r#"
use roles { owner }
agent claude {
  provider: anthropic  model: "m"
  parameters: { top_k: 40, "service_tier": "auto", "nested": { "deep": [1, 2.5, true] } }
}
agent other {
  provider: openai  model: "m"  url: "http://127.0.0.1:PORT"
  parameters: { frequency_penalty: 0.5, logit_bias: { "50256": -100 } }
}
agent own { provider: http  model: "m"  url: "http://127.0.0.1:PORT/turn"  parameters: { beams: 4 } }
agent warmer from claude { parameters: { top_k: 80 } }
main() {
  for n in [1] { task a -> t: Text { by: claude  goal: "Say hello."  ensure t.len > 0 } }
  for n in [1] { task b -> t: Text { by: other  goal: "Say hello."  ensure t.len > 0 } }
  for n in [1] { task c -> t: Text { by: own  goal: "Say hello."  ensure t.len > 0 } }
  for n in [1] { task d -> t: Text { by: warmer  goal: "Say hello."  ensure t.len > 0 } }
}
"#
    .replace("PORT", &port.to_string());
    let d = folder("params", &[("main.leash", &src)]);
    let out = run(&d, port, &[]);
    assert!(out.status.success(), "{}", text(&out));
    let asked = asked.lock().unwrap();
    let of = |path: &str, nth: usize| {
        let mut all = asked.iter().filter(|(p, _)| p == path);
        all.nth(nth)
            .unwrap_or_else(|| panic!("{asked:?}"))
            .1
            .clone()
    };
    let first = of("/v1/messages", 0);
    assert_eq!(first["top_k"], 40);
    assert_eq!(first["service_tier"], "auto");
    assert_eq!(first["nested"], json!({"deep": [1, 2.5, true]}));
    let second = of("/chat/completions", 0);
    assert_eq!(second["frequency_penalty"], 0.5);
    assert_eq!(second["logit_bias"], json!({"50256": -100}));
    let third = of("/turn", 0);
    assert_eq!(third["settings"]["beams"], 4, "{third}");
    // A variant says one of them again, and has the others.
    let fourth = of("/v1/messages", 1);
    assert_eq!(fourth["top_k"], 80);
    assert_eq!(fourth["service_tier"], "auto");
}

#[test]
fn a_variant_adds_to_what_its_base_says() {
    let (port, asked) = service();
    let src = r#"
use roles { owner }
tools shop { url: "http://127.0.0.1:9/mcp"  tool price(item: Text) -> Text reads "What one costs."  tool stock(item: Text) -> Text reads "How many." }
agent expert(place: Text = "Lyon") {
  provider: anthropic  model: "m"
  system: "You sell lamps in {place}."
  tools: [price]
  can: ["prices"]
}
agent night from expert {
  system += "At night you are brief."
  tools += [stock, price]
  can += ["stock"]
}
agent plain { provider: anthropic  model: "m" }
agent said from plain { system += "Only this." }
main() {
  task a -> t: Text { by: night("Oslo")  goal: "Say hello."  ensure t.len > 0 }
  if true { task b -> t: Text { by: said  goal: "Say hello."  ensure t.len > 0 } }
}
"#;
    let d = folder("adds", &[("main.leash", src)]);
    let out = run(&d, port, &[]);
    assert!(out.status.success(), "{}", text(&out));
    let asked = asked.lock().unwrap();
    let system = |i: usize| asked[i].1["system"].to_string();
    assert!(
        system(0).contains(r"You sell lamps in Oslo.\n\nAt night you are brief."),
        "{}",
        system(0)
    );
    let tools: Vec<&str> = asked[0].1["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .filter(|n| ["price", "stock"].contains(n))
        .collect();
    assert_eq!(tools, ["price", "stock"]);
    assert!(system(1).contains("Only this."), "{}", system(1));
}

#[test]
fn a_variant_adds_to_a_text_kept_in_a_file() {
    let (port, asked) = service();
    let d = folder(
        "file",
        &[
            ("prompts/expert.md", "You know {what}.\n"),
            (
                "main.leash",
                r#"
use roles { owner }
import "prompts/expert.md" as expertise(what: Text)
agent expert(what: Text = "lamps") { provider: anthropic  model: "m"  system: expertise(what: what) }
agent brief from expert { system += "Answer in one line." }
main() { task a -> t: Text { by: brief  goal: "Say hello."  ensure t.len > 0 } }
"#,
            ),
        ],
    );
    let out = run(&d, port, &[]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    let asked = asked.lock().unwrap();
    let system = asked[0].1["system"].to_string();
    assert!(system.contains("You know lamps."), "{system}");
    assert!(system.contains("Answer in one line."), "{system}");
}

#[test]
fn a_call_is_sent_as_often_as_its_set_says() {
    let (port, asked) = service();
    let set = |tries: &str| {
        format!(
            r#"
use roles {{ owner }}
tools shop {{
  url: "http://127.0.0.1:{port}/mcp"
  {tries}
  metadata: {{ team: "sales", ui: {{ x: 10, y: 20 }} }}
  tool price(item: Text) -> Text reads "What one costs."
}}
main() -> Text {{
  call price(item: "lamp") -> p: Text
  return p
}}
"#
        )
    };
    for (tries, times) in [("tries: 1", 1), ("tries: 2", 2)] {
        asked.lock().unwrap().clear();
        let d = folder(&format!("tries{times}"), &[("main.leash", &set(tries))]);
        let out = run(&d, port, &[]);
        assert!(!out.status.success(), "{}", text(&out));
        let calls = asked.lock().unwrap();
        let calls = calls.iter().filter(|(_, b)| b["method"] == "tools/call");
        assert_eq!(calls.count(), times, "{tries}");
    }
    // What a set says of itself is on the page about the program.
    let d = folder("page", &[("main.leash", &set("tries: 1"))]);
    let out = Command::new(BIN)
        .args(["doc", ".", "--out", "page"])
        .current_dir(&d)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let pages: String = std::fs::read_dir(d.join("page"))
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
        .collect();
    assert!(pages.contains("sales"), "the page says no metadata");
}

#[test]
fn what_is_refused() {
    let agent = |rest: &str| format!("agent a {{ provider: anthropic  model: \"m\"  {rest} }}\n");
    for (rest, why) in [
        (
            "parameters: { temperature: 0.2 }",
            "holds `temperature`, which is a setting of the agent",
        ),
        (
            "parameters: { max_completion_tokens: 9 }",
            "`max_tokens: ...`",
        ),
        (
            "parameters: { messages: [] }",
            "holds `messages`, which the engine writes itself",
        ),
        ("parameters: { thinking: \"x\" }", "`thinking: ...`"),
        ("system += \"More.\"", "from"),
        ("model += \"x\"", "+="),
    ] {
        refused(&agent(rest), why);
    }
    refused(
        "agent far { provider: remote  url: \"https://a.example\"  parameters: { x: 1 } }\n",
        "hands the whole task to another program",
    );
    refused(
        &(agent("system: \"A.\"") + "agent b from a { model += \"x\" }\n"),
        "+=",
    );
    refused(
        "tools s { url: \"https://a.example/mcp\"  tries: 0  tool t() -> Text \"T.\" }\n",
        "from 1 (sent once",
    );
}
