//! `trial name { agent: a  tries: b 20%  by: customer }`: a share of the real
//! runs have another agent in the place of one, on record, and what each gave
//! is compared.

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A model that hands in `<its own name> says so`. `plain` hands in nothing
/// but `no` the first time it is asked by a customer whose number is odd.
fn model() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut asked: std::collections::HashMap<String, usize> = Default::default();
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
            let name = body["model"].as_str().unwrap();
            let all = body["messages"].to_string();
            let odd = ["1", "3", "5", "7", "9"]
                .iter()
                .any(|d| all.contains(&format!("{d} is written to")));
            let who = all
                .split(" is written to")
                .next()
                .unwrap()
                .rsplit(|c: char| !c.is_alphanumeric());
            let n = asked.entry(who.take(1).collect()).or_default();
            *n += (name == "plain") as usize;
            let first = *n % 2 == 1;
            let said = match name == "plain" && odd && first {
                true => "no".to_string(),
                false => format!("{name} says so"),
            };
            // Handed in under the name the task gives its result.
            let tools = body["tools"].as_array().unwrap();
            let submit = tools
                .iter()
                .find(|t| t["function"]["name"] == "submit")
                .unwrap();
            let named = submit["function"]["parameters"]["properties"]
                .as_object()
                .unwrap();
            let args = json!({ named.keys().next().unwrap().as_str(): said }).to_string();
            let text = json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c", "type": "function", "function": {"name": "submit", "arguments": args}}]}}],
                "usage": {"prompt_tokens": 100, "completion_tokens": 10}})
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
    let dir = std::env::temp_dir().join(format!("leash-trial-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    dir
}

const TRIAL: &str = "trial short_letters {
  agent: writer
  tries: shorter 50%
  by:    customer.id
}
";

