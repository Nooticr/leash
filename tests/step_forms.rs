//! Steps that leave a workflow early, go on without a tool, wait for a time
//! that is worked out, and play as many items at once as an input says; and
//! what a test can say of the tools that were called.

use leash::Program;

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
    let reports = accepted(src).test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// What the one test of a program says is wrong with it.
#[allow(dead_code)]
fn told(src: &str) -> String {
    let reports = accepted(src).test();
    assert_eq!(reports.len(), 1, "one test:\n{src}");
    reports[0].failures.join("\n")
}

/// `return` ends the workflow where it stands: in an `if`, in a `match`, in a
/// `hold`, and what follows it is not played, nor owed.
#[test]
fn a_return_before_the_end() {
    plays(
        r#"use roles { owner }
lock desk(id: Text)
api shop {
  url: "https://shop.example/v1"
  tool find(id: Text) -> Text? get "/orders/{id}" "Find."
  tool charge(id: Text) -> Text once post "/charges/{id}" "Charge."
}
enum Said { Yes(why: Text)  No }
workflow order(id: Text, big: Bool = false) -> Text {
  access { run: [owner]  decide: [owner] }
  if id == "" { return "no order given" }
  call find(id: id) -> found: Text?
  if found == none {
    say "nothing under {id}"
    return "no such order"
  }
  if big {
    ask owner -> ok: Bool { label: "A big one: go on?" }
    if !ok { return "turned down" }
  }
  let state = if found == "paid" { "paid" } else { "open" }
  match state {
    "paid" => { return "paid already" }
    _ => { say "open" }
  }
  hold desk(id) {
    call charge(id: id) -> done: Text
    if done == "declined" { return "declined" }
  }
  return "charged {found.words}"
}
workflow small(n: Int) -> Text {
  x = if n > 3 { yield n * 2 } else { return "small" }
  if x > 100 { fail "too big" } else { return "{x}" }
}
test "none given" { run order(id: "") as owner  expect done  expect result == "no order given" }
test "none there" { run order(id: "a") as owner  tool find returns none  expect result == "no such order" }
test "paid" { run order(id: "a") as owner  tool find returns "paid"  expect result == "paid already" }
test "declined" { run order(id: "a") as owner  tool find returns "x"  tool charge returns "declined"  expect result == "declined" }
test "charged" { run order(id: "a") as owner  tool find returns "x"  tool charge returns "ok"  expect result == "charged 1" }
test "asked" { run order(id: "a", big: true) as owner  tool find returns "x"  tool charge returns "ok"  answer ok with provide true  expect result == "charged 1" }
test "s" { run small(n: 1)  expect result == "small" }
test "m" { run small(n: 5)  expect result == "10" }
test "no" { run order(id: "a", big: true) as owner  tool find returns "x"  answer ok with provide false  expect result == "turned down" }"#,
    );
}

#[test]
fn a_return_where_it_cannot_be() {
    for (steps, why) in [
        (
            "if n > 1 { return 2 }",
            "can come to its end without a `return`",
        ),
        (
            "if n > 1 { return 2 } else { return 3 }\n  return 4",
            "each side of the `if` ahead of it returns, or fails",
        ),
        (
            "for i in [1, 2] { if i > 1 { return i } }\n  return 4",
            "`return` inside a loop",
        ),
        (
            "a = race { return 1 } or { wait 5s yield 3 }\n  return a",
            "inside a block that others are played beside",
        ),
        (
            "if n > 1 { return \"two\" }\n  return 4",
            "what `w` returns is a Text, where an Int is expected",
        ),
    ] {
        refused(
            &format!("workflow w(n: Int) -> Int {{\n  {steps}\n}}\n"),
            why,
        );
    }
}

