//! `leash tune`: the words a task is asked with, searched against an eval.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// Two models. `sorter` gets a message wrong when it speaks of money, unless
/// the text it is asked with says `money back means refund` or shows an
/// example of one. `coach` writes a text that leaves out the message, then one
/// that says nothing new, then the one that helps.
fn models(asked: Arc<Mutex<Vec<String>>>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut texts = 0;
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let all = body["messages"].to_string();
            let args = if body["model"] == "coach" {
                asked.lock().unwrap().push(all.clone());
                texts += 1;
                let text = match texts {
                    1 => "Say what the message is about.",
                    2 => "What is this one message about? {body}",
                    _ => "One word for what \"this\" is about.\nmoney back means refund, a {brace} is a brace.\n\nThe message: {body}",
                };
                // The third says a value there is not: its braces are asked for
                // anew by the check on the way back.
                let text = match texts {
                    3 => text.to_string(),
                    _ => text.replace("{brace}", "{ brace }"),
                };
                let text = match all.contains("a standing instruction") {
                    true => "You sort messages: money back means refund.".to_string(),
                    false => text,
                };
                json!({"instructions": text, "mistake": "It does not know what money means."})
            } else {
                let message = all.rsplit("The message: ").next().unwrap();
                let money = message.contains("money");
                let taught = all.contains("money back means refund")
                    || all.contains("-> \\\\\\\"refund")
                    || all.contains("-> \\\"refund");
                let kind = match (message.contains("parcel"), money && !taught) {
                    (true, _) => "delivery",
                    (_, true) => "other",
                    _ if money || message.contains("refund me") => "refund",
                    _ => "other",
                };
                json!({ "kind": kind })
            };
            let text = json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c", "type": "function", "function": {"name": "submit", "arguments": args.to_string()}}]}}],
                "usage": {"prompt_tokens": 1000, "completion_tokens": 100}})
            .to_string();
            let _ = write!(
                &stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    url
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-tune-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Thirty-six messages: twelve of each kind, most of the refunds in the words
/// `sorter` does not understand.
fn cases() -> String {
    let mut all = vec![];
    for i in 0..12 {
        let refund = match i {
            0 | 1 => format!("Please refund me order {i}"),
            _ => format!("I want my money back for order {i}"),
        };
        all.push(json!({"body": refund, "kind": "refund"}));
        all.push(json!({"body": format!("Where is my parcel {i}?"), "kind": "delivery"}));
        all.push(json!({"body": format!("Are you open on day {i}?"), "kind": "other"}));
    }
    Value::Array(all).to_string()
}

fn program(url: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent sorter {{ provider: openai  model: "sorter"  url: "{url}"  system: "You sort messages."  max_turns: 1  price {{ input: "1.00"  output: "5.00"  currency: USD }} }}
agent coach {{ provider: openai  model: "coach"  url: "{url}"  price {{ input: "1.00"  output: "5.00"  currency: USD }} }}

workflow sort(body: Text) -> Text {{
  agent: sorter
  task classify -> kind: Text {{
    goal: "What is this message about? One word: refund, delivery or other. The message: {{body}}"
    ensure kind == "refund" || kind == "delivery" || kind == "other" else "one of refund, delivery, other"
    on fail {{ retry 1  notify owner "not sorted" }}
  }}
  return kind
}}

test "sorted" {{
  run sort(body: "hello") as owner
  task classify returns "other"
  expect done
}}

eval "kinds" {{
  cases from "cases.json"
  run sort(body: case.body) as owner
  score "the right kind": result == case.kind
}}
"#
    )
}

fn leash(dir: &Path, args: &[&str]) -> (String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (text, out.status.success())
}

fn report(dir: &Path, args: &[&str]) -> Value {
    let mut all = vec!["tune", "main.leash", "classify", "--format", "json"];
    all.extend(args);
    let (said, ok) = leash(dir, &all);
    assert!(ok, "{said}");
    let from = said.find('{').unwrap();
    let mut read = serde_json::Deserializer::from_str(&said[from..]).into_iter::<Value>();
    read.next().unwrap().unwrap()
}

