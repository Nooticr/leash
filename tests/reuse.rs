//! `reuse: 30d` in a task: a result is given again, to any run, when the
//! task, its agent and all it reads are the same, and only then.

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// A model that answers each request with its number: `answer 1`, `answer 2`.
fn model() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().flatten().enumerate() {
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
            let args = json!({"kind": format!("answer {}", i + 1)}).to_string();
            let text = json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c", "type": "function", "function": {"name": "submit", "arguments": args}}]}}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
            .to_string();
            sink.lock().unwrap().push(body);
            let _ = write!(
                &stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (url, seen)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-reuse-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn source(url: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent sorter {{ provider: openai  model: "m"  url: "{url}" }}
workflow main(note: Text, most: Int = 40) -> Text {{
  agent: sorter
  task sort -> kind: Text {{
    goal: "Name the kind of this note: {{note}}"
    reuse: 30d
    ensure kind.len <= most else "short"
    on fail {{ notify owner "sort failed" }}
  }}
  return kind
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

/// Plays the program on this note, and gives the events of the run.
fn run(dir: &Path, n: &str, inputs: Value) -> Vec<Value> {
    let journal = format!("runs/{n}.jsonl");
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    let (said, ok) = leash(
        dir,
        &[
            "run",
            "main.leash",
            "--input",
            &inputs.to_string(),
            "--as",
            "owner",
            "--journal",
            &journal,
        ],
    );
    assert!(ok, "{said}");
    std::fs::read_to_string(dir.join(&journal))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn result(events: &[Value]) -> &str {
    events
        .iter()
        .find(|e| e["kind"] == "task.done")
        .and_then(|e| e["data"]["output"].as_str())
        .unwrap()
}

fn reused(events: &[Value]) -> Option<&Value> {
    events.iter().find(|e| e["kind"] == "task.reused")
}

#[test]
fn another_run_with_the_same_words_does_not_ask_the_model() {
    let (url, asked) = model();
    let dir = scratch("same");
    let write = |src: &str| std::fs::write(dir.join("main.leash"), src).unwrap();
    write(&source(&url));

    let one = run(&dir, "one", json!({"note": "a late parcel"}));
    assert_eq!(result(&one), "answer 1");
    assert!(reused(&one).is_none());

    let two = run(&dir, "two", json!({"note": "a late parcel"}));
    assert_eq!(result(&two), "answer 1");
    let was = &reused(&two).expect("reused")["data"];
    assert_eq!(was["agent"], "sorter");
    assert_eq!(was["turns"], 1);
    assert!(!two.iter().any(|e| e["kind"] == "agent.turn"));
    // The check the engine computes was looked at again.
    assert!(two.iter().any(|e| e["kind"] == "ensure.passed"));
    assert_eq!(asked.lock().unwrap().len(), 1);
    let (said, _) = leash(&dir, &["status", "runs/two.jsonl"]);
    assert!(said.contains("used again)"), "{said}");
    // As a test, where no run came before, the agent says it.
    let (said, ok) = leash(&dir, &["test", "main.leash", "--from", "runs/two.jsonl"]);
    assert!(
        ok && said.contains("task sort returns \"answer 1\""),
        "{said}"
    );

    // Another note, another value a check reads, another word in the task or
    // another model: each is asked.
    assert_eq!(
        result(&run(&dir, "a", json!({"note": "a broken cup"}))),
        "answer 2"
    );
    assert_eq!(
        result(&run(
            &dir,
            "b",
            json!({"note": "a late parcel", "most": 30})
        )),
        "answer 3"
    );
    write(&source(&url).replace("Name the kind", "Say the kind"));
    assert_eq!(
        result(&run(&dir, "c", json!({"note": "a late parcel"}))),
        "answer 4"
    );
    write(&source(&url).replace("\"m\"", "\"m2\""));
    assert_eq!(
        result(&run(&dir, "d", json!({"note": "a late parcel"}))),
        "answer 5"
    );
    // What stands around the task changes nothing.
    write(&format!("// a word\n\n{}", source(&url)));
    assert_eq!(
        result(&run(&dir, "e", json!({"note": "a late parcel"}))),
        "answer 1"
    );

    // Seen, and cleared.
    let (said, ok) = leash(&dir, &["reuse", "main.leash", "sort"]);
    assert!(ok && said.matches("answer ").count() == 5, "{said}");
    let (said, ok) = leash(&dir, &["reuse", "main.leash", "clear", "sort"]);
    assert!(ok && said.contains("cleared 5 result(s)"), "{said}");
    let (said, ok) = leash(&dir, &["reuse", "main.leash", "sorr"]);
    assert!(!ok && said.contains("did you mean `sort`"), "{said}");
    assert_eq!(
        result(&run(&dir, "f", json!({"note": "a late parcel"}))),
        "answer 6"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_result_whose_time_has_passed_is_asked_for_again() {
    let (url, asked) = model();
    let dir = scratch("old");
    std::fs::write(
        dir.join("main.leash"),
        source(&url).replace("reuse: 30d", "reuse: 2s"),
    )
    .unwrap();
    run(&dir, "one", json!({"note": "x"}));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let two = run(&dir, "two", json!({"note": "x"}));
    assert_eq!(result(&two), "answer 2");
    assert_eq!(asked.lock().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_last_results_are_kept_as_many_as_the_task_says() {
    let (url, asked) = model();
    let dir = scratch("few");
    let few = source(&url).replace("reuse: 30d", "reuse: 30d at most 2");
    std::fs::write(dir.join("main.leash"), few).unwrap();
    for (i, note) in ["a", "b", "c", "b", "a"].iter().enumerate() {
        run(&dir, &format!("r{i}"), json!({"note": note}));
    }
    // `a` was let go of when `c` came; `b` was there still.
    assert_eq!(asked.lock().unwrap().len(), 4);
    let _ = std::fs::remove_dir_all(dir);
    for (n, ok) in [("0", false), ("1", true), ("10000", true), ("10001", false)] {
        let said = source(&url).replace("reuse: 30d", &format!("reuse: 30d at most {n}"));
        match Program::parse(&said) {
            Ok(_) => assert!(ok, "{n}"),
            Err(e) => assert!(!ok && e.join("\n").contains("from 1 to 10000"), "{e:?}"),
        }
    }
}

const LOOP: &str = r#"
use roles { owner }
agent sorter { provider: anthropic  model: "claude-haiku-5-5" }
workflow main(notes: List<Text>) -> List<Text> {
  agent: sorter
  let kinds = for n in notes {
    task sort -> kind: Text {
      goal: "Name the kind of this note: {n}"
      reuse: 30d
      ensure kind.len <= 20
      on fail { retry 1  notify owner "sort failed" }
    }
    yield kind
  }
  return kinds
}
test "the same note twice is read once" {
  run main(notes: ["late", "broken", "late"])
  task sort when n == "late" returns "far too long an answer to be kept" then returns "delay"
  task sort when n == "broken" returns "damage"
  expect result == ["delay", "damage", "delay"]
  expect event task.reused
}
"#;

#[test]
fn within_a_run_and_in_a_test_too() {
    let dir = scratch("loop");
    std::fs::write(dir.join("main.leash"), LOOP).unwrap();
    let (said, ok) = leash(&dir, &["test", "main.leash"]);
    assert!(ok, "{said}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_task_whose_work_is_more_than_its_result_is_refused() {
    let refused = |src: &str| match Program::parse(src) {
        Ok(_) => String::new(),
        Err(e) => e.join("\n"),
    };
    let base = |sets: &str, tools: &str, out: &str| {
        format!(
            r#"use roles {{ owner }}
agent a {{ provider: anthropic  model: "claude-haiku-5-5" }}
{sets}
workflow main(note: Text) -> Text {{
  agent: a
  task do -> r: {out} {{
    goal: "Do it: {{note}}"
    {tools}
    reuse: 1d
    ensure r.exists
    on fail {{ notify owner "failed" }}
  }}
  return "done"
}}
"#
        )
    };
    let api = |how: &str| {
        format!("api shop {{ url: \"http://127.0.0.1:1\"  tool order(id: Text) -> Text {how} \"/orders/{{id}}\" \"An order.\" }}")
    };
    assert_eq!(refused(&base(&api("get"), "tools: [order]", "Text")), "");
    let said = refused(&base(&api("post"), "tools: [order]", "Text"));
    assert!(
        said.contains("offered `shop.order`, which acts: a result used again would not do it"),
        "{said}"
    );
    let said = refused(&base("", "", "Image"));
    assert!(said.contains("its result `r` holds a file"), "{said}");
    let said = refused(&base(
        "tools shop { url: \"http://127.0.0.1:1\"  use: [order] }",
        "tools: [order]",
        "Text",
    ));
    assert!(said.contains("nothing says whether it acts"), "{said}");
    let said = refused(&base("", "reuse: 2d", "Text"));
    assert!(said.contains("a task says `reuse:` once"), "{said}");
    let said = refused(&base("", "", "Text").replace("reuse: 1d", "reuse: yes"));
    assert!(said.contains("`reuse` takes a duration"), "{said}");
}

/// An eval that plays a case three times measures the model three times: a
/// result kept once would be counted three times.
#[test]
fn an_eval_asks_the_model_each_time() {
    let (url, asked) = model();
    let dir = scratch("eval");
    let src = source(&url)
        + r#"eval "kinds" {
  cases [{ note: "a bill" }, { note: "a letter" }]
  times 3
  run main(note: case.note) as owner
  score "said": result.contains("answer")
}
"#;
    std::fs::write(dir.join("main.leash"), src).unwrap();
    for played in [6, 12] {
        let (said, ok) = leash(&dir, &["eval", "main.leash"]);
        assert!(ok && said.contains("6/6"), "{said}");
        assert_eq!(asked.lock().unwrap().len(), played, "{said}");
    }
}
