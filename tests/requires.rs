//! `require ... else "..."`, in a workflow: what its inputs must meet for a
//! run to begin, looked at wherever the run would begin from.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::net::TcpStream;
use std::time::Duration;

const SHOP: &str = r#"
use roles { owner }

agent clerk { provider: anthropic  model: "claude-haiku-5-5"  system: "You are a clerk." }

type Msg { role: Text, content: Text }
signal ordered: Int

workflow chat(session: Text = "", messages: List<Msg> = []) -> Text {
  require !session.is_blank && !messages.is_empty else "Expected \{ session, messages }"
  expose "/chat" as owner { open: yes  limit: 1000 per minute  wait: 5s }
  return "{session}: {messages.len}"
}

/// Places an order.
workflow order(priority: Int, day: Text = "2099-01-01") -> Int {
  require priority >= 1 && priority <= 5 else "a priority is from 1 (first) to 5 (last), not {priority}"
  require !day.is_before(today) else "{day} is past"
  on signal ordered as owner
  return priority
}

workflow inside(p: Int) -> Int { run order(p) -> n  return n }
workflow behind(p: Int) -> Text { spawn order(p) -> id  return "begun" }
workflow again(n: Int) -> Int {
  require n < 3 else "no more than 2, not {n}"
  begin again(n: n + 1)
}

workflow desk(what: Text) -> Text {
  agent: clerk
  task work -> note: Text { tools: [order]  goal: "Do {what}"  ensure note.contains("done") }
  return note
}

test "met" { run order(priority: 2) as owner  expect result == 2 }
test "not met" { run order(priority: 9) as owner  expect refused "from 1 (first) to 5 (last), not 9" }
test "the second of two" { run order(priority: 1, day: "2020-01-01") as owner  expect refused "2020-01-01 is past" }
test "today is the day it begins" {
  clock "2026-03-01T10:00:00Z"
  run order(priority: 1, day: "2026-03-01") as owner
  expect done
}
test "an input left out is what it starts with" { run chat(session: "a") as owner  expect refused "Expected" }
test "played inside another" { run inside(p: 7) as owner  expect failed "not 7"  expect failed "run order" }
test "begun by another" { run behind(p: 7) as owner  expect failed "not 7"  expect !begun order }
test "an agent is told, and calls again" {
  run desk(what: "it") as owner
  task work calls order(priority: 8) then calls order(priority: 2) then returns "done"
  expect done
  expect event workflow.done in order 1 time
}
"#;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let errs = Program::parse(src).err().unwrap_or_default().join("\n");
    assert!(
        errs.contains(why),
        "not refused for `{why}`:\n{errs}\n{src}"
    );
}

#[test]
fn it_is_looked_at_wherever_a_run_begins() {
    let played = accepted(SHOP).test();
    assert_eq!(played.len(), 8);
    for r in played {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn a_test_that_waits_for_other_words_fails() {
    let src = SHOP.replace(
        "expect refused \"Expected\"",
        "expect refused \"nothing given\"",
    );
    let played = accepted(&src).test();
    let r = (played.iter())
        .find(|r| r.name.starts_with("an input left"))
        .unwrap();
    let why = r.failures.join("\n");
    assert!(
        why.contains("the run is refused (Expected { session, messages })"),
        "{why}"
    );
}

#[test]
fn what_it_cannot_say_is_refused() {
    let w =
        |set: &str| format!("workflow main(n: Int, t: Text) -> Int {{\n  {set}\n  return n\n}}");
    accepted(&w("require n > 0 else \"{n} is too few, on {today}\""));
    refused(&w("require n > 0"), "`require n > 0 else \"...\"`");
    refused(&w("require n else \"x\""), "it must be true or false");
    refused(&w("require n > 0 else n"), "what a `require` says");
    refused(
        &w("require 1 > 0 else \"x\""),
        "it reads no input of `main`",
    );
    refused(&w("require m > 0 else \"x\""), "`m`");
    refused(
        &w("let k = n + 1\n  require k > 0 else \"x\""),
        "above its steps",
    );
}

/// Refused before anything is written, in the program's own words.
#[test]
fn a_caller_is_told_in_the_programs_words() {
    let port = support_port::free_port();
    let runs = std::env::temp_dir().join(format!("leash-requires-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runs);
    std::fs::create_dir_all(&runs).unwrap();
    let (program, folder) = (accepted(SHOP), runs.to_string_lossy().to_string());
    std::thread::spawn(move || {
        leash::serve::serve(program, &folder, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let post = |path: &str, body: Value| -> (u16, Value) {
        let r = ureq::post(&format!("http://127.0.0.1:{port}{path}"))
            .timeout(Duration::from_secs(20))
            .send_string(&body.to_string());
        match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => {
                let code = r.status();
                (
                    code,
                    serde_json::from_str(&r.into_string().unwrap()).unwrap(),
                )
            }
            Err(e) => panic!("{path}: {e}"),
        }
    };
    let begun = || {
        let files = std::fs::read_dir(&runs).unwrap().flatten();
        files
            .filter(|f| f.path().extension().is_some_and(|x| x == "jsonl"))
            .count()
    };
    let words = json!({"error": "Expected { session, messages }"});
    assert_eq!(post("/chat", json!({"inputs": {}})), (400, words));
    let (code, said) = post(
        "/runs",
        json!({"workflow": "order", "inputs": {"priority": 0}, "as": "owner"}),
    );
    assert_eq!(code, 400, "{said}");
    assert_eq!(
        said["error"],
        "a priority is from 1 (first) to 5 (last), not 0"
    );
    // A signal it does not take begins nothing, and says why.
    let (code, said) = post(
        "/signals",
        json!({"signal": "ordered", "value": 7, "as": "owner"}),
    );
    assert_eq!(code, 400, "{said}");
    assert!(said.to_string().contains("not 7"), "{said}");
    assert_eq!(begun(), 0);
    let msg = json!([{"role": "user", "content": "x"}]);
    let (code, said) = post(
        "/chat",
        json!({"inputs": {"session": "a", "messages": msg}}),
    );
    assert!(code < 300, "{code} {said}");
    assert_eq!(begun(), 1);
}
