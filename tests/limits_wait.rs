//! `limit … per <window> else wait`: what does not fit the window waits
//! until it does (SPEC §8, *Limits over time and by key*).

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const MAIL: &str = r#"use roles { owner }
api mail {
  url: "http://mail.invalid"
  tool send(to: Text, n: Int) -> Text once post "/send" "Sends."
}
"#;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn plays(src: &str) {
    for r in accepted(src).test() {
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
    }
}

#[test]
fn a_call_waits_for_the_next_window() {
    plays(&format!(
        r#"{MAIL}
policy {{ limit tool_call mail.send to 2 per hour else wait }}
main() -> Text {{
  let from = now()
  let at = for i in range(1, 5) {{
    call send(to: "ana", n: 1) -> r: Text
    let sent = now()
    yield from.minutes_until(sent)
  }}
  return at.map(m => "{{m}}").join(" ")
}}
test "two an hour" {{
  clock "2026-03-02T10:20:00Z"
  tool send returns "ok"
  run main() as owner
  expect result == "0 0 40 40 100"
  expect called send 5 times
}}
"#
    ));
}

/// The first of the two leaves the hour an hour after it was made, and one
/// more goes out then: not two.
#[test]
fn a_sliding_window_lets_go_one_by_one() {
    plays(&format!(
        r#"{MAIL}
policy {{ limit tool_call mail.send to 2 per sliding hour else wait }}
main() -> Text {{
  let from = now()
  let at = for i in range(1, 5) {{
    call send(to: "ana", n: 1) -> r: Text
    let sent = now()
    wait 10m
    yield from.minutes_until(sent)
  }}
  return at.map(m => "{{m}}").join(" ")
}}
test "two in any hour" {{
  clock "2026-03-02T10:20:00Z"
  tool send returns "ok"
  run main() as owner
  expect result == "0 10 60 70 120"
}}
"#
    ));
}

#[test]
fn a_model_turn_waits_too() {
    plays(
        r#"use roles { owner }
agent a { provider: http url: "http://a.invalid" price { input: "1.00" output: "5.00" currency: USD } }
policy { limit turns 2 per 1m else wait }
main() -> Text {
  agent: a
  on fail { notify owner "it failed" abort }
  let from = now()
  let at = for i in range(1, 5) {
    task t -> n: Text { goal: "g {i}" ensure n.len > 2 else "too short" }
    let done = now()
    yield from.seconds_until(done)
  }
  return at.map(s => "{s}").join(" ")
}
test "two a minute" {
  clock "2026-03-02T10:20:30Z"
  task t returns "good"
  run main() as owner
  expect result == "0 0 30 30 90"
}
"#,
    );
}

/// A test that says how time goes by sees the run wait, and the time come.
#[test]
fn a_test_can_look_while_it_waits() {
    plays(&format!(
        r#"{MAIL}
policy {{ limit tool_call mail.send to 1 per hour else wait }}
main() -> Text {{
  call send(to: "a", n: 1) -> r: Text
  call send(to: "b", n: 1) -> r2: Text
  return "sent"
}}
test "in between" {{
  clock "2026-03-02T10:20:00Z"
  tool send returns "ok"
  run main() as owner
  later 10m
  expect waiting
  later 30m
  expect result == "sent"
  expect called send 2 times
}}
"#
    ));
}

/// Another limit still refuses, and so does what can never fit: at once,
/// with nothing sent.
#[test]
fn what_can_never_fit_is_refused_at_once() {
    plays(&format!(
        r#"{MAIL}
policy {{
  limit tool_call mail.send to 2 per hour else wait
  limit tool_call mail.send to 3 per day
  limit total mail.send.n to 10 per hour else wait
}}
main(n: Int = 1) -> Text {{
  for i in range(1, 4) {{ call send(to: "ana", n: n) -> r: Text }}
  return "sent"
}}
test "the day refuses the fourth" {{
  clock "2026-03-02T10:20:00Z"
  tool send returns "ok"
  run main() as owner
  expect failed "3 call(s) to mail.send per day"
  expect called send 3 times
}}
test "eleven never fit in ten" {{
  clock "2026-03-02T10:20:00Z"
  tool send returns "ok"
  run main(n: 11) as owner
  expect failed "10"
  expect called send 0 times
}}
"#
    ));
}

