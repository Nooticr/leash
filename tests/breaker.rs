//! The breaker of an `isolated` loop: failures enough to be the loop's, not
//! an item's, stop it before the rest of the list is paid for, and fail the
//! run. A service down for every item is the case it is for: without it, a
//! loop of a hundred prospects pays a hundred failed turns and ends "done"
//! with nothing done. A loop asks for one (`trip 5`); one that says nothing
//! sets every failure aside, as before.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const HEAD: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner, member }
"#;

/// A loop over `items` threads, each handled by one turn; `how` is what
/// follows `isolated as lost` (`trip 2`, `trip never`, ...) and `par` is
/// `parallel N` or nothing.
fn program(items: usize, par: &str, how: &str) -> Program {
    let list: Vec<String> = (1..=items).map(|i| format!("\"t{i}\"")).collect();
    let src = format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let handled = for t in [{}] {par} isolated as lost {how} {{
    task reply -> text: Text {{
      goal: "Answer {{t}}."
      tools: []
      ensure text != "boom"
      on fail {{ notify owner "lost" abort }}
    }}
    yield text
  }}
  return "{{handled.len}} handled, {{lost.len}} lost"
}}
"#,
        list.join(", ")
    );
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

/// Hands in "boom" for the items `bad` names (by number, from 1), "ok" for
/// the others, and counts the turns it was asked for.
struct Service {
    bad: fn(usize) -> bool,
    turns: Arc<AtomicUsize>,
}

impl Host for Service {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.turns.fetch_add(1, Ordering::SeqCst);
        let n: usize = req
            .goal
            .split("Answer t")
            .nth(1)
            .and_then(|r| r.split('.').next())
            .and_then(|d| d.parse().ok())
            .unwrap_or_else(|| panic!("no item in {:?}", req.goal));
        let value = if (self.bad)(n) { "boom" } else { "ok" };
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({"text": value}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!(null))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-breaker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

/// Plays `p` once: what it ended as, the turns paid, and its journal.
fn play(p: &Program, name: &str, bad: fn(usize) -> bool) -> (Outcome, usize, String) {
    let j = journal(name);
    let (out, turns) = play_on(p, &j, bad);
    (out, turns, std::fs::read_to_string(&j).unwrap())
}

fn play_on(p: &Program, j: &str, bad: fn(usize) -> bool) -> (Outcome, usize) {
    let turns = Arc::new(AtomicUsize::new(0));
    let host = Service {
        bad,
        turns: turns.clone(),
    };
    let r = Engine::new(p, host)
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    (r.outcome, turns.load(Ordering::SeqCst))
}

fn tripped(journal: &str) -> Vec<Value> {
    journal
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["kind"] == "loop.tripped")
        .map(|e| e["data"].clone())
        .collect()
}

fn failed(out: Outcome) -> String {
    match out {
        Outcome::Failed(why) => why,
        other => panic!("the run should have failed, it is {other:?}"),
    }
}

fn done(out: Outcome) -> Value {
    match out {
        Outcome::Done(v) => v,
        other => panic!("the run should be done, it is {other:?}"),
    }
}

#[test]
fn by_default_a_loop_sets_every_failure_aside() {
    // Programs written before the breaker lean on this (a reply that could
    // not be read left with the owner, a refused suppression deferred to a
    // retry): a loop that says nothing never trips.
    let p = program(20, "", "");
    let (out, turns, j) = play(&p, "default.jsonl", |_| true);
    assert_eq!(done(out), "0 handled, 20 lost");
    assert_eq!(turns, 20);
    assert!(tripped(&j).is_empty());
    assert_eq!(j.matches("\"kind\":\"item.failed\"").count(), 20);
}

#[test]
fn five_failures_in_a_row_stop_the_loop_and_fail_the_run() {
    let p = program(20, "", "trip 5");
    let (out, turns, j) = play(&p, "five.jsonl", |_| true);
    let why = failed(out);
    assert!(why.contains("stopped by its breaker (`trip 5`)"), "{why}");
    assert!(why.contains("5 items failed in a row"), "{why}");
    assert!(why.contains("15 of 20 items were not begun"), "{why}");
    assert!(why.contains("boom") || why.contains("ensure"), "{why}");
    // The five that failed were paid for, and nothing after them.
    assert_eq!(turns, 5);
    let t = tripped(&j);
    assert_eq!(t.len(), 1, "{j}");
    assert_eq!(t[0]["of"], 20);
    assert_eq!(t[0]["ended"], 5);
    assert_eq!(t[0]["failed"], 5);
    assert_eq!(t[0]["trip"], "trip 5");
    assert_eq!(j.matches("\"kind\":\"item.failed\"").count(), 5);
}

#[test]
fn failures_that_are_not_in_a_row_are_each_items_own() {
    // Four of every five fail, never five in a row: each is set aside.
    let p = program(20, "", "trip 5");
    let (out, turns, j) = play(&p, "scattered.jsonl", |n| n % 5 != 0);
    assert_eq!(done(out), "4 handled, 16 lost");
    assert_eq!(turns, 20);
    assert!(tripped(&j).is_empty());
}

