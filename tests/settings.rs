//! What a program takes from the machine it runs on: `env("NAME")`, and a
//! model named by a variable.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn play(p: &Program, w: &str, at: &str) -> Outcome {
    Engine::live(p)
        .without_sleeping()
        .journal(at)
        .run(Some(w), &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join(format!("{name}.jsonl"));
    let _ = std::fs::remove_file(&at);
    at.to_string_lossy().to_string()
}

const KEPT: &str = r#"
use roles { owner }
workflow kept_at() -> Text {
  let bucket = env("SETTINGS_BUCKET", "claims")
  let region = env("SETTINGS_REGION")
  return "{region}/{bucket}"
}
workflow other() -> Text {
  let zone = env("SETTINGS_ZONE")
  return zone
}
"#;

#[test]
fn a_setting_is_read_once_and_kept_on_the_record() {
    let p = program(KEPT);
    let needed = |w: &str| {
        let unset = p.unset_for(w).into_iter();
        unset.map(|(v, _)| v).collect::<Vec<_>>()
    };
    // A run is asked for what its own workflow reads, a server for all.
    assert_eq!(needed("kept_at"), ["SETTINGS_REGION"]);
    assert_eq!(needed("other"), ["SETTINGS_ZONE"]);
    let all = p.missing_keys().unwrap();
    assert!(all.contains("SETTINGS_REGION") && all.contains("SETTINGS_ZONE"));
    match play(&p, "kept_at", &journal("unset")) {
        Outcome::Failed(why) => assert!(why.contains("SETTINGS_REGION"), "{why}"),
        other => panic!("{other:?}"),
    }
    std::env::set_var("SETTINGS_REGION", "eu");
    assert_eq!(needed("kept_at"), Vec::<String>::new());
    let at = journal("kept");
    let done = |out: Outcome| match out {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    };
    assert_eq!(done(play(&p, "kept_at", &at)), json!("eu/claims"));
    // Taken up where the variable says something else: what it had stands.
    let whole = std::fs::read_to_string(&at).unwrap();
    let kept: Vec<&str> = whole
        .lines()
        .take_while(|l| !l.contains("workflow.done"))
        .collect();
    std::fs::write(&at, kept.join("\n") + "\n").unwrap();
    std::env::set_var("SETTINGS_REGION", "us");
    assert_eq!(done(play(&p, "kept_at", &at)), json!("eu/claims"));
    assert_eq!(
        done(play(&p, "kept_at", &journal("new"))),
        json!("us/claims")
    );
}