/// Examples need no other model: they are runs that were right.
#[test]
fn examples_are_taken_from_runs_that_were_right() {
    let dir = scratch("examples");
    let url = models(Default::default());
    std::fs::write(dir.join("main.leash"), program(&url)).unwrap();
    std::fs::write(dir.join("cases.json"), cases()).unwrap();
    let r = report(&dir, &["--plays", "200"]);
    let texts = r["texts"].as_array().unwrap();
    assert_eq!(texts[1]["by"], "3 examples", "{r:#}");
    let text = texts[1]["text"].as_str().unwrap();
    // One of each kind, with what was asked and what was answered.
    for has in [
        "Are you open on day",
        "-> \"other\"",
        "parcel",
        "-> \"delivery\"",
        "\n\nWhat is this message about?",
    ] {
        assert!(text.contains(has), "{has}: {text}");
    }
    assert_eq!(r["asked"], 0);
    // Measured on the fifteen it does not hold the answer of.
    assert_eq!(texts[1]["went"]["right"], 15, "{r:#}");
    assert_eq!(texts[1]["went"]["of"], 15, "{r:#}");
    // Better on every refund held back that `sorter` got wrong, and on nothing else.
    let c = &r["compared"];
    assert_eq!(c["worse"], 0);
    assert_eq!(c["best"]["right"], 18);
    assert_eq!(c["better"], 18 - c["as_it_is"]["right"].as_u64().unwrap());
    // The program is as it was; the change waits for the owner.
    assert_eq!(
        std::fs::read_to_string(dir.join("main.leash")).unwrap(),
        program(&url)
    );
    let id = r["proposal"].as_str().unwrap();
    let (said, ok) = leash(&dir, &["learn", "main.leash", "apply", id]);
    assert!(
        !ok && said.contains("only an approved one is applied"),
        "{said}"
    );
    let (said, ok) = leash(&dir, &["learn", "main.leash", "show", id]);
    assert!(
        ok && said.contains("-    goal: \"What is this message about?"),
        "{said}"
    );
    assert!(
        said.contains("+    goal: \"\"\"") && said.contains("no text was chosen by"),
        "{said}"
    );
    let (said, _) = leash(&dir, &["learn", "main.leash", "list"]);
    assert!(
        said.contains(&format!("{id}  proposed  classify: other words: ")),
        "{said}"
    );
    for verb in ["approve", "apply"] {
        let (said, ok) = leash(&dir, &["learn", "main.leash", verb, id]);
        assert!(ok, "{said}");
    }
    let new = std::fs::read_to_string(dir.join("main.leash")).unwrap();
    assert!(
        new.contains("      Examples of this task, each with the right answer:\n      - "),
        "{new}"
    );
    let (said, ok) = leash(&dir, &["test", "main.leash"]);
    assert!(ok, "{said}");
    // It says so when the words have changed since.
    let (said, ok) = leash(&dir, &["learn", "main.leash", "show", id]);
    assert!(
        !ok && said.contains("no longer those this was measured against"),
        "{said}"
    );
    // With the examples in, every run is right: nothing more to learn.
    let r = report(&dir, &["--plays", "200"]);
    assert!(
        r["none"].as_str().unwrap().contains("nothing to teach"),
        "{r:#}"
    );
    assert_eq!(r["runs"], 18);
}

/// Another agent reads what went wrong and writes other texts; each is held
/// to the values it must keep.
#[test]
fn another_agent_writes_from_what_went_wrong() {
    let dir = scratch("coach");
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let url = models(asked.clone());
    // The eval does not say what the task should have answered, only whether
    // the run was right: no example shows a refund.
    let src = program(&url);
    let src = src.replace("result == case.kind", "case.kind == result.trim");
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let hard = cases().replace("Please refund me", "I want money for");
    std::fs::write(dir.join("cases.json"), hard).unwrap();
    let r = report(
        &dir,
        &["--by", "coach", "--limit", "2.00 USD", "--parallel", "4"],
    );
    let texts = r["texts"].as_array().unwrap();
    let by: Vec<&str> = texts.iter().map(|t| t["by"].as_str().unwrap()).collect();
    assert_eq!(by[..3], ["as it is", "3 examples", "6 examples"], "{r:#}");
    // Let go of as soon as it could do no better.
    assert_eq!(texts[1]["left"], "no better", "{r:#}");
    assert!(texts[1]["went"]["of"].as_u64().unwrap() < 15);
    let told = asked.lock().unwrap().clone();
    assert!(
        told[0].contains("where case.kind is \\\\\\\"refund\\\\\\\"")
            || told[0].contains("case.kind is \\\"refund\\\""),
        "{}",
        told[0]
    );
    assert!(told[0].contains("money"), "{}", told[0]);
    // The first left out `{body}`: it was asked for again, by the check.
    assert!(
        told[1].contains("keeps every value in its braces"),
        "{}",
        told[1]
    );
    // The third named a value there is not: not played, and said so.
    let third = texts.iter().find(|t| {
        t["left"]
            .as_str()
            .unwrap()
            .contains("`{brace}` is no value")
    });
    assert!(third.is_some(), "{r:#}");
    // The one that helps, written as the program writes a text, is proposed.
    let found = &texts[r["best"].as_u64().unwrap() as usize];
    assert_eq!(found["by"], "coach");
    assert_eq!(found["why"], "It does not know what money means.");
    assert_eq!(found["went"]["right"], 18);
    let line = r["line"].as_str().unwrap();
    assert!(
        line.contains("\n      money back means refund, a \\{ brace \\} is a brace.\n"),
        "{line}"
    );
    assert!(
        line.contains("One word for what \"this\" is about."),
        "{line}"
    );
    assert_eq!(r["compared"]["worse"], 0);
    let id = r["proposal"].as_str().unwrap();
    for verb in ["approve", "apply"] {
        let (said, ok) = leash(&dir, &["learn", "main.leash", verb, id]);
        assert!(ok, "{said}");
    }
    // What was measured is what the program now has.
    let (said, ok) = leash(&dir, &["eval", "main.leash"]);
    assert!(ok && said.contains("36/36  100.0%"), "{said}");
    // What it cost: every run and every text asked for.
    let runs = r["runs"].as_u64().unwrap();
    let turns = asked.lock().unwrap().len() as u64;
    let micros = 1500 * (runs + turns);
    assert_eq!(r["cost"]["USD"], format!("0.{micros:06}"));
}