#[test]
fn a_loop_shorter_than_its_count_never_trips() {
    for n in 1..=4 {
        let p = program(n, "", "trip 5");
        let (out, _, j) = play(&p, "short.jsonl", |_| true);
        assert_eq!(done(out), format!("0 handled, {n} lost"));
        assert!(tripped(&j).is_empty());
    }
}

#[test]
fn a_loop_says_how_many_failures_in_a_row_stop_it() {
    let p = program(10, "", "trip 2");
    // One failure, a success, then two in a row.
    let (out, turns, j) = play(&p, "two.jsonl", |n| n != 2 && n <= 4);
    let why = failed(out);
    assert!(why.contains("(`trip 2`)"), "{why}");
    assert!(why.contains("6 of 10 items were not begun"), "{why}");
    assert_eq!(turns, 4);
    assert_eq!(tripped(&j)[0]["in_a_row"], 2);

    // `trip 1`: the first failure is the loop's.
    let p = program(10, "", "trip 1");
    let (out, turns, _) = play(&p, "one.jsonl", |n| n == 3);
    failed(out);
    assert_eq!(turns, 3);
}

#[test]
fn a_loop_says_what_share_of_its_items_failing_stops_it() {
    let p = program(10, "", "trip 50%");
    // Four pass, then every one fails: at the eighth, half of what ended failed.
    let (out, turns, j) = play(&p, "share.jsonl", |n| n > 4);
    let why = failed(out);
    assert!(why.contains("(`trip 50%`)"), "{why}");
    assert!(why.contains("4 of the 8 items that ended failed"), "{why}");
    assert_eq!(turns, 8);
    assert_eq!(tripped(&j)[0]["trip"], "trip 50%");

    // A share is not read before five items have ended: three failures of
    // the first four is no evidence yet, and what passes after keeps it under.
    let (out, _, _) = play(&p, "share-early.jsonl", |n| n <= 2 || n == 4);
    assert_eq!(done(out), "7 handled, 3 lost");
}

#[test]
fn a_loop_that_says_trip_never_sets_every_failure_aside() {
    let p = program(20, "", "trip never");
    let (out, turns, j) = play(&p, "never.jsonl", |_| true);
    assert_eq!(done(out), "0 handled, 20 lost");
    assert_eq!(turns, 20);
    assert!(tripped(&j).is_empty());
}

#[test]
fn a_parallel_loop_trips_too_and_begins_nothing_after() {
    let p = program(30, "parallel 3", "trip 5");
    let (out, turns, j) = play(&p, "parallel.jsonl", |_| true);
    let why = failed(out);
    assert!(why.contains("stopped by its breaker (`trip 5`)"), "{why}");
    // The fifth failure stops the loop; at most the two others under way
    // with it end after.
    assert!((5..=7).contains(&turns), "{turns} turns");
    let t = tripped(&j);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0]["of"], 30);
}

#[test]
fn a_tripped_run_played_again_pays_for_nothing() {
    let p = program(20, "", "trip 5");
    let j = journal("again.jsonl");
    let (first, turns) = play_on(&p, &j, |_| true);
    let why = failed(first);
    assert_eq!(turns, 5);
    let before = std::fs::read_to_string(&j).unwrap().lines().count();
    let (again, turns) = play_on(&p, &j, |_| true);
    assert_eq!(failed(again), why);
    assert_eq!(turns, 0);
    assert_eq!(std::fs::read_to_string(&j).unwrap().lines().count(), before);
}

#[test]
fn a_trip_is_said_with_a_count_of_one_or_more_or_a_share() {
    for (how, why) in [
        (
            "trip 0",
            "is how many failures in a row stop the loop, 1 or more",
        ),
        ("trip 0%", "is a share of the items, from 1% to 100%"),
        ("trip 101%", "is a share of the items, from 1% to 100%"),
    ] {
        let src = format!(
            r#"{HEAD}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] }}
  let r = for t in ["x"] isolated as lost {how} {{
    yield t
  }}
  return r.len
}}
"#
        );
        match Program::parse(&src) {
            Ok(_) => panic!("`{how}` accepted"),
            Err(errs) => assert!(
                errs.iter().any(|e| e.contains(why)),
                "`{how}` refused, but not for `{why}`:\n{}",
                errs.join("\n")
            ),
        }
    }
    // Every form that is right is accepted.
    for how in [
        "",
        "trip 1",
        "trip 12",
        "trip 1%",
        "trip 100%",
        "trip never",
    ] {
        program(3, "", how);
        program(3, "parallel 2", how);
    }
}

#[test]
fn a_test_block_can_say_a_loop_tripped() {
    let src = format!(
        r#"{HEAD}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let handled = for t in ["t1", "t2", "t3"] isolated as lost trip 2 {{
    task reply -> text: Text {{
      goal: "Answer {{t}}."
      tools: []
      ensure text != "boom"
      on fail {{ notify owner "lost" abort }}
    }}
    yield text
  }}
  return handled.len
}}
test "the service is down" {{
  run main() as owner
  task reply returns "boom"
  expect failed
  expect event loop.tripped in main
}}
test "one item fails" {{
  run main() as owner
  task reply when t == "t2" returns "boom"
  task reply returns "ok"
  expect done
  expect result == 2
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
}
