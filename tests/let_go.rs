//! What stands beside a branch that fails, or that is stopped, is let go of as
//! it should be: a workflow that waits there plays its `undo` and its `on
//! cancel`, and what a call that was on its way has done is put right too.
//! Wherever the run is killed, and in whatever order the branches are played.

use leash::journal::Journal;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

const HEAD: &str = r#"
use roles { owner, clerk }
tools shop {
  url: "http://127.0.0.1:1"
  tool pay(id: Text) -> Text once "Pays the order."
  tool back(id: Text) -> Text once "Gives the money back."
}
// It has paid, and waits for a person.
workflow order(id: Text) -> Text {
  call pay(id: id) -> paid: Text
  undo { call back(id: id) -> _b: Text }
  ask clerk -> fine: Text { show: "fine?" }
  return paid
  on cancel { notify owner "order {id} let go of" }
}
"#;

fn parsed(src: &str) -> Program {
    let src = format!("{HEAD}{src}");
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

/// Every test of a program passes: plainly, wherever its run is killed, and
/// in other orders.
fn holds(src: &str) {
    let p = parsed(src);
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "{}:\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        if let Some(b) = c.broken.first() {
            let why = b.failures.join("\n");
            panic!("{}: killed at line {}, {}:\n{why}", c.name, b.at, b.line);
        }
    });
    p.ordered(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        if let Some(b) = c.broken.first() {
            panic!("{}: in another order:\n{}", c.name, b.failures.join("\n"));
        }
    });
}

#[test]
fn a_workflow_that_waits_beside_a_failure_is_undone() {
    holds(
        r#"
// Two steps side by side.
workflow plain(id: Text) -> Text {
  parallel {
    run order(id: id) -> got
  } and {
    wait 1m
    if id == "o" { fail "the other one" }
  }
  return got
}
test "plain" {
  tool pay returns "p1"
  tool back returns "ok"
  run plain(id: "o") as owner
  later 5m
  expect failed "the other one"
  expect called pay 1 times
  expect called back 1 times
  expect notified owner "order o let go of"
}
// Branches that know each other.
workflow named(id: Text) -> Text {
  parallel first_one {
    run order(id: id) -> got
  } and second_one {
    wait 1m
    if id == "o" { fail "the other one" }
  } and after first_one, second_one {
    say "both"
  }
  return got
}
test "named" {
  tool pay returns "p1"
  tool back returns "ok"
  run named(id: "o") as owner
  later 5m
  expect failed "the other one"
  expect called pay 1 times
  expect called back 1 times
  expect notified owner "order o let go of"
}
// The items of a loop.
workflow many(id: Text) -> Text {
  for i in ["a", "b"] parallel 2 {
    if i == "a" { run order(id: id) -> got }
    else {
      wait 1m
      if id == "o" { fail "the other one" }
    }
  }
  return "x"
}
test "many" {
  tool pay returns "p1"
  tool back returns "ok"
  run many(id: "o") as owner
  later 5m
  expect failed "the other one"
  expect called pay 1 times
  expect called back 1 times
  expect notified owner "order o let go of"
}
// The ways of a race.
workflow raced(id: Text) -> Text {
  got = race {
    run order(id: id) -> it
    yield it
  } or {
    wait 1m
    if id == "o" { fail "the other one" }
    yield "none"
  }
  return got
}
test "raced" {
  tool pay returns "p1"
  tool back returns "ok"
  run raced(id: "o") as owner
  later 5m
  expect failed "the other one"
  expect called pay 1 times
  expect called back 1 times
  expect notified owner "order o let go of"
}
// More items than are played at once, one that has ended, an `if` in each, and a breaker.
workflow wide(ids: List<Text>) -> Text {
  for id in ids parallel 2 {
    if id.starts_with("o") { run order(id: id) -> got }
    else if id == "x" {
      ask owner -> sure: Text { show: "sure?" }
      fail "the other one"
    } else { say "nothing for {id}" }
  }
  return "x"
}
test "wide" {
  tool pay returns "p1"
  tool back returns "ok"
  run wide(ids: ["o1", "a", "o2", "x", "o3", "o4"]) as owner
  answer sure with provide "yes" as owner
  expect failed "the other one"
  expect called pay 4 times
  expect called back 4 times
  expect notified owner "order o1 let go of"
  expect notified owner "order o2 let go of"
  expect notified owner "order o3 let go of"
  expect notified owner "order o4 let go of"
  expect event branch.taken 8 times
}
workflow trips(ids: List<Text>) -> Text {
  for id in ids parallel 2 isolated as lost trip 1 {
    if id.starts_with("o") { run order(id: id) -> got }
    else {
      ask owner -> sure: Text { show: "sure?" }
      fail "the other one"
    }
  }
  return "x"
}
test "trips" {
  tool pay returns "p1"
  tool back returns "ok"
  run trips(ids: ["o1", "x", "o3"]) as owner
  answer sure with provide "yes" as owner
  expect failed "the other one"
  expect called back 2 times
}
test "cancelled beside" {
  tool pay returns "p1"
  tool back returns "ok"
  run wide(ids: ["o1", "a", "o2", "x"]) as owner
  cancel as owner "enough"
  expect cancelled
  expect called back 2 times
}
"#,
    );
}