/// `call x(...) { on fail ... }`: asked again, waited for, gone on without.
#[test]
fn what_a_call_does_when_its_tool_fails() {
    plays(
        r#"use roles { owner }
api bank {
  url: "http://127.0.0.1:8931"
  tool charge(code: Text) -> Text once post "/c/{code}" "Charge."
  tool look(code: Text) -> Text get "/l/{code}" "Look."
}
main(code: Text = "503") -> Text {
  call charge(code: code) -> r: Text? {
    on fail transient { retry 3 backoff 1s }
    on fail quota { wait 2s retry 1 notify owner "quota: {failure_reason}" skip }
    on fail { notify owner "{failed_tool}: {failure}" skip }
  }
  if r == none { return "not charged" }
  return "charged: {r}"
}
test "down twice, then there" {
  run main()
  tool charge fails "HTTP 503 down" then fails "HTTP 503 down" then returns "ok"
  expect result == "charged: ok"
  expect event call.failed
}
test "down for good: what the plain one says at its end" {
  run main()
  tool charge fails "HTTP 503 down"
  expect result == "not charged"
}
test "refused" {
  run main()
  tool charge fails "HTTP 409 no"
  expect result == "not charged"
}
test "over the quota" {
  run main()
  tool charge fails "HTTP 429 slow"
  expect result == "not charged"
}"#,
    );
}

#[test]
fn what_a_call_cannot_say_of_a_failure() {
    const HEAD: &str = r#"
use roles { owner }
api bank {
  url: "https://b.example"
  tool look(id: Text) -> Text get "/l/{id}" "Look."
}
"#;
    for (says, why) in [
        ("{ on fail { retry 2 skip } }", "make its type `Text?`"),
        (
            "{ on fail { ask owner \"what\" { retry | abort } } }",
            "`ask` is for a task, and no agent makes a `call`",
        ),
        ("{ }", "nothing stands between its braces"),
        (
            "{ retry 3 }",
            "between the braces of `call look` stands how long a call may take",
        ),
        ("{ on fail { } }", "`on fail` says nothing"),
        ("{ on fail { skip retry 2 } }", "is out of place"),
    ] {
        refused(
            &format!(
                "{HEAD}main() -> Text {{\n  call look(id: \"a\") -> x: Text {says}\n  return x\n}}\n"
            ),
            why,
        );
    }
    // What was skipped is `none`, and a text is not.
    refused(
        &format!(
            "{HEAD}main() -> Text {{\n  call look(id: \"a\") -> x: Text? {{ on fail {{ skip }} }}\n  return x\n}}\n"
        ),
        "may be none",
    );
}

/// `wait n * 30s`, `wait until day`: the day is one of the program's zone.
#[test]
fn a_wait_that_is_worked_out() {
    plays(
        r#"zone "America/Los_Angeles"
use roles { owner }

workflow back(n: Int) -> Int {
  wait n * 1s
  wait 1s * n
  wait (n - 5) * 1s
  wait min(2.pow(n), 3) * 1s
  wait 0.5 * 1s
  return n
}

workflow till(day: Text) -> Text {
  wait until day
  return "it is {day}"
}

workflow tomorrow() -> Text {
  let next = today.add_days(1)
  wait until next
  return next
}

workflow fixed() -> Text {
  wait until 2020-01-04
  return "gone by"
}

test "waits" { run back(n: 1) as owner  expect result == 1 }
test "gone by" { run fixed() as owner  expect result == "gone by" }
test "no date" { run till(day: "soon") as owner  expect failed }
test "too long" { run back(n: 100000000) as owner  expect failed }
test "late" { clock "2026-12-23T04:00:00Z" run tomorrow() as owner  later 4h  expect result == "2026-12-23" }
test "a date far off" { clock "2026-12-22T20:00:00Z"  run till(day: "2027-01-04")  as owner later 14d  expect result == "it is 2027-01-04" }"#,
    );
}

#[test]
fn a_wait_that_says_no_time() {
    for (steps, why) in [
        ("wait n", "`wait n` lacks a unit: `wait n * 1s`"),
        ("wait 5", "`wait 5` lacks a unit: `wait 5s`"),
        (
            "wait n + 1 * 1s",
            "put in parentheses: `wait (n + ...) * 1s`",
        ),
        ("wait n * 1s + 5s", "`+` does not go with it"),
        ("wait until n", "is an Int, where a Text is expected"),
        (
            "let t = \"a\"\n  wait t * 1s",
            "is a Text, where a Number is expected",
        ),
        ("let x = n * 30s", "`30s` is a time, and no value"),
        ("wait n * 100d", "up to 90 days"),
    ] {
        refused(
            &format!("workflow w(n: Int) -> Int {{\n  {steps}\n  return n\n}}\n"),
            why,
        );
    }
}