#[test]
fn a_limit_with_no_next_window_does_not_wait() {
    let with = |line: &str| format!("{MAIL}\npolicy {{ {line} }}\nmain() {{ say \"x\" }}\n");
    let why = "`else wait` waits for the next window, and this limit is over the whole run";
    refused(&with("limit turns 20 else wait"), why);
    refused(&with("limit tool_call mail.send to 3 else wait"), why);
    refused(
        &with("limit turns 20 per 1m else abort"),
        "what goes over a limit is refused, or waits for room",
    );
    accepted(&with("limit turns 20 per 1m else wait"));
    accepted(&with(
        "limit tool_call mail.send to 3 per sliding day per customer(to) else wait",
    ));
}

struct Post(Arc<Mutex<Vec<Value>>>);
impl Host for Post {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model here".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        self.0.lock().unwrap().push(args.clone());
        Ok(json!("sent"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// Outside a test: the run says what it waits for, is parked when that is
/// long, calls nothing meanwhile, and goes on from its journal once there is
/// room; and what it waited for is not counted twice.
#[test]
fn a_parked_run_goes_on_when_there_is_room() {
    let dir = std::env::temp_dir().join(format!("leash-limits-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join("run.jsonl").to_string_lossy().into_owned();
    let p = accepted(&format!(
        r#"{MAIL}
policy {{ limit tool_call mail.send to 1 per 30d else wait }}
main() -> Text {{
  call send(to: "a", n: 1) -> r: Text
  call send(to: "b", n: 1) -> r2: Text
  return "sent"
}}
"#
    ));
    let sent = Arc::default();
    let none = json!({});
    let play = |ahead: u64| {
        Engine::new(&p, Post(Arc::clone(&sent)))
            .journal(&j)
            .board(FileBoard(dir.join("board.json")))
            .clock_ahead(ahead)
            .run(None, &none, &none, "owner")
            .unwrap()
            .outcome
    };
    assert!(matches!(play(0), Outcome::Waiting));
    let status = leash::status(&j).unwrap();
    assert_eq!(status["state"], "waiting");
    let line = "limit tool_call mail.send to 1 per 30d else wait";
    assert_eq!(status["waits_room"][0]["limit"], line, "{status}");
    assert_eq!(status["waits_room"][0]["until"], status["wakes_at"]);
    // Before its moment it parks again.
    assert!(matches!(play(0), Outcome::Waiting));
    assert_eq!(sent.lock().unwrap().len(), 1);
    let day = 86_400_000;
    assert!(matches!(play(31 * day), Outcome::Done(_)));
    assert_eq!(sent.lock().unwrap().len(), 2);
    let status = leash::status(&j).unwrap();
    assert_eq!(status["waits_room"], json!([]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Calls made together read the clock one after another and are counted in
/// whatever order the board serves them: more were let through than fit.
#[test]
fn a_burst_that_is_counted_out_of_order_is_held_to_the_limit() {
    use leash::policy_scope::{take_all, Item};
    let board = leash::board::MemoryBoard::default();
    let (hour, base) = (3_600_000u64, 1_700_000_000_000u64);
    let ask = |now: u64, call: &str| {
        let one = Item {
            id: "calls".into(),
            start: now - hour,
            subject: String::new(),
            add: 1,
            most: 100,
            now: Some(now),
        };
        take_all(&board, &[one], call, true).unwrap()[0].ok
    };
    let through = (0..300)
        .filter(|i| ask(base + (i * 37) % 300, &format!("call {i}")))
        .count();
    assert_eq!(through, 100);
    // An hour after the last of them, there is room for as many again.
    let later = (0..300)
        .filter(|i| ask(base + hour + 300 + i, &format!("later {i}")))
        .count();
    assert_eq!(later, 100);
}
