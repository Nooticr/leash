//! What is undone while the workflow goes on: by a branch that a `stop` or a
//! `while` ends, by the ways of a `race` and the items of a `first` that came too
//! late, beside a branch that returns, and by a `try` or an item that fails.
//! Wherever the run is killed, and in whatever order it is played. An `undo`
//! that needs a time, another try or a lock gets it, though nobody comes back
//! for what was stopped.

use leash::Program;

const HEAD: &str = r#"
use roles { owner, clerk }
tools t {
  url: "http://127.0.0.1:1"
  tool book(id: Text) -> Text once "Books."
  tool free(id: Text) -> Text once "Frees."
  tool price(id: Text) -> Int once "The price."
}
"#;

/// Every test of a program passes: plainly, wherever its run is killed, and
/// in other orders.
fn holds(src: &str) {
    let src = format!("{HEAD}{src}");
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        let why = r.failures.join("\n");
        assert!(r.failures.is_empty(), "{}:\n{why}", r.name);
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
fn those_that_come_too_late_are_undone() {
    holds(
        r##"
notes desk { taken: Int = 0 }
// Two hotels are asked at once: the one that is slower is let go of.
workflow hotels() -> Text {
  h = race {
    call book(id: "a") -> a: Text
    undo { call free(id: "a")  say "a: {failure_reason}, {stopped}" }
    note desk.taken += 1  undo
    wait 1h
    yield a
  } or {
    call book(id: "b") -> b: Text
    undo { call free(id: "b")  say "b: {failure_reason}" }
    note desk.taken += 10  undo
    wait 2h
    yield b
  }
  return "{h} {desk.taken}"
}
workflow then_fails() -> Text {
  h2 = race {
    call book(id: "a") -> a: Text  undo { call free(id: "a") }  wait 1h  yield a
  } or {
    call book(id: "b") -> b: Text  undo { call free(id: "b") }  wait 2h  yield b
  }
  fail "no card"
}
workflow cheapest(ids: List<Text>) -> Text {
  got = for id in ids parallel 4 first 1 {
    call book(id: id) -> r: Text
    undo { call free(id: id) }
    call price(id: id) -> p: Int
    if p < 101 { wait p * 1s  yield "{id} {p}" }
  }
  return "{got}"
}
workflow aside() -> Text {
  x = race isolated as lost {
    call book(id: "a") -> a: Text  undo { call free(id: "a")  say "a: {failure_reason}, {stopped}" }  fail "a is shut"
  } or {
    call book(id: "b") -> b: Text  undo { call free(id: "b") }  wait 2h  yield b
  } or {
    call book(id: "c") -> c: Text  undo { call free(id: "c")  say "c: {failure_reason}" }  wait 3h  yield c
  }
  return "{x} {lost.len}"
}
workflow left(ok: Bool) -> Text {
  parallel one {
    call book(id: "a") -> a: Text  undo { call free(id: "a")  say "a: {failure_reason}" }  wait 3h
  } and two {
    call book(id: "b") -> b: Text  undo { call free(id: "b") }
  } and {
    wait 1h
    if ok { return "enough" }
  }
  return "all"
}
workflow left_loop(ids: List<Text>) -> Text {
  for id in ids parallel 4 {
    call book(id: id) -> r: Text
    undo { call free(id: id)  say "{id}: {failure_reason}" }
    if id == "b" { wait 1h  return "b it is" }
    if id == "c" { wait 3h }
  }
  return "none"
}
test "the slower way of a race" {
  run hotels() as owner
  tool book returns "B"  tool free returns "F"
  later 3h
  expect called free(id: "b") 1 times
  expect called free(id: "a") 0 times
  expect said "b: the race is over"
  expect result == "B 1"
}
test "and what the winner did is undone where the workflow fails" {
  run then_fails() as owner
  tool book returns "B"  tool free returns "F"
  later 3h
  expect called free(id: "b") 1 times
  expect called free(id: "a") 1 times
  expect called free(id: "b") then free(id: "a")
  expect failed "no card"
}
test "the first of a loop: one that ended with nothing stands" {
  run cheapest(ids: ["a", "b", "c"]) as owner
  tool book returns "B"  tool free returns "F"
  tool price when id == "a" returns 500  tool price when id == "b" returns 5  tool price when id == "c" returns 90
  later 1h
  expect called free(id: "a") 0 times
  expect called free(id: "b") 0 times
  expect called free(id: "c") 1 times
}
test "a way that fails is set aside, and undone" {
  run aside() as owner
  tool book returns "B"  tool free returns "F"
  later 5h
  expect called free(id: "a") 1 times
  expect called free(id: "b") 0 times
  expect called free(id: "c") 1 times
  expect said "a: a is shut, false"
  expect said "c: the race is over"
  expect result == "B 1"
}
test "a branch returns" {
  run left(ok: true) as owner
  tool book returns "B"  tool free returns "F"
  later 5h
  expect called free(id: "a") 1 times
  expect called free(id: "b") 0 times
  expect said "a: the workflow has returned"
  expect result == "enough"
}
test "none does" {
  run left(ok: false) as owner
  tool book returns "B"  tool free returns "F"
  later 5h
  expect !called free
  expect result == "all"
}
test "an item returns" {
  run left_loop(ids: ["a", "b", "c"]) as owner
  tool book returns "B"  tool free returns "F"
  later 5h
  expect called free(id: "a") 0 times
  expect called free(id: "b") 0 times
  expect called free(id: "c") 1 times
  expect said "c: the workflow has returned"
  expect result == "b it is"
}
test "one that cannot be put right" {
  run hotels() as owner
  tool book returns "B"  tool free fails "500 no"
  later 3h
  expect notified owner "a way of a `race` of `hotels` was stopped, and what it had done could not all be put right"
  expect result == "B 1"
}
test "the run is cancelled meanwhile" {
  run hotels() as owner
  tool book returns "B"  tool free returns "F"
  later 10m
  cancel as owner "enough"
  expect called free(id: "a") 1 times
  expect called free(id: "b") 1 times
  expect desk.taken == 0
  expect cancelled
}
"##,
    );
}

#[test]
fn a_lock_that_another_part_of_the_run_holds_is_waited_for() {
    holds(
        r#"
lock desk
workflow booked(id: Text) -> Text {
  on cancel { notify owner "stopped: {failure_reason}" }
  call book(id: id) -> r: Text
  undo { hold desk { call free(id: id) } }
  wait 5d
  return r
}
workflow at_desk(id: Text) -> Text {
  on cancel { notify owner "desk stopped: {failure_reason}" }
  hold desk within 9d { ask clerk -> hh: Text { label: "hh?" show: "x" }  say "desk done" }
  return id
}
main(how: Text) {
  if how == "stop" {
    parallel left { run booked(id: "u") -> i }
    and { run at_desk(id: "d") -> d }
    and { wait 2s  stop left  say "stopped" }
  }
  if how == "race" {
    race { run booked(id: "u") -> i1 } or { run at_desk(id: "d") -> d1 } or { wait 2s }
  }
  if how == "fail" {
    try {
      parallel { run booked(id: "u") -> i2 } and { run at_desk(id: "d") -> d2 } and { wait 2s  fail "bad" }
    } on fail { skip }
  }
  if how == "plain" {
    parallel { run booked(id: "u") -> i3 } and { run at_desk(id: "d") -> d3 }
  }
  if how == "loop" {
    for x in ["a", "b", "c"] parallel 3 {
      if x == "a" { run booked(id: "u") -> i4 }
      if x == "b" { run at_desk(id: "d") -> d4 }
      if x == "c" { wait 2s  fail "bad" }
    }
  }
  return "ok"
}
test "stop: the desk is let go of when the clerk answers" {
  run main(how: "stop") as owner
  tool book returns "B"  tool free returns "F"
  later 10m
  answer hh with provide "yes" as clerk
  expect called free 1 times
  expect said "desk done"
  expect !notified owner "could not all be put right"
  expect result == "ok"
}
test "stop: nobody lets go of the desk in time" {
  run main(how: "stop") as owner
  tool book returns "B"  tool free returns "F"
  later 2h
  expect called free 0 times
  expect notified owner "not had within 1h"
  answer hh with provide "yes" as clerk
  expect result == "ok"
}
test "race: what held it is wound up too" {
  run main(how: "race") as owner
  tool book returns "B"  tool free returns "F"
  later 1m
  expect called free 1 times
  expect !notified owner "could not all be put right"
  expect result == "ok"
}
test "one of them fails" {
  run main(how: "fail") as owner
  tool book returns "B"  tool free returns "F"
  later 1m
  expect called free 1 times
  expect !notified owner "could not all be put right"
  expect result == "ok"
}
test "the run is cancelled" {
  run main(how: "plain") as owner
  tool book returns "B"  tool free returns "F"
  later 1m
  cancel as owner "enough"
  expect called free 1 times
  expect !notified owner "could not all be put right"
  expect cancelled
}
test "the run is cancelled while another run has the desk" {
  run booked(id: "u") as owner
  given desk held
  tool book returns "B"  tool free returns "F"
  later 1m
  cancel as owner "enough"
  expect called free 0 times
  later 2h
  expect notified owner "not had within 1h"
  expect cancelled
}
test "an item fails" {
  run main(how: "loop") as owner
  tool book returns "B"  tool free returns "F"
  later 1m
  expect called free 1 times
  expect !notified owner "could not all be put right"
  expect failed "bad"
}
"#,
    );
}

/// Two in a row both have a first try and a first item: what was undone of the
/// one says nothing of the other.
#[test]
fn one_after_the_other_each_undoes_its_own() {
    holds(
        r#"
workflow tries() -> Text {
  a = try {
    call book(id: "1") -> r: Text
    undo { call free(id: "1")  say "first: {failure_reason}" }
    if r == "B" { fail "one" }
    yield r
  } on fail { skip }
  b = try {
    call book(id: "2") -> r2: Text
    undo { call free(id: "2")  say "second: {failure_reason}" }
    yield r2
  } on fail { skip }
  c = try {
    call book(id: "3") -> r3: Text
    undo { call free(id: "3")  say "third: {failure_reason}" }
    if r3 == "B" { fail "three" }
    yield r3
  } on fail { skip }
  return "{a ?? "-"} {b ?? "-"} {c ?? "-"}"
}
main() {
  for x in ["a", "b"] isolated as lost {
    call book(id: "1{x}") -> r: Text
    undo { call free(id: "1{x}")  say "first {failure_reason}" }
    if x == "a" { fail "bad one" }
  }
  for y in ["a", "b"] isolated as lost2 {
    call book(id: "2{y}") -> r2: Text
    undo { call free(id: "2{y}")  say "second {failure_reason}" }
    if y == "a" { fail "bad two" }
  }
  for z in ["a", "b"] parallel 2 isolated as lost3 {
    call book(id: "3{z}") -> r3: Text
    undo { call free(id: "3{z}") }
    if z == "b" { fail "bad three" }
  }
  let all = [lost, lost2, lost3].flatten
  return all.map((n, why) => "{n} {why}").join(", ")
}
test "tries" {
  run tries() as owner
  tool book returns "B"  tool free returns "F"
  expect called free(id: "1") 1 times
  expect called book(id: "2") 1 times
  expect !called free(id: "2")
  expect called free(id: "3") 1 times
  expect said "first: one"
  expect said "third: three"
  expect result == "- B -"
}
test "loops" {
  run main() as owner
  tool book returns "B"  tool free returns "F"
  expect called free(id: "1a") 1 times
  expect called free(id: "2a") 1 times
  expect called free(id: "3b") 1 times
  expect called free 3 times
  expect called book 6 times
  expect said "second bad two"
  expect result == "1 bad one, 1 bad two, 2 bad three"
}
"#,
    );
}

/// What was done straight in a branch that is stopped is put right when it is
/// stopped, not when the workflow ends badly, if ever it does.
#[test]
fn a_branch_that_is_stopped_is_undone_at_once() {
    holds(
        r##"
notes log { n: Int = 0 }
main(how: Text) {
  if how == "stop" {
    parallel a { note log.n += 1  undo  say "booked"  undo { say "freed: {failure_reason}" }  wait 5d }
    and { wait 1s  stop a  wait 1h  say "went on with {log.n}" }
    say "log {log.n}"
  }
  if how == "while" {
    parallel b { wait 1s }
    and w while b { note log.n += 1  undo  say "booked"  undo { say "freed: {failure_reason}" }  wait 5d }
  }
  if how == "within" {
    z = try within 1s { note log.n += 1  undo  say "booked"  undo { say "freed: {failure_reason}" }  wait 5d  yield "a" } on fail { skip }
  }
  return "ok"
}
workflow left(end_bad: Bool) -> Text {
  parallel left {
    call book(id: "one") -> l: Text
    undo { call free(id: "one")  say "one: {stopped}" }
    ask owner -> l2: Text { label: "l2?" show: "x" }
  } and {
    ask owner -> go: Text { label: "go?" show: "x" }
    stop left
    ask owner -> go2: Text { label: "go2?" show: "x" }
  }
  if end_bad { fail "bad end" }
  return "ok {l ?? "-"} {l2 ?? "-"}"
}
workflow step(end_bad: Bool) -> Text {
  parallel {
    call book(id: "one") -> l3: Text
    undo { call free(id: "one") }
    say "after {l3 ?? "none"}"
  } and {
    ask owner -> go3: Text { label: "go?" show: "x" }
    stop l3
    wait 3h
  }
  if end_bad { fail "bad end" }
  return "ok {l3 ?? "-"}"
}
test "stop" {
  run main(how: "stop") as owner
  later 2h
  expect said "freed: another branch stopped it"
  expect said "log 0"
  expect result == "ok"
}
test "while" { run main(how: "while") as owner  later 1m  expect said "freed"  expect log.n == 0  expect result == "ok" }
test "within" { run main(how: "within") as owner  later 5s  expect said "freed: it was not done within 1s"  expect log.n == 0  expect result == "ok" }
test "and the workflow ends well" {
  run left(end_bad: false) as owner
  tool book returns "B"  tool free returns "F"
  answer go with provide "x"
  answer go2 with provide "x"
  expect called free(id: "one") 1 times
  expect said "one: true"
  expect result == "ok - -"
}
test "or badly: not undone twice" {
  run left(end_bad: true) as owner
  tool book returns "B"  tool free returns "F"
  answer go with provide "x"
  answer go2 with provide "x"
  expect called free(id: "one") 1 times
  expect failed "bad end"
}
test "or is cancelled" {
  run left(end_bad: true) as owner
  tool book returns "B"  tool free returns "F"
  answer go with provide "x"
  cancel as owner
  expect called free(id: "one") 1 times
  expect cancelled
}
test "it cannot be put right: somebody is told" {
  run left(end_bad: false) as owner
  tool book returns "B"  tool free fails "500 no"
  answer go with provide "x"
  answer go2 with provide "x"
  expect notified owner "a branch, `left`, of `left` was stopped, and what it had done could not all be put right"
  expect result == "ok - -"
}
test "a step that had ended stands" {
  run step(end_bad: false) as owner
  tool book returns "B"
  answer go3 with provide "x"
  later 4h
  expect !called free
  expect result == "ok B"
}
test "one that was under way is undone" {
  run step(end_bad: false) as owner
  tool book takes 1h returns "B"  tool free returns "F"
  answer go3 with provide "x"
  later 4h
  expect called book then free
  expect called free 1 times
  expect said "after none"
  expect result == "ok -"
}
test "and once, where the workflow fails after it" {
  run step(end_bad: true) as owner
  tool book takes 1h returns "B"  tool free returns "F"
  answer go3 with provide "x"
  later 4h
  expect called free 1 times
  expect failed "bad end"
}
"##,
    );
}

/// The ways in which a workflow that waits can be given up by the one that
/// began it.
const GIVEN_UP: &[(&str, &str)] = &[
    (
        "a branch fails",
        r#"z = try { parallel { run job(id: "a") -> i } and { wait 1s  fail "no" } yield "x" } on fail { skip }"#,
    ),
    (
        "a call beside it fails",
        r#"z = try { parallel { run job(id: "a") -> i } and { wait 1s  call price(id: "b") -> p: Int } yield "x" } on fail { skip }"#,
    ),
    (
        "an item fails",
        r#"z = try { for k in ["a", "b"] parallel 2 { if k == "a" { run job(id: "a") -> i } else { wait 1s  fail "no" } } yield "x" } on fail { skip }"#,
    ),
    (
        "a breaker trips",
        r#"z = try { for k in ["a", "b"] parallel 2 isolated as _l trip 1 { if k == "a" { run job(id: "a") -> i } else { wait 1s  fail "no" } } yield "x" } on fail { skip }"#,
    ),
    (
        "a way fails",
        r#"z = try { race { run job(id: "a") -> i } or { wait 1s  fail "no" } yield "x" } on fail { skip }"#,
    ),
    (
        "another way wins",
        r#"race isolated as _q { run job(id: "a") -> i } or { wait 1s }"#,
    ),
    (
        "another item is first",
        r#"y = for k in ["a", "b"] parallel 2 first 1 { if k == "a" { run job(id: "a") -> i  yield i } else { wait 1s  yield "b" } }"#,
    ),
    (
        "a stop",
        r#"parallel p { run job(id: "a") -> i } and { wait 1s  stop p }"#,
    ),
    (
        "a while",
        r#"parallel w { wait 1s } and v while w { run job(id: "a") -> i }"#,
    ),
    (
        "a try's time",
        r#"z = try within 2s { run job(id: "a") -> i  yield "x" } on fail { skip }"#,
    ),
    (
        "a run's time",
        r#"run job(id: "a") -> i { within: 2s  on fail { skip } }"#,
    ),
    (
        "what follows so many fails",
        r#"z = try { for k in ["a", "b"] parallel 2 { if k == "a" { run job(id: "a") -> i  yield i } else { wait 1s  yield "b" } } once 1 { fail "no" } yield "x" } on fail { skip }"#,
    ),
    (
        "a breaker deeper in",
        r#"z = try { parallel { for k in ["a", "b"] parallel 2 isolated as _l trip 1 { if k == "a" { run job(id: "a") -> i } else { wait 1s  fail "no" } } } and { wait 4d } yield "x" } on fail { skip }"#,
    ),
    ("a return", r#"run early() -> e"#),
];

fn given_up(undo: &str, told: &str) -> String {
    let mut src = format!(
        r#"
notes log {{ n: Int = 0 }}
lock desk guards log
workflow job(id: Text) -> Text {{
  on cancel {{ notify owner "cancel {{id}}" }}
  on error {{ notify owner "error {{id}}" }}
  on finalize {{ notify owner "final {{id}}" }}
  call book(id: id) -> r: Text
  undo {{ {undo} }}
  hold desk {{ note log.n += 1  undo }}
  wait 5d
  return "x"
}}
workflow early() -> Text {{ parallel {{ run job(id: "a") -> i }} and {{ wait 1s  return "early" }} }}
"#
    );
    for (n, (name, steps)) in GIVEN_UP.iter().enumerate() {
        src += &format!(
            r#"workflow w{n}() -> Text {{ {steps}  say "after"  wait 1s  return "ok" }}
test "{name}" {{
  run w{n}() as owner
  tool book returns "B"  tool price fails "400 no"  {told}
  expect called book 1 times
  expect log.n == 0
  expect notified owner "cancel a" 1 times
  expect notified owner "final a" 1 times
  expect !notified owner "error a"
  expect !notified owner "could not all be put right"
  expect said "after"
  expect result == "ok"
}}
"#
        );
    }
    src
}

/// Its own `undo`, `on cancel` and `on finalize`, each once, whoever gave it
/// up; and never `on error`, however often the run is taken up again.
#[test]
fn a_workflow_that_is_given_up_ends_as_a_cancelled_one() {
    holds(&given_up(
        "call free(id: id)",
        r#"tool free returns "F"  expect called free 1 times"#,
    ));
}

/// The time it was given is over: its `undo` has its own.
#[test]
fn an_undo_has_all_the_time_it_takes() {
    holds(&given_up(
        "call free(id: id)",
        r#"tool free takes 1h returns "F"  later 5h  expect called free 1 times"#,
    ));
    holds(&given_up(
        "call free(id: id) { on fail transient { retry 3 backoff 2h } }",
        r#"tool free fails "503 busy" then returns "F"  later 9h  expect called free 1 times"#,
    ));
    holds(&given_up(
        "wait 1h  call free(id: id)",
        r#"tool free returns "F"  later 5h  expect called free 1 times"#,
    ));
}

/// What fails under a lock is put right before the lock is let go of; what is
/// put back after it takes the lock again.
#[test]
fn what_a_lock_guards_is_put_back_under_it() {
    holds(
        r##"
type Guest { who: Text, visits: Int }
memory guests: Guest by who
notes hotel { rooms: Int = 1, seen: Text = "" }
lock desk guards hotel
lock guest(who: Text) guards guests
// What fails under the lock is put right before anybody else has it.
workflow room(who: Text) -> Text {
  if who == "bo" { wait 1s }
  hold desk {
    if hotel.rooms == 0 { return "no room for {who}" }
    note hotel.rooms -= 1
    undo
    undo { call free(id: who)  hold desk { note hotel.seen = "{hotel.seen}{who} left at {hotel.rooms}, " } }
    if who == "ana" { wait 2s  fail "the card of ana was refused" }
  }
  return "{who} has a room"
}
// It fails after the lock was let go of: it is asked for again.
workflow later_on(who: Text) -> Text {
  hold desk { note hotel.rooms -= 1  undo }
  hold guest(who) { remember guests(who) { visits: 5 }  undo }
  wait 1h
  fail "no card"
}
workflow long(who: Text) -> Text {
  hold desk { note hotel.rooms -= 1  undo }
  wait 3h
  return who
}
workflow keeps(t: Text) -> Text {
  wait 10m
  hold desk { wait 55m }
  return t
}
main(how: Text) -> List<Text> {
  if how == "together" {
    all = for who in ["ana", "bo"] parallel 2 isolated as _lost { run room(who) -> r  yield r }
    return all
  }
  if how == "later" {
    y = try { run later_on("ana") -> r2  yield r2 } on fail { skip }
    n = hold guest("ana") shared { recall guests("ana") -> g  yield g?.visits ?? 0 }
    return ["{y ?? "-"} {n}"]
  }
  if how == "busy" {
    parallel {
      z = try within 1h { run long("ana") -> r3  yield r3 } on fail { skip }
    } and { run keeps("k") -> k }
    return ["{z ?? "-"}"]
  }
  return []
}
test "ana's card is refused, so bo has the room" {
  run main(how: "together") as owner
  tool free returns "F"
  expect result == ["bo has a room"]
  expect hotel.seen == "ana left at 0, "
  expect hotel.rooms == 0
}
test "the lock was let go of" {
  run main(how: "later") as owner
  later 2h
  expect hotel.rooms == 1
  expect result == ["- 0"]
}
test "and somebody else has it then" {
  run main(how: "busy") as owner
  later 20h
  expect hotel.rooms == 1
  expect !notified owner "could not all be put right"
  expect result == ["-"]
}
test "another run has it, for good" {
  run later_on(who: "ana") as owner
  given desk held
  later 30h
  expect failed "not had within 1h"
}
test "cancelled under the lock" {
  run keeps(t: "k") as owner
  later 1h
  cancel as owner
  expect cancelled
}
"##,
    );
    let src = "notes hotel { rooms: Int = 1 }\nlock desk guards hotel\nmain() { hold desk { note hotel.rooms -= 1  undo { note hotel.rooms += 1 } }  return \"x\" }";
    let errs = Program::parse(src).err().expect("refused").join("\n");
    assert!(
        errs.contains("take the lock in it, `undo { hold desk { ... } }`, or write `undo` alone"),
        "{errs}"
    );
}

/// A run cut short while it undoes does not play its steps again, and knows
/// what they wrote all the same.
#[test]
fn an_undo_reads_the_notes_as_they_are_after_a_crash() {
    holds(
        r##"
notes hotel { rooms: Int = 5, seen: Text = "" }
main() {
  note hotel.rooms -= 1
  undo { call free(id: "a")  note hotel.seen = "{hotel.seen}{hotel.rooms} " }
  note hotel.rooms -= 1
  undo { call free(id: "b")  note hotel.seen = "{hotel.seen}{hotel.rooms} " }
  fail "no"
}
test "an undo reads the notes as they are" {
  run main() as owner
  tool free returns "F"
  expect hotel.seen == "3 3 "
  expect failed "no"
}
"##,
    );
}

/// A call that is out as its work is given up is let finish, and its `undo`
/// then puts right what it did: also of a tool that says nothing of itself,
/// for what has an `undo` does something.
#[test]
fn a_call_that_is_undone_is_let_finish() {
    for says in ["once", ""] {
        let src = format!(
            r##"
use roles {{ owner }}
tools t {{
  url: "http://127.0.0.1:1"
  tool book(id: Text) -> Text {says} "Books."
  tool free(id: Text) -> Text once "Frees."
}}
{WAYS}"##
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
        for r in p.test() {
            assert!(r.failures.is_empty(), "{says} {}: {:?}", r.name, r.failures);
        }
    }
}

const WAYS: &str = r##"
main(how: Text) {
  if how == "race" { race { call book(id: "a") -> _b: Text  undo { call free(id: "a") }  wait 3d } or { wait 1h } }
  if how == "bare race" { race { call book(id: "a") -> _b0: Text  undo { call free(id: "a") } } or { wait 1h } }
  if how == "stop" { parallel l { call book(id: "a") -> _b2: Text  undo { call free(id: "a") }  wait 3d } and { wait 1h  stop l } }
  if how == "first" { _w = for x in ["a", "b"] parallel 2 first 1 { if x == "b" { wait 1h  yield x }  if x == "a" { call book(id: x) -> _b4: Text  undo { call free(id: x) }  wait 3d } } }
  if how == "return" { run leaves() -> _r }
  if how == "beside a failure" { _v = try { parallel { call book(id: "a") -> _b5: Text  undo { call free(id: "a") }  wait 3d } and { wait 1h  fail "no" }  yield "x" } on fail { skip } }
  if how == "a run" { race { run books() -> _q } or { wait 1h } }
  wait 5h
  return "x"
}
workflow books() -> Text { call book(id: "a") -> b: Text  undo { call free(id: "a") }  wait 3d  return b }
workflow leaves() -> Text { parallel { call book(id: "a") -> _b6: Text  undo { call free(id: "a") }  wait 3d } and { wait 1h  if 1 == 1 { return "left" } }  return "y" }
test "race" { run main(how: "race") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
test "bare race" { run main(how: "bare race") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
test "stop" { run main(how: "stop") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
test "first" { run main(how: "first") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
test "return" { run main(how: "return") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
test "beside a failure" { run main(how: "beside a failure") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
test "a run" { run main(how: "a run") as owner  tool book takes 2h returns "B"  tool free returns "F"  later 30h  expect called book 1 times  expect called free 1 times  expect result == "x" }
"##;