/// `for x in xs parallel n`: the width is worked out as the loop begins.
#[test]
fn a_loop_as_wide_as_an_input_says() {
    plays(
        r#"use roles { owner }

api srv {
  url: "http://srv.invalid"
  tool work(id: Int) -> Text post "/work" "Does one piece of work."
}

workflow window(ids: List<Int>, at_once: Int) -> Int {
  done = for id in ids parallel at_once {
    call work(id: id) -> said: Text
    yield said
  }
  return done.len
}

workflow quick(ids: List<Int>, at_once: Int) -> List<Text> {
  let half = at_once
  some = for id in ids parallel min(half + 1, 8) first 2 {
    call work(id: id) -> said: Text
    yield said
  }
  return some
}

test "three at a time" {
  run window(ids: [1, 2, 3, 4, 5], at_once: 3)
  tool work returns "ok"
  expect result == 5
  expect called work 5 times
}

test "a width of nothing" {
  run window(ids: [1, 2], at_once: 0)
  tool work returns "ok"
  expect failed
}

test "the first two" {
  run quick(ids: [1, 2, 3], at_once: 2)
  tool work returns "ok"
  expect result == ["ok", "ok"]
}"#,
    );
    for (width, why) in [
        ("s", "is a Text, where an Int is expected"),
        ("zz", "`zz` is read before anything produces it"),
        ("0", "`parallel` needs a count of at least 1"),
        (
            "",
            "`parallel` is followed by how many items are played at once",
        ),
    ] {
        refused(
            &format!(
                "workflow w(s: Text) -> Int {{\n  a = for i in [1, 2] parallel {width} {{ yield i }}\n  return a.len\n}}\n"
            ),
            why,
        );
    }
}

const SHOP: &str = r#"
api shop {
  url: "https://shop.example"
  tool find(id: Text) -> Text get "/o/{id}" "Find."
  tool charge(id: Text, cents: Int) -> Text post "/c" "Charge."
}
main() -> Text {
  call find(id: "a1") -> one: Text
  call charge(id: "a1", cents: 500) -> two: Text
  call charge(id: "a2", cents: 700) -> three: Text
  return one + two + three
}
"#;

/// What a test says of the tools that were called: with what, how often, in
/// which order; and what it answers when that is not so.
#[test]
fn the_tools_a_test_expects() {
    let with = |expects: &str| {
        format!("{SHOP}\ntest \"t\" {{\n  run main()\n  tool find returns \"f\"\n  tool charge returns \"c\"\n  {expects}\n}}\n")
    };
    for good in [
        "expect called find",
        "expect called charge(cents: 700)",
        "expect called charge(id: \"a1\", cents: 500) then charge(id: \"a2\")",
        "expect called find then charge then charge",
        "expect called charge 2 times",
        "expect called charge(id: \"a2\") 1 time",
        "expect !called charge(id: \"a3\")",
        "expect called charge(id: \"a3\") 0 times",
    ] {
        assert_eq!(told(&with(good)), "", "{good}");
    }
    for (bad, why) in [
        (
            "expect called charge(cents: 5)",
            "`charge(cents: 5)` was never called (called: find",
        ),
        (
            "expect called charge then find",
            "`find` was not called after `charge`",
        ),
        (
            "expect called charge 3 times",
            "`charge` was called 2 times, and not 3 times",
        ),
        ("expect !called find", "`find` was called once"),
    ] {
        let said = told(&with(bad));
        assert!(said.contains(why), "{bad}: {said}");
    }
    for (bad, why) in [
        ("expect called fnd", "no tool or handler of that name"),
        ("expect called shop.find", "named without its set, `find`"),
        (
            "expect called charge(cent: 5)",
            "`charge` has no input `cent`",
        ),
        ("expect called main", "is a workflow, and no tool"),
    ] {
        refused(&with(bad), why);
    }
}