/// It stops within what it may spend, the comparison at the end included.
#[test]
fn it_spends_no_more_than_it_may() {
    let dir = scratch("limit");
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let url = models(asked);
    std::fs::write(dir.join("main.leash"), program(&url)).unwrap();
    let hard = cases().replace("Please refund me", "I want money for");
    std::fs::write(dir.join("cases.json"), hard).unwrap();
    for limit in ["0.12", "0.15", "0.19"] {
        let r = report(&dir, &["--by", "coach", "--limit", &format!("{limit} USD")]);
        let spent = r["cost"]["USD"].as_str().unwrap();
        assert!(spent < limit, "{spent} of {limit}: {r:#}");
    }
    let r = report(&dir, &["--by", "coach", "--plays", "90"]);
    assert!(r["runs"].as_u64().unwrap() <= 90, "{r:#}");
    let refused = |args: &[&str], words: &str| {
        let mut all = vec!["tune", "main.leash"];
        all.extend(args);
        let (said, ok) = leash(&dir, &all);
        assert!(!ok && said.contains(words), "{args:?}: {said}");
    };
    refused(
        &["classify"],
        "say how much it may spend: `--limit \"2.00 USD\"`, or `--plays N` runs",
    );
    refused(&["classify", "--plays", "20"], "`--plays 20` is too few");
    refused(
        &["classify", "--limit", "0.01 USD"],
        "the limit is reached before the 18 run(s)",
    );
    refused(
        &["classify", "--limit", "2.00 EUR"],
        "the limit is in EUR, and an agent's `price` is in USD",
    );
    refused(
        &["clasify", "--plays", "99"],
        "no task and no agent `clasify` in this program (did you mean `classify`?)",
    );
    refused(
        &["classify", "--plays", "99", "--by", "coch"],
        "no agent of that name (did you mean `coach`?)",
    );
    refused(
        &["classify", "--plays", "99", "--eval", "kind"],
        "no eval \"kind\"",
    );
    refused(
        &["sorter", "--plays", "99"],
        "`--by AGENT`: which agent writes other texts",
    );
    refused(
        &["coach", "--plays", "99", "--by", "coach"],
        "agent `coach` writes no `system` of its own",
    );
    let few: Vec<Value> = serde_json::from_str::<Vec<Value>>(&cases()).unwrap()[..6].to_vec();
    std::fs::write(dir.join("cases.json"), json!(few).to_string()).unwrap();
    refused(
        &["classify", "--plays", "99"],
        "has 6 case(s): half are learned from and half held back",
    );
}

/// An agent's standing words are searched the same way, and the policy that
/// keeps personal data from models holds for the agent that writes.
#[test]
fn the_words_of_an_agent_and_the_policy_that_holds() {
    let dir = scratch("system");
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let url = models(asked.clone());
    let src = program(&url).replace(
        "\nworkflow sort",
        "\npolicy { mask emails before model }\n\nworkflow sort",
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let mail = cases().replace("for order", "to ana@shop.example for order");
    std::fs::write(dir.join("cases.json"), mail).unwrap();
    let all = [
        "tune",
        "main.leash",
        "sorter",
        "--by",
        "coach",
        "--plays",
        "200",
    ];
    let (said, ok) = leash(&dir, &all);
    assert!(ok, "{said}");
    assert!(
        said.contains("the `system` of agent `sorter`, on eval \"kinds\""),
        "{said}"
    );
    assert!(said.contains("proposal "), "{said}");
    let told = asked.lock().unwrap().join("\n");
    assert!(told.contains("You sort messages."), "{told}");
    assert!(
        told.contains("money back") && !told.contains("ana@shop.example"),
        "{told}"
    );
}

/// What chance alone would often do is said, and not proposed.
#[test]
fn a_text_that_may_be_better_by_chance_is_not_proposed() {
    let dir = scratch("chance");
    let url = models(Default::default());
    std::fs::write(dir.join("main.leash"), program(&url)).unwrap();
    // Four hard ones are left in both halves: too few to tell.
    let all: Vec<Value> = serde_json::from_str(&cases()).unwrap();
    let mut money = 0;
    let few: Vec<Value> = all
        .into_iter()
        .filter(|c| {
            let hard = c["body"].as_str().unwrap().contains("money");
            money += hard as usize;
            !hard || money <= 4
        })
        .collect();
    std::fs::write(dir.join("cases.json"), json!(few).to_string()).unwrap();
    let r = report(&dir, &["--plays", "200"]);
    assert!(r["best"].as_u64().unwrap() > 0, "{r:#}");
    assert_eq!(r["compared"]["worse"], 0);
    assert_eq!(r["proposal"], Value::Null);
    assert!(
        r["none"]
            .as_str()
            .unwrap()
            .contains("an eval of more cases would tell"),
        "{r:#}"
    );
    assert!(!dir.join("runs").exists());
}