fn source(url: &str, trial: &str) -> String {
    format!(
        r#"use roles {{ owner }}
type Customer {{ id: Text, tier: Text? }}
agent writer {{ provider: openai  model: "plain"  url: "{url}"  system: "You write letters."  max_turns: 1 }}
agent shorter from writer {{ model: "brief"  system: "You write letters of one line." }}
{trial}
workflow main(customer: Customer) -> Text {{
  agent: writer
  task letter -> text: Text {{
    goal: "{{customer.id}} is written to."
    ensure text.words >= 3 else "a sentence, not a word"
    on fail {{ retry 1  notify owner "no letter" }}
  }}
  return text
}}
test "a letter" {{
  run main(customer: Customer {{ id: "c1" }}) as owner
  task letter returns "A letter for you."
  expect done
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

/// Plays the program for this customer; gives which model wrote the letter.
fn run(dir: &Path, n: &str, id: &str, more: &[&str]) -> (String, Vec<Value>) {
    let journal = format!("runs/{n}.jsonl");
    let inputs = json!({"customer": {"id": id}}).to_string();
    let mut args = vec!["run", "main.leash", "--input", &inputs, "--as", "owner"];
    args.extend(["--journal", &journal]);
    args.extend(more);
    let (said, ok) = leash(dir, &args);
    assert!(ok, "{said}");
    let events: Vec<Value> = std::fs::read_to_string(dir.join(&journal))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let out = events.last().unwrap()["data"]["output"]
        .as_str()
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_string();
    (out, events)
}

fn failures(p: &Program) -> Vec<String> {
    p.test().into_iter().flat_map(|t| t.failures).collect()
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted: {src}"),
        Err(e) => e.join("\n"),
    }
}

#[test]
fn one_customer_always_has_the_same_agent_and_the_run_says_which() {
    let dir = scratch("same");
    let src = source(&model(), TRIAL);
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let mut had = std::collections::BTreeMap::new();
    for i in 0..24 {
        let (wrote, events) = run(&dir, &format!("a{i}"), &format!("c{i}"), &[]);
        let took = &events[0]["data"]["trials"]["short_letters"];
        let agent = took["agent"].as_str().unwrap().to_string();
        assert_eq!(wrote, if agent == "shorter" { "brief" } else { "plain" });
        // What tells the customers apart is not written there as it is.
        assert!(!took.to_string().contains(&format!("\"c{i}\"")), "{took}");
        // Whichever does its work, the task is the writer's.
        let began = events.iter().find(|e| e["kind"] == "task.started").unwrap();
        assert_eq!(began["data"]["agent"], "writer");
        had.insert(i, wrote);
    }
    let of = |m: &str| had.values().filter(|w| *w == m).count();
    assert!(of("plain") > 4 && of("brief") > 4, "{had:?}");
    for i in 0..6 {
        let (wrote, _) = run(&dir, &format!("b{i}"), &format!("c{i}"), &[]);
        assert_eq!(wrote, had[&i]);
    }

    // What each gave.
    let (said, ok) = leash(&dir, &["trial", "main.leash", "--format", "json"]);
    assert!(ok, "{said}");
    let r: Value = serde_json::from_str(&said).unwrap();
    let arms = r["trials"][0]["arms"].as_array().unwrap();
    assert_eq!(arms[0]["agent"], "writer");
    assert_eq!(arms[0]["subjects"], of("plain"));
    assert_eq!(arms[1]["subjects"], of("brief"));
    let runs = |a: &Value| a["runs"].as_u64().unwrap();
    assert_eq!(runs(&arms[0]) + runs(&arms[1]), 30);
    let first = |a: &Value| a["shares"]["right at the first try"].clone();
    assert_eq!(first(&arms[1])["percent"], 100.0);
    // `plain` had to write twice to each customer of an odd number.
    let odd = |i: &usize| i % 2 == 1 && had[i] == "plain";
    let twice = (0..24).filter(odd).count() + (0..6).filter(odd).count();
    let held = first(&arms[0])["held"].as_u64().unwrap();
    assert_eq!(held, runs(&arms[0]) - twice as u64);
    let (said, _) = leash(&dir, &["trial", "main.leash"]);
    assert!(
        said.contains("one `customer.id`, always the same agent"),
        "{said}"
    );
    assert!(said.contains("shorter against writer"), "{said}");

    // A run started by hand has the agent it is told, and is not counted.
    let odd_one = (0..24).find(|i| had[i] == "plain").unwrap();
    let id = format!("c{odd_one}");
    let (wrote, _) = run(&dir, "hand", &id, &["--trial", "short_letters=shorter"]);
    assert_eq!(wrote, "brief");
    let (said, _) = leash(&dir, &["status", "runs/hand.jsonl"]);
    assert!(said.contains("\ntrial short_letters: shorter\n"), "{said}");
    let (said, _) = leash(&dir, &["status", "runs/hand.jsonl", "--format", "json"]);
    let s: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(s["trials"], json!({"short_letters": "shorter"}));
    let (again, _) = leash(&dir, &["trial", "main.leash", "--format", "json"]);
    assert_eq!(serde_json::from_str::<Value>(&again).unwrap(), r);
    let (said, ok) = leash(
        &dir,
        &[
            "run",
            "main.leash",
            "--as",
            "owner",
            "--trial",
            "short_letters=other",
        ],
    );
    assert!(
        !ok && said.contains("takes `writer` or `shorter`, not `other`"),
        "{said}"
    );

    // Its journal, as a test, has the same agent.
    let (said, ok) = leash(&dir, &["test", "main.leash", "--from", "runs/hand.jsonl"]);
    assert!(
        ok && said.contains("trial short_letters takes shorter"),
        "{said}"
    );

    // Other words for one of them: what came before is another trial.
    std::fs::write(
        dir.join("main.leash"),
        src.replace("of one line", "in one line"),
    )
    .unwrap();
    let (said, _) = leash(&dir, &["trial", "main.leash"]);
    assert!(
        said.contains("30 run(s) from before these agents were written as they are"),
        "{said}"
    );
    let (said, ok) = leash(&dir, &["trial", "main.leash", "letters"]);
    assert!(
        !ok && said.contains("this program has short_letters"),
        "{said}"
    );
}

#[test]
fn a_run_goes_on_with_the_agent_it_began_with() {
    let dir = scratch("resumed");
    let src = source(&model(), TRIAL).replace(
        "  return text",
        "  ask owner -> ok: Approval { label: \"Send it?\"  show: text }\n  task letter_two -> more: Text {\n    goal: \"{customer.id} is written to.\"\n    ensure more.words >= 3 else \"a sentence, not a word\"\n    on fail { notify owner \"none\" }\n  }\n  return more",
    );
    let src = src.replace(
        "  expect done",
        "  answer ok with approve\n  task letter_two returns \"Another one for you.\"\n  expect done",
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let inputs = json!({"customer": {"id": "c2"}}).to_string();
    let args = [
        "run",
        "main.leash",
        "--input",
        &inputs,
        "--as",
        "owner",
        "--journal",
        "runs/w.jsonl",
        "--trial",
        "short_letters=shorter",
    ];
    leash(&dir, &args);
    // Resumed by an answer, which says nothing of trials.
    let (said, ok) = leash(
        &dir,
        &["answer", "runs/w.jsonl", "1.2", "approve", "--as", "owner"],
    );
    assert!(ok, "{said}");
    let (said, ok) = leash(
        &dir,
        &[
            "run",
            "main.leash",
            "--as",
            "owner",
            "--journal",
            "runs/w.jsonl",
        ],
    );
    assert!(ok, "{said}");
    let journal = std::fs::read_to_string(dir.join("runs/w.jsonl")).unwrap();
    let models: Vec<Value> = journal
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["kind"] == "task.started")
        .map(|e| e["data"]["model"].clone())
        .collect();
    assert_eq!(models, ["brief", "brief"], "{said}\n{journal}");
}

#[test]
fn a_test_plays_the_agent_of_the_program_unless_it_says_another() {
    let url = "http://127.0.0.1:1/v1";
    let with = source(url, TRIAL).replace(
        "  expect done",
        "  trial short_letters takes shorter\n  expect done",
    );
    let p = Program::parse(&with).unwrap();
    assert_eq!(failures(&p), [""; 0]);
    let e = refused(&with.replace("takes shorter", "takes brief"));
    assert!(
        e.contains("trial `short_letters` takes `writer` or `shorter`, not `brief`"),
        "{e}"
    );
    let e = refused(&with.replace("trial short_letters takes", "trial short_leters takes"));
    assert!(
        e.contains("there is no trial `short_leters` (did you mean `short_letters`?)"),
        "{e}"
    );
}

#[test]
fn what_cannot_be_compared_is_refused() {
    let url = "http://127.0.0.1:1/v1";
    let of = |trial: &str| refused(&source(url, trial));
    let has = |trial: &str, words: &str| {
        let e = of(trial);
        assert!(e.contains(words), "{trial}\n{e}");
    };
    has("trial t { agent: writer }", "says no `tries`");
    has("trial t { tries: shorter 10% }", "says no `agent`");
    has(
        "trial t { agent: writer  tries: shorter }",
        "`tries: shorter 20%`",
    );
    has(
        "trial t { agent: writer  tries: shorter 100% }",
        "under 100%",
    );
    has(
        "trial t { agent: writer  tries: shortr 10% }",
        "no agent `shortr` (did you mean `shorter`?)",
    );
    has(
        "trial t { agent: writer  tries: writer 10% }",
        "in its own place",
    );
    has(
        "trial t { agent: writer  tries: shorter 60%, shorter 10% }",
        "tries `shorter` twice",
    );
    has(
        "trial t { agent: writer  tries: shorter 10%  by: client }",
        "no workflow that can be started has an input of that name",
    );
    has(
        "trial t { agent: writer  tries: shorter 10%  by: customer.idd }",
        "`Customer` has none (did you mean `id`?)",
    );
    has(
        "trial t { agent: writer  tries: shorter 10%  by: 1 + 2 }",
        "names an input of the runs",
    );
    has(
        "trial t { agent: writer  tries: shorter 10% }\ntrial u { agent: writer  tries: shorter 10% }",
        "is in the trial `t` too",
    );
    has(
        "agent third from writer { model: \"x\" }\ntrial t { agent: writer  tries: shorter 60%, third 40% }",
        "leaves `writer` no run to be compared with",
    );
    has(
        "agent toned(tone: Text = \"warm\") { provider: openai  model: \"x\"  system: \"{tone}\" }\ntrial t { agent: writer  tries: toned 10% }",
        "is given other inputs than `writer`",
    );
    has(
        "agent strict from writer { ensure out.words <= 9 else \"short\" }\ntrial t { agent: writer  tries: strict 10% }",
        "holds its tasks to other rules than `writer`",
    );
}

/// The program is checked with each variant in the place of its agent: what
/// one could not do is said before a customer meets it.
#[test]
fn a_variant_that_could_not_do_the_work_is_refused() {
    let url = "http://127.0.0.1:1/v1";
    let src = source(
        url,
        "agent mute from writer { model: \"m\"  tools: none }\ntrial t { agent: writer  tries: mute 10% }",
    )
    .replace(
        "    goal: \"{customer.id} is written to.\"",
        "    goal: \"{customer.id} is written to.\"\n    tools: [look]",
    )
    .replace(
        "type Customer",
        "api shop { url: \"http://127.0.0.1:1\"  tool look(id: Text) -> Text get \"/{id}\" \"Looks.\" }\ntype Customer",
    );
    let e = refused(&src);
    assert!(
        e.contains("trial `t`, with `mute` in the place of `writer`: "),
        "{e}"
    );
    // The same program is right without the trial.
    let without = src.replace("trial t { agent: writer  tries: mute 10% }", "");
    assert!(Program::parse(&without).is_ok());
}

/// A policy for the agent holds for whoever does its work.
#[test]
fn a_policy_for_the_agent_holds_for_its_variant() {
    let url = "http://127.0.0.1:1/v1";
    let src = source(url, TRIAL)
        .replace(
            "type Customer",
            "api shop { url: \"http://127.0.0.1:1\"  tool send(id: Text) -> Text post \"/{id}\" \"Sends.\" }\npolicy for writer { approve tool_call shop.send by owner }\ntype Customer",
        )
        .replace("max_turns: 1", "max_turns: 4")
        .replace(
            "    goal: \"{customer.id} is written to.\"",
            "    goal: \"{customer.id} is written to.\"\n    tools: [send]",
        )
        .replace(
            "  task letter returns \"A letter for you.\"\n  expect done",
            "  trial short_letters takes shorter\n  tool send returns \"sent\"\n  task letter calls send(id: \"c1\") returns \"A letter for you.\"\n  expect waiting",
        );
    let p = Program::parse(&src).unwrap();
    assert_eq!(failures(&p), [""; 0]);
    // Without the policy, the same run waits for nobody.
    let without = src.replace(
        "policy for writer { approve tool_call shop.send by owner }",
        "",
    );
    let p = Program::parse(&without).unwrap();
    assert!(!failures(&p).is_empty());
    // One for the variant would hold for nothing it does here.
    let e = refused(&src.replace("policy for writer", "policy for shorter"));
    assert!(
        e.contains("`policy for shorter` holds for nothing it does in the place of `writer`"),
        "{e}"
    );
}

#[test]
fn a_tenant_that_chose_a_model_is_in_no_trial() {
    let url = "http://127.0.0.1:1/v1";
    let p = Program::parse(&source(url, TRIAL)).unwrap();
    let draw = |kept: Value| {
        leash::trial::settled(&p.file, &leash::trial::Take::Drawn, "run", &kept, |_| {
            Some(json!("c1"))
        })
    };
    assert_eq!(draw(Value::Null).len(), 1);
    assert_eq!(draw(json!({"writer": {"model": "own"}})).len(), 0);
}

/// An editor that renames an agent renames it in its trial, and in a test.
#[test]
fn a_rename_reaches_the_trial() {
    let dir = scratch("rename");
    let src = source("http://127.0.0.1:1/v1", TRIAL).replace(
        "  expect done",
        "  trial short_letters takes shorter\n  expect done",
    );
    let path = dir.join("main.leash");
    std::fs::write(&path, &src).unwrap();
    let at = |word: &str| {
        let line = src.lines().position(|l| l.contains(word)).unwrap();
        (line, src.lines().nth(line).unwrap().find(word).unwrap())
    };
    for (word, skip, new, count) in [
        ("agent shorter", 6, "brief", 3),
        ("agent writer", 6, "scribe", 4),
    ] {
        let (line, col) = at(word);
        let edits = leash::names::rename(&path, line, col + skip, new).unwrap();
        assert_eq!(edits.len(), count, "{new}: {edits:?}");
    }
}