#[test]
fn a_call_that_was_on_its_way_is_put_right() {
    holds(
        r#"
workflow alone(id: Text) -> Text {
  call pay(id: id) -> paid: Text
  undo { call back(id: id) -> _b: Text }
  wait 5m
  return paid
}
test "cancelled, the payment under way" {
  tool pay takes 2m returns "p1"
  tool back returns "ok"
  run alone(id: "o") as owner
  later 1m
  cancel as owner "enough"
  expect cancelled
  expect called pay 1 times
  expect called back 1 times
}
workflow two(id: Text) -> Text {
  parallel {
    call pay(id: id) -> paid: Text
    undo { call back(id: id) -> _b: Text }
  } and {
    wait 1m
    fail "the other one"
  }
  return paid
}
test "another branch fails, the payment under way" {
  tool pay takes 2m returns "p1"
  tool back returns "ok"
  run two(id: "o") as owner
  later 5m
  expect failed "the other one"
  expect called pay 1 times
  expect called back 1 times
}
// A branch, stopped while its payment is on its way; then the workflow fails.
workflow whole(id: Text) -> Text {
  parallel money {
    call pay(id: id) -> paid: Text
    undo { call back(id: id) -> _b: Text }
    say "after the payment"
  } and {
    wait 1m
    stop money
  }
  fail "no"
}
test "whole branch, the payment under way" {
  tool pay takes 2m returns "p1"
  tool back returns "ok"
  run whole(id: "o") as owner
  later 10m
  expect failed "no"
  expect called pay 1 times
  expect called back 1 times
}
// The step alone.
workflow one(id: Text) -> Text {
  parallel {
    call pay(id: id) -> paid: Text
    undo { call back(id: id) -> _b: Text }
    say "after the payment"
  } and {
    wait 1m
    stop paid
  }
  fail "no"
}
test "one step, the payment under way" {
  tool pay takes 2m returns "p1"
  tool back returns "ok"
  run one(id: "o") as owner
  later 10m
  expect failed "no"
  expect called pay 1 times
  expect called back 1 times
}
workflow never(id: Text) -> Text {
  parallel {
    wait 5m
    call pay(id: id) -> paid: Text
    undo { call back(id: id) -> _b: Text }
    say "after the payment"
  } and {
    wait 1m
    stop paid
  }
  fail "no"
}
test "one step, never begun" {
  run never(id: "o") as owner
  later 10m
  expect failed "no"
  expect called pay 0 times
  expect called back 0 times
}
"#,
    );
}

const LIVE: &str = r#"
workflow held(id: Text) -> Text {
  say "paid {id}"
  undo { say "given back {id}" }
  ask clerk -> fine: Text { show: "fine?" }
  return fine
  on cancel { notify owner "{id} let go of" }
}
workflow two(id: Text) -> Text {
  parallel {
    run held(id: id) -> got
    say "never {got}"
  } and { ask clerk -> open_one: Text { show: "?" } }
  and {
    wait 600ms
    if id == "o" { fail "the other one" }
  }
  return got
}
workflow items(id: Text) -> Text {
  for i in ["a", "b", "c"] parallel 3 {
    if i != "b" { run held(id: i) -> got }
    else {
      wait 600ms
      if id == "o" { fail "the other one" }
    }
  }
  return "x"
}
workflow caught(id: Text) -> Text {
  try { run two(id: id) -> _t } on fail { skip }
  ask owner -> last: Text { show: "last?" }
  return last
}
"#;

