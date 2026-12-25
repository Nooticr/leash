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

/// The board may take its time to answer: a call is counted where it goes, and those behind
/// it, each with a moment of its own, make room.
#[test]
fn a_call_let_go_late_is_counted_when_it_goes() {
    use leash::policy_scope::{take_all, went_at, Item};
    let board = leash::board::MemoryBoard::default();
    let t = 1_700_000_000_000u64;
    let item = |now: u64| Item {
        id: "a".into(),
        start: now + 1 - 1_000,
        subject: String::new(),
        add: 1,
        most: 1,
        now: Some(now),
        waits: Some(50),
    };
    let ask = |now: u64, call: &str| {
        take_all(&board, &[item(now)], call, true)
            .unwrap()
            .remove(0)
    };
    assert!(ask(t, "first").ok);
    let second = ask(t + 1, "second");
    assert_eq!(
        (second.ok, second.room, second.given),
        (false, Some(t + 1_050), true)
    );
    assert_eq!(ask(t + 2, "third").room, Some(t + 2_100));
    // It was counted at `t`, and leaves 400 ms later.
    went_at(&board, &[item(t)], "first", t + 400).unwrap();
    let second = ask(t + 1_050, "second");
    assert_eq!((second.ok, second.room), (false, Some(t + 1_450)));
    assert!(ask(t + 1_450, "second").ok);
    assert_eq!(ask(t + 2_100, "third").room, Some(t + 2_500));
    assert!(ask(t + 2_500, "third").ok);
    // Nothing is counted of one that was not.
    went_at(&board, &[item(t)], "nobody", t + 2_500).unwrap();
    assert!(ask(t + 3_500, "fourth").ok);
}

