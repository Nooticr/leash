//! A run is stopped between a change to a file and the record of its answer,
//! or just before the change. Gone on with, it makes each change once,
//! whether the program asked for it or a model.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

type Files = BTreeMap<&'static str, &'static str>;

/// The changes, one after the other: the tool, what it is given, and the
/// files as they are then.
fn changes() -> Vec<(&'static str, Value, Files)> {
    let log = |text: &str| json!({"path": "out/log.md", "text": text});
    let two = "- a line\n- a line\n";
    vec![
        (
            "append_file",
            log("- a line\n"),
            Files::from([("log.md", "- a line\n")]),
        ),
        (
            "append_file",
            log("- a line\n"),
            Files::from([("log.md", two)]),
        ),
        (
            "write_file",
            json!({"path": "out/draft.md", "text": "one two"}),
            Files::from([("log.md", two), ("draft.md", "one two")]),
        ),
        (
            "edit_file",
            json!({"path": "out/draft.md", "old_text": "two", "new_text": "two two"}),
            Files::from([("log.md", two), ("draft.md", "one two two")]),
        ),
        (
            "move_file",
            json!({"from": "out/draft.md", "to": "out/letter.md"}),
            Files::from([("log.md", two), ("letter.md", "one two two")]),
        ),
        (
            "write_file",
            json!({"path": "out/old.md", "text": "old"}),
            Files::from([
                ("log.md", two),
                ("letter.md", "one two two"),
                ("old.md", "old"),
            ]),
        ),
        (
            "delete_file",
            json!({"path": "out/old.md"}),
            Files::from([("log.md", two), ("letter.md", "one two two")]),
        ),
    ]
}

fn put(dir: &Path, files: &Files) {
    let out = dir.join("out");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    for (name, text) in files {
        std::fs::write(out.join(name), text).unwrap();
    }
}

fn found(dir: &Path) -> BTreeMap<String, String> {
    let all = std::fs::read_dir(dir.join("out")).unwrap().flatten();
    all.map(|e| {
        let text = std::fs::read_to_string(e.path()).unwrap();
        (e.file_name().to_string_lossy().into_owned(), text)
    })
    .collect()
}

/// Played whole, then stopped at each change: before it and after it.
fn held_to_once(name: &str, source: &str) {
    let dir = std::env::temp_dir().join(format!("leash-once-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), source).unwrap();
    let program = Program::load(dir.to_str().unwrap()).unwrap();
    let journal = dir.join("r.jsonl");
    let play = || {
        let run = Engine::live(&program).journal(journal.to_str().unwrap());
        run.run(None, &json!({}), &json!({}), "owner").unwrap()
    };
    let changes = changes();
    let last = &changes.last().unwrap().2;
    let last: BTreeMap<String, String> = (last.iter())
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    put(&dir, &Files::new());
    let whole = play();
    assert!(
        matches!(whole.outcome, Outcome::Done(_)),
        "{:?}",
        whole.outcome
    );
    assert_eq!(found(&dir), last);

    let text = std::fs::read_to_string(&journal).unwrap();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let at: Vec<usize> = (0..lines.len())
        .filter(|i| lines[*i].contains("\"kind\":\"file.changing\""))
        .collect();
    assert_eq!(at.len(), changes.len());
    for (n, i) in at.into_iter().enumerate() {
        for made in [false, true] {
            let when = format!("{name}: {} {n}, made: {made}", changes[n].0);
            let is = match (made, n) {
                (true, _) => changes[n].2.clone(),
                (false, 0) => Files::new(),
                (false, _) => changes[n - 1].2.clone(),
            };
            put(&dir, &is);
            let _ = std::fs::remove_dir_all(dir.join(".heads"));
            std::fs::write(&journal, lines[..=i].concat()).unwrap();
            let run = play();
            assert!(
                matches!(run.outcome, Outcome::Done(_)),
                "{when}: {:?}",
                run.outcome
            );
            assert_eq!(found(&dir), last, "{when}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const TOOLS: &str = "append_file, write_file, edit_file, move_file, delete_file";

#[test]
fn a_program_changes_a_file_once() {
    let calls: String = (changes().iter().enumerate())
        .map(|(n, (tool, given, _))| {
            let given: Vec<String> = (given.as_object().unwrap().iter())
                .map(|(k, v)| format!("{k}: {v}"))
                .collect();
            format!("  call {tool}({}) -> r{n}: Text\n", given.join(", "))
        })
        .collect();
    held_to_once(
        "program",
        &format!("use roles {{ owner }}\nuse tools {{ {TOOLS} }}\nmain() -> Text {{\n  access {{ run: [owner] }}\n{calls}  return \"ok\"\n}}\n"),
    );
}

/// A model that asks for the changes one after the other, then hands in.
fn model() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut r = BufReader::new(c);
            let mut len = 0;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let answers = body["messages"].as_array().unwrap().iter();
            let n = answers.filter(|m| m["role"] == "tool").count();
            let (tool, given) = match changes().into_iter().nth(n) {
                Some((tool, given, _)) => (tool, given),
                None => ("submit", json!({"ok": true})),
            };
            let offered = body["tools"].as_array().unwrap().iter();
            let mut names = offered.map(|t| t["function"]["name"].as_str().unwrap());
            let tool = names.find(|t| t.ends_with(tool)).unwrap();
            let call = json!({"id": format!("c{n}"), "type": "function",
                "function": {"name": tool, "arguments": given.to_string()}});
            let out = json!({"id": "x", "object": "chat.completion", "model": "m",
                "choices": [{"index": 0, "finish_reason": "tool_calls",
                    "message": {"role": "assistant", "content": null, "tool_calls": [call]}}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
            .to_string();
            let _ = write!(
                r.get_mut(),
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
                out.len()
            );
        }
    });
    url
}

#[test]
fn a_model_changes_a_file_once() {
    let url = model();
    held_to_once(
        "model",
        &format!(
            r#"use roles {{ owner }}
use tools {{ {TOOLS} }}
type Status {{ ok: Bool }}
agent writer {{ provider: openai  model: "m"  url: "{url}"  tools: [{TOOLS}]  on fail {{ notify owner "no"  abort }} }}
main() -> Bool {{
  access {{ run: [owner] }}
  task look -> s: Status {{ by: writer  goal: "Write it."  ensure s.ok }}
  return s.ok
}}
"#
        ),
    );
}