fn file(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-let-go-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join(format!("{name}.jsonl"));
    at.to_string_lossy().to_string()
}

/// Its lines, as `kind address`, and how the run ended.
fn live(name: &str) -> (Vec<String>, Outcome) {
    let at = file(name);
    let _ = std::fs::remove_file(&at);
    let p = parsed(LIVE);
    let run = Engine::live(&p).journal(&at);
    let out = run.run(Some(name), &json!({"id": "o"}), &json!({}), "owner");
    let lines = std::fs::read_to_string(&at).unwrap();
    let lines = lines.lines().map(|l| {
        let e: Value = serde_json::from_str(l).unwrap();
        let of = |k: &str| e[k].as_str().unwrap_or("").to_string();
        format!("{} {}", of("kind"), of("addr"))
    });
    (lines.collect(), out.unwrap().outcome)
}

fn count(lines: &[String], what: &str) -> usize {
    lines.iter().filter(|l| *l == what).count()
}

#[test]
fn a_real_run_lets_go_of_what_waits() {
    let (lines, out) = live("two");
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    for once in [
        "undo.done 1.1.2",
        "said 1.1.1",
        "said 1.1.3",
        "workflow.cancelled 1.1",
    ] {
        assert_eq!(count(&lines, once), 1, "{once}: {lines:#?}");
    }
    // Undone before what is around it has failed.
    let at = |w: &str| lines.iter().position(|l| l == w).unwrap();
    assert!(
        at("undo.done 1.1.2") < at("workflow.failed 1"),
        "{lines:#?}"
    );

    let (lines, out) = live("items");
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    for once in [
        "undo.done 1.1[0].2",
        "undo.done 1.1[2].2",
        "branch.taken 1[0]",
    ] {
        assert_eq!(count(&lines, once), 1, "{once}: {lines:#?}");
    }
}

/// The run goes on, with nothing left open of what was let go of.
#[test]
fn a_failure_that_is_caught_leaves_no_question_open() {
    let (lines, out) = live("caught");
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    let open = Journal::open(Some(&file("caught")), "", false)
        .unwrap()
        .pending();
    let open: Vec<&str> = open.iter().filter_map(|e| e["path"].as_str()).collect();
    assert_eq!(open, ["caught/last"], "{lines:#?}");
}

/// A `return`, a first one that is enough, a call that failed, a check that
/// does not hold, a no: whatever ends the block.
#[test]
fn however_the_block_is_left() {
    holds(
        r#"
tools look_up {
  url: "http://127.0.0.1:1"
  tool look(id: Text) -> Text "Looks."
}
workflow kept(id: Text) -> Text {
  say "paid {id}"
  undo { say "given back {id}" }
  ask clerk -> fine: Text { show: "fine?" }
  return fine
  on cancel { notify owner "order {id} let go of" }
}
workflow returns(id: Text) -> Text {
  parallel { run kept(id: id) -> got } and {
    wait 1h
    if id == "o" { return "early" }
  }
  return got
}
workflow loop_returns(id: Text) -> Text {
  for i in ["1", "2", "3"] parallel 3 {
    if i == "3" { wait 1h  return "early" }
    run kept(id: i) -> got
  }
  return "x"
}
workflow set_aside(id: Text) -> Text {
  oks = for i in ["1", "2"] parallel 2 isolated as lost {
    parallel { run kept(id: i) -> got } and {
      wait 1h
      if i == "1" { fail "one" }
    }
    yield got
  }
  return "{oks.len} {lost.len}"
}
workflow first_one(id: Text) -> Text {
  oks = for i in ["1", "2"] parallel 2 first 1 {
    if i == "1" { run kept(id: i) -> got  yield got }
    else { wait 1h  yield "2" }
  }
  return oks.join(",")
}
workflow tool_fails(id: Text) -> Text {
  parallel { run kept(id: id) -> got } and { call look(id: id) -> l: Text }
  return "{got} {l}"
}
workflow ensures(id: Text) -> Text {
  parallel { run kept(id: id) -> got } and { wait 1h  ensure id != "o" else "not o" }
  return got
}
workflow rejected(id: Text) -> Text {
  parallel { run kept(id: id) -> got } and { ask owner -> y: Bool { show: "ok?" } }
  return got
}
workflow outer(id: Text) -> Text {
  parallel { run ensures(id: id) -> a } and { run kept(id: "z") -> b }
  return "{a}{b}"
}
test "returns" { run returns(id: "o") as owner  later 2h  expect result == "early"  expect said "given back o"  expect notified owner "order o let go of"  expect event undo.done 1 times }
test "loop returns" { run loop_returns(id: "o") as owner  later 2h  expect result == "early"  expect event undo.done 2 times  expect event workflow.cancelled 2 times }
test "set aside" { run set_aside(id: "o") as owner  later 2h  answer fine with provide "y" as clerk  expect result == "1 1"  expect event undo.done 1 times  expect said "given back 1" }
test "first one" { run first_one(id: "o") as owner  later 2h  expect result == "2"  expect event undo.done 1 times }
test "tool fails" { run tool_fails(id: "o") as owner  tool look fails "404 none"  expect failed "404"  expect event undo.done 1 times  expect notified owner "order o let go of" }
test "rejected" { run rejected(id: "o") as owner  answer y with reject  expect failed "y"  expect event undo.done 1 times  expect notified owner "order o let go of" }
test "ensures" { run ensures(id: "o") as owner  later 2h  expect failed "not o"  expect event undo.done 1 times  expect notified owner "order o let go of" }
test "outer" { run outer(id: "o") as owner  later 2h  expect failed "not o"  expect event undo.done 2 times  expect notified owner "order z let go of" }
"#,
    );
}