/// So many a second: a window of seconds slides.
#[test]
fn so_many_a_second() {
    plays(&format!(
        r#"{MAIL}
policy {{ limit tool_call mail.send to 2 per sliding 1s else wait }}
main() -> Text {{
  let from = now("ms")
  let at = for i in range(1, 5) {{
    call send(to: "ana", n: 1) -> r: Text
    let sent = now("ms")
    yield from.ms_until(sent) / 1000
  }}
  return at.map(s => "{{s}}").join(" ")
}}
test "two a second" {{
  clock "2026-03-02T10:20:00Z"
  tool send returns "ok"
  run main() as owner
  expect result == "0 0 1 1 2"
}}
"#
    ));
    let with = |line: &str| format!("{MAIL}\npolicy {{ {line} }}\nmain() {{ say \"x\" }}\n");
    refused(
        &with("limit tool_call mail.send to 2 per 1s"),
        "a slice of the clock is a minute or more",
    );
    refused(
        &with("limit tool_call mail.send to 2 per sliding 100ms"),
        "a sliding window is a second or more",
    );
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

/// A crowd at a sliding window that waits: each is given its moment, they go in the order
/// they came, however late some of them wake, and never more than the limit in any window.
#[test]
fn a_crowd_is_served_in_the_order_it_came() {
    use leash::policy_scope::{apart, give_back, take_all, Item};
    let mut seed = 5u64;
    let mut draw = move |n: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for round in 0..40 {
        let board = leash::board::MemoryBoard::default();
        let base = 1_700_000_000_000u64;
        // One limit, or two that hold together.
        let limits: &[(&str, u64, i64)] = match round % 3 {
            0 => &[("a", 1_000, 5)],
            1 => &[("a", 1_000, 3), ("b", 10_000, 20)],
            _ => &[("a", 1_000, 1)],
        };
        let ask = |now: u64, call: u64, add: i64| {
            let items: Vec<Item> = limits
                .iter()
                .map(|(id, len, most)| Item {
                    id: id.to_string(),
                    start: now + 1 - len,
                    subject: String::new(),
                    add,
                    most: *most,
                    now: Some(now),
                    waits: Some(apart(*len)),
                })
                .collect();
            let said = take_all(&board, &items, &format!("call {call:>4}"), true).unwrap();
            match said.iter().all(|t| t.ok) {
                true => None,
                false => Some(said.iter().filter_map(|t| t.room).max().unwrap()),
            }
        };
        // Each asks as it comes, then when its moment comes, or a little later.
        let mut asks: Vec<(u64, u64)> = (0..60).map(|c| (base + c * 3, c)).collect();
        let mut went: Vec<(u64, u64)> = vec![];
        let sluggish = round % 2 == 1;
        while let Some(at) = asks.iter().enumerate().min_by_key(|(_, a)| **a) {
            let (at, (now, call)) = (at.0, *at.1);
            asks.swap_remove(at);
            if round % 5 == 4 && call == 30 && now > base + 200 {
                let ids: Vec<String> = limits.iter().map(|l| l.0.to_string()).collect();
                give_back(&board, &ids, &format!("call {call:>4}"));
                continue;
            }
            match ask(now, call, 1) {
                None => went.push((now, call)),
                Some(room) => {
                    assert!(room > now, "{room} is no later than {now}");
                    let late = match sluggish && draw(6) == 0 {
                        true => draw(900),
                        false => draw(30),
                    };
                    asks.push((room + late, call));
                }
            }
        }
        assert_eq!(went.len(), if round % 5 == 4 { 59 } else { 60 });
        for (_, len, most) in limits {
            for (i, (t, _)) in went.iter().enumerate() {
                let inside = went[..=i].iter().filter(|(u, _)| u + len > *t).count();
                assert!(inside as i64 <= *most, "{inside} within {len} ms: {went:?}");
            }
        }
        if !sluggish {
            // Those of one moment may change places, and nobody else.
            let most = limits.iter().map(|l| l.2).min().unwrap();
            for (i, (_, call)) in went.iter().enumerate() {
                let off = (*call as i64 - i as i64).abs();
                assert!(off <= most, "call {call} went as number {i}: {went:?}");
            }
            // Nothing is left unused for long.
            let (took, least) = (went.last().unwrap().0 - base, 60 / limits[0].2 as u64);
            assert!(
                took < least * 1_100 + 12_000 * limits.len() as u64,
                "{took}"
            );
        }
    }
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
            waits: None,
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

/// A model that hands in the same good result each time, and counts its turns.
struct Counts(Arc<Mutex<usize>>);
impl Host for Counts {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        *self.0.lock().unwrap() += 1;
        Ok(Turn {
            calls: vec![leash::host::ToolCall {
                id: "1".into(),
                name: "submit".into(),
                args: json!({"n": "good"}),
            }],
            input_tokens: 1_000_000,
            ..Turn::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Err("no tool here".into())
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// A run's name is long, and so is the place of a step in a loop: each turn is
/// counted all the same, those of one run as those of several.
#[test]
fn every_turn_of_a_long_run_is_counted_once() {
    let dir = std::env::temp_dir().join(format!("leash-limits-long-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (policy, most, why) in [
        (
            "limit turns 2 per day",
            2,
            "the policy allows 2 model turn(s) per day: 2 so far in this window",
        ),
        (
            "limit money \"3.00\" USD per day for a",
            3,
            "the policy allows 3.00 USD per day by a: 3.000000 USD so far in this window",
        ),
    ] {
        let p = accepted(&format!(
            r#"use roles {{ owner }}
agent a {{ provider: http url: "http://a.invalid" price {{ input: "1.00" output: "5.00" currency: USD }} }}
policy {{ {policy} }}
main() -> Text {{
  agent: a
  on fail {{ notify owner "it failed" abort }}
  let all = for i in range(1, 8) {{
    task a_step_with_a_long_name -> n: Text {{ goal: "g {{i}}" ensure n.len > 2 }}
    yield n
  }}
  return "all {{all.len}}"
}}
"#
        ));
        let turns = Arc::new(Mutex::new(0));
        let board = dir.join(format!("{most}.json"));
        for _ in 0..2 {
            let run = Engine::new(&p, Counts(Arc::clone(&turns)))
                .board(FileBoard(board.clone()))
                .run(None, &json!({}), &json!({}), "owner")
                .unwrap();
            match run.outcome {
                Outcome::Failed(said) => assert!(said.contains(why), "{policy}: {said}"),
                other => panic!("{policy}: {other:?}"),
            }
            assert_eq!(*turns.lock().unwrap(), most, "{policy}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The clock of a test stands still but for its waits: two turns of one
/// moment leave a sliding window together, on a fast machine and on a slow
/// one (it was so, or not, by the millisecond).
#[test]
fn how_fast_the_machine_is_changes_nothing_in_a_test() {
    let p = accepted(
        r#"use roles { owner }
agent a { provider: http url: "http://a.invalid" }
policy { limit turns 2 per sliding 3s else wait }
main() -> Int {
  let from = now()
  let xs = for n in [1, 2, 3, 4] {
    task t -> x: Int { by: a goal: "{n}" ensure x > 0 on fail { notify owner "x" abort } }
    yield x
  }
  let to = now()
  ensure from.add_ms(3000) == to else "the clock went on by itself"
  return xs.sum
}
test "four turns, one wait" {
  task t returns 1
  run main() as owner
  expect event wait.started 1 times
  expect result == 4
}
"#,
    );
    for _ in 0..40 {
        for r in p.test() {
            assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
        }
    }
}
