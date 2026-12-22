//! What a tenant chooses for the program's agents: a model and a depth of
//! thinking among those the program offers, for its runs alone. A run keeps
//! what it began with, and what it spends is counted at the price of the model
//! really asked. A binary of its own: it sets the process's environment.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

/// Each model asked, with the request it got.
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// A Messages server that keeps what it was asked: the model and the effort.
fn model_server() -> (String, Asked) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let seen = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            seen.lock().unwrap().push((
                body["model"].as_str().unwrap_or("").to_string(),
                body["output_config"]["effort"].clone(),
            ));
            // Answers in the shape the task asks for, under the names it asks them by.
            let shape = &body["output_config"]["format"]["schema"]["properties"];
            let answer: serde_json::Map<String, Value> = shape
                .as_object()
                .map(|p| p.keys().map(|k| (k.clone(), json!("done"))).collect())
                .unwrap_or_default();
            let reply =
                json!({"content": [{"type": "text", "text": Value::Object(answer).to_string()}],
                "stop_reason": "end_turn", "usage": {"input_tokens": 1000, "output_tokens": 1000}})
                .to_string();
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (url, asked)
}

const DESK: &str = r#"
use roles { owner }

agent base {
  provider: anthropic  model: "m-large"
  price { input: "2.00" output: "10.00" currency: USD }
  choices { model: ["m-large", "m-small"]  thinking: [low, high] }
}
agent writer from base { system: "You write." }
agent helper from writer { model: "m-small"  price { input: "0.10" output: "0.50" currency: USD } }

workflow main() -> Text {
  agent: writer
  one: Text = task say { goal: "Say a word"  ensure one.words >= 1 else "a word" }
  ask owner -> ok: Approval { label: "Go on?" }
  two: Text = task sort { goal: "Sort {one}"  ensure two.words >= 1 else "a word"  by: helper }
  three: Text = task say_it { goal: "Say {two}"  ensure three.words >= 1 else "a word" }
  return three
}
"#;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-chosen-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn load(name: &str, src: &str) -> Result<Program, String> {
    let d = dir(name);
    std::fs::write(d.join("main.leash"), src).unwrap();
    Program::load(d.to_str().unwrap()).map_err(|e| e.join("\n"))
}

fn choose(folder: &Path, own: Value) {
    let v = leash::choice::read(&json!({ "agents": own })).unwrap();
    leash::choice::keep(folder, &v).unwrap();
}