#[test]
fn a_time_that_is_over_lets_go_of_all_that_waits() {
    holds(
        r#"
workflow kept(id: Text) -> Text {
  say "paid {id}"
  undo { say "given back {id}" }
  ask clerk -> fine: Text { show: "fine?" }
  return fine
  on cancel { notify owner "order {id} let go of" }
}
workflow alone(id: Text) -> Text {
  x = try within 1h { run kept(id: id) -> got  yield got } on fail { skip }
  say "after"
  return x ?? "late"
}
workflow beside(id: Text) -> Text {
  x = try within 1h {
    parallel { run kept(id: id) -> got } and { ask owner -> w: Text { show: "w?" } }
    yield got
  } on fail { skip }
  say "after"
  return x ?? "late"
}
workflow named(id: Text) -> Text {
  x = try within 1h {
    parallel a_one { run kept(id: id) -> got } and b_one { ask owner -> w: Text { show: "w?" } } and after a_one, b_one { say "both" }
    yield got
  } on fail { skip }
  say "after"
  return x ?? "late"
}
workflow items(id: Text) -> Text {
  x = try within 1h {
    for i in ["1", "2"] parallel 2 { run kept(id: i) -> got }
    yield "ok"
  } on fail { skip }
  say "after"
  return x ?? "late"
}
workflow raced(id: Text) -> Text {
  x = try within 1h {
    got = race { run kept(id: id) -> r  yield r } or { ask owner -> w: Text { show: "w?" }  yield w }
    yield got
  } on fail { skip }
  say "after"
  return x ?? "late"
}
workflow held_run(id: Text) -> Text {
  run beside2(id: id) -> r { within: 1h  on fail { skip } }
  return r ?? "late"
}
workflow beside2(id: Text) -> Text {
  parallel { run kept(id: id) -> got } and { ask owner -> w: Text { show: "w?" } }
  return got
}
test "alone" { run alone(id: "o") as owner  later 2h  expect result == "late"  expect said "given back o"  expect notified owner "order o let go of"  expect event undo.done 1 times }
test "beside" { run beside(id: "o") as owner  later 2h  expect result == "late"  expect said "given back o"  expect notified owner "order o let go of"  expect event undo.done 1 times }
test "named" { run named(id: "o") as owner  later 2h  expect result == "late"  expect said "given back o"  expect notified owner "order o let go of"  expect event undo.done 1 times }
test "items" { run items(id: "o") as owner  later 2h  expect result == "late"  expect said "given back 1"  expect said "given back 2"  expect event undo.done 2 times }
test "raced" { run raced(id: "o") as owner  later 2h  expect result == "late"  expect said "given back o"  expect notified owner "order o let go of"  expect event undo.done 1 times }
test "held_run" { run held_run(id: "o") as owner  later 2h  expect result == "late"  expect said "given back o"  expect notified owner "order o let go of"  expect event undo.done 1 times }
"#,
    );
}