#[test]
fn a_test_reads_nothing_of_the_machine() {
    std::env::set_var("SETTINGS_PLACE", "here");
    let p = program(
        r#"
use roles { owner }
workflow place() -> List<Text> {
  let a = env("SETTINGS_PLACE")
  let b = env("SETTINGS_PLACE", "nowhere")
  return [a, b]
}
test "unsaid" { run place() as owner  expect result == ["SETTINGS_PLACE", "nowhere"] }
test "said" { run place() as owner  given a = "x"  given b = "y"  expect result == ["x", "y"] }
"#,
    );
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

#[test]
fn a_key_is_not_a_setting() {
    let with = |step: &str| format!("main() -> Text {{\n  {step}\n  return a\n}}\n");
    for (step, why) in [
        (r#"let a = env("SHOP_KEY")"#, "`key: SHOP_KEY` in an `api`"),
        (
            r#"let a = env("GITHUB_TOKEN", "x")"#,
            "where a key must not be",
        ),
        (r#"let a = env("shop")"#, "written in capitals"),
        (r#"let a = env("SHOP").upper"#, "is a step of its own"),
        (r#"let a = env()"#, "is a step of its own"),
        (
            r#"let a = env("SHOP", 3)"#,
            "what stands for a variable that is not set",
        ),
    ] {
        refused(&with(step), why);
    }
    // A program that has an `env` of its own keeps it.
    program("fn env(x: Text) -> Text { x }\nmain() -> Text { let a = env(\"shop\")  return a }");
}

/// A model that answers with the name it was asked under.
fn models() -> u16 {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; length];
            let _ = r.read_exact(&mut body);
            let asked: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let model = asked["model"].as_str().unwrap_or("?");
            let name = match asked.to_string().contains("\"other\"") {
                true => "other",
                false => "reply",
            };
            let call = json!({"id": "a", "type": "function", "function": {
                "name": "submit", "arguments": json!({name: model}).to_string()}});
            let said = json!({"choices": [{"message": {"role": "assistant", "tool_calls": [call]},
                "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
            .to_string();
            let _ = (&s).write_all(
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
                    said.len()
                )
                .as_bytes(),
            );
        }
    });
    port
}

#[test]
fn a_model_is_named_by_a_variable() {
    let port = models();
    let src = format!(
        r#"
use roles {{ owner }}
agent base {{ provider: openai  model: SETTINGS_MODEL  url: "http://127.0.0.1:{port}/v1" }}
agent second from base {{ max_turns: 3 }}
main() -> Text {{
  task ask -> reply: Text {{ by: base  goal: "Who are you?"  ensure !reply.is_blank }}
  task again -> other: Text {{ by: second  goal: "Who are you?"  ensure !other.is_blank }}
  return "{{reply}} {{other}}"
}}
"#
    );
    let mut p = program(&src);
    let missing = p.missing_keys().unwrap();
    assert!(
        missing.contains("agent base (its model) needs the variable SETTINGS_MODEL"),
        "{missing}"
    );
    std::env::set_var("SETTINGS_MODEL", "small-1");
    assert_eq!(p.missing_keys(), None);
    let at = journal("model");
    match play(&p, "main", &at) {
        Outcome::Done(v) => assert_eq!(v, json!("small-1 small-1")),
        other => panic!("{other:?}"),
    }
    assert!(std::fs::read_to_string(&at)
        .unwrap()
        .contains("\"model\":\"small-1\""));
    // The command line has the last word.
    leash::on_model::put_on(&mut p, "large-2").unwrap();
    match play(&p, "main", &journal("model-2")) {
        Outcome::Done(v) => assert_eq!(v, json!("large-2 large-2")),
        other => panic!("{other:?}"),
    }
    refused(
        "agent a { provider: local  model: SETTINGS_MODEL }\nmain() -> Text { agent: a  task t -> r: Text { goal: \"x\" ensure !r.is_blank } return r }",
        "is named in the program",
    );
}

/// Nobody is asked for a key that nothing they play makes use of.
#[test]
fn only_the_keys_of_what_is_played_are_asked_for() {
    let p = program(
        r#"use roles { owner }
agent writer { provider: openai  model: "m"  key: UNPLAYED_WRITER }
agent nobody { provider: openai  model: "m"  key: UNPLAYED_NOBODY }
api shop { url: "http://127.0.0.1:9"  key: UNPLAYED_SHOP  tool look(q: Text) -> Text reads get "/x" "Looks." }
api bank { url: "http://127.0.0.1:9"  key: UNPLAYED_BANK  tool pay(q: Text) -> Text once post "/x" "Pays." }
workflow plain(name: Text) -> Text { return "Hi {name}" }
workflow asks(name: Text) -> Text {
  agent: writer
  on fail { notify owner "x" then abort }
  task t -> said: Text { goal: "say {name}"  tools: [look]  ensure said.words > 1 }
  return said
}
workflow begins(name: Text) -> Text {
  run asks(name: name) -> r
  return r
}
"#,
    );
    assert_eq!(p.missing_keys_of("plain"), None);
    let said = [p.missing_keys(), p.missing_keys_of("begins")];
    for said in said.map(Option::unwrap) {
        assert!(said.contains("UNPLAYED_WRITER") && said.contains("UNPLAYED_SHOP"));
        assert!(!said.contains("UNPLAYED_NOBODY") && !said.contains("UNPLAYED_BANK"));
    }
}