fn play(p: &Program, journal: &Path) -> Outcome {
    Engine::live(p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

/// The owner lets a run that waits go on.
fn go_on(journal: &Path) {
    let j = journal.to_str().unwrap();
    let text = std::fs::read_to_string(journal).unwrap();
    let id = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|e| e["kind"] == "ask.waiting")
        .and_then(|e| e["data"]["id"].as_str().map(String::from))
        .expect("a question that waits");
    leash::answer(j, &id, "approve", None, "owner").unwrap();
}

#[test]
fn a_tenants_runs_ask_the_model_it_chose_and_keep_it_to_their_end() {
    let (url, asked) = model_server();
    std::env::set_var("ANTHROPIC_API_KEY", "test");
    std::env::set_var("ANTHROPIC_BASE_URL", &url);
    let p = load("desk", DESK).unwrap();
    let runs = dir("runs");
    let folder = |t: &str| {
        let f = runs.join("tenants").join(t);
        std::fs::create_dir_all(&f).unwrap();
        f
    };
    let took = || std::mem::take(&mut *asked.lock().unwrap());
    let (large, small) = ("m-large".to_string(), "m-small".to_string());

    // Acme chose; Bolt did not. Each run begins, and waits.
    let (acme, bolt) = (folder("acme"), folder("bolt"));
    choose(
        &acme,
        json!({"writer": {"model": "m-small", "thinking": "low"}}),
    );
    let (a, b) = (acme.join("r1.jsonl"), bolt.join("r1.jsonl"));
    assert!(!matches!(play(&p, &a), Outcome::Done(_)));
    assert_eq!(took(), [(small.clone(), json!("low"))]);
    assert!(!matches!(play(&p, &b), Outcome::Done(_)));
    assert_eq!(took(), [(large.clone(), Value::Null)]);

    // Acme changes its mind while its run waits: that run ends as it began,
    // and the helper, which nobody chose for, keeps its own.
    choose(&acme, json!({"writer": {"thinking": "high"}}));
    go_on(&a);
    go_on(&b);
    assert!(matches!(play(&p, &a), Outcome::Done(_)));
    assert_eq!(
        took(),
        [(small.clone(), Value::Null), (small.clone(), json!("low"))]
    );
    assert!(matches!(play(&p, &b), Outcome::Done(_)));
    assert_eq!(took(), [(small, Value::Null), (large.clone(), Value::Null)]);

    // What each spent, at the price of the model it asked: 1,000 tokens each
    // way are 0.0006 small and 0.012 large.
    let spent = |j: &Path| -> i64 {
        std::fs::read_to_string(j)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["kind"] == "agent.turn")
            .map(|e| {
                let micros = e.to_string();
                let at = micros.find("\"micros\":").expect("a priced turn") + 9;
                micros[at..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse::<i64>()
                    .unwrap()
            })
            .sum()
    };
    assert_eq!(spent(&a), 3 * 600);
    assert_eq!(spent(&b), 2 * 12_000 + 600);
    // Said on the first line, for whoever reads the run later.
    let first = |j: &Path| -> Value {
        let text = std::fs::read_to_string(j).unwrap();
        serde_json::from_str::<Value>(text.lines().next().unwrap()).unwrap()["data"].clone()
    };
    assert_eq!(
        first(&a)["agents"],
        json!({"writer": {"model": "m-small", "thinking": "low"}})
    );
    assert!(first(&b).get("agents").is_none());
    // The next one is played as Acme says now.
    assert!(!matches!(
        play(&p, &acme.join("r2.jsonl")),
        Outcome::Done(_)
    ));
    assert_eq!(took(), [(large.clone(), json!("high"))]);

    // What the program does not offer is not used: another model, a level it
    // does not list, an agent it does not have.
    let carl = folder("carl");
    choose(
        &carl,
        json!({"writer": {"model": "m-huge", "thinking": "max"}, "nobody": {"model": "m-small"}}),
    );
    assert!(!matches!(
        play(&p, &carl.join("r1.jsonl")),
        Outcome::Done(_)
    ));
    assert_eq!(took(), [(large, Value::Null)]);
    let shown = leash::choice::shown(&p.file, &carl);
    let mut refused: Vec<&str> = shown["not_offered"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    refused.sort_unstable();
    assert_eq!(refused, ["nobody.model", "writer.model", "writer.thinking"]);
}

#[test]
fn a_tenant_chooses_words_of_the_programs_lists_and_nothing_else() {
    for (own, why) in [
        (json!({"writer": {"url": "http://evil"}}), "not its `url`"),
        (
            json!({"writer": {"provider": "openai"}}),
            "not its `provider`",
        ),
        (json!({"writer": {"key": "X"}}), "not its `key`"),
        (json!({"writer": {"model": {"a": 1}}}), "is a text"),
        (json!({"writer": "m-small"}), "is an object"),
    ] {
        let e = leash::choice::read(&json!({ "agents": own })).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    let refused = |name: &str, from: &str, to: &str| {
        load(name, &DESK.replace(from, to))
            .err()
            .unwrap_or_else(|| panic!("`{to}` was accepted"))
    };
    let e = refused("unpriced", "\"m-small\"]", "\"m-other\"]");
    assert!(e.contains("`m-other`") && e.contains("price"), "{e}");
    let e = refused("level", "[low, high]", "[low, loud]");
    assert!(e.contains("`loud`"), "{e}");
    let e = refused("word", "thinking: [low", "url: [low");
    assert!(e.contains("not `url`"), "{e}");
    let e = refused(
        "local",
        "provider: anthropic",
        "provider: http  url: \"http://x.invalid\"",
    );
    assert!(e.contains("no provider's model"), "{e}");
}
