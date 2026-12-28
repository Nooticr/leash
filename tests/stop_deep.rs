//! `stop exam, letter`: a step, or a branch, somewhere inside another branch
//! of the `parallel`: in the middle of a sequence, in a loop, in an `if`, in a
//! `parallel` of its own. Wherever each run is killed, it holds all the same.

use leash::Program;

const HEAD: &str = r#"
use roles { owner, doctor, clerk, buyer }
signal cancelled: Order
type Order { id: Text }
tools shop {
  url: "http://127.0.0.1:1"
  tool pay(id: Text) -> Text once "Pays the order."
  tool back(id: Text) -> Text once "Gives the money back."
  tool look(what: Text) -> Text "What there is of it."
}
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
lock desk
notes room { left: Int = 0 }
"#;

fn parsed(src: &str) -> Program {
    let src = format!("{HEAD}{src}");
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

/// Every test of a program passes, and so it does wherever its run is killed.
fn holds(src: &str) {
    let p = parsed(src);
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        let why = r.failures.join("\n");
        assert!(r.failures.is_empty(), "test \"{}\":\n{why}\n{src}", r.name);
    }
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        if let Some(b) = c.broken.first() {
            let when = if b.before { "before" } else { "after" };
            let why = b.failures.join("\n");
            panic!(
                "{}: {} of {} crashes; killed {when} line {}, {}:\n{why}\n{src}",
                c.name,
                c.broken.len(),
                c.played,
                b.at,
                b.line
            );
        }
    });
}

fn refused(src: &str, why: &str) {
    match Program::parse(&format!("{HEAD}{src}")) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}\n{src}",
            errs.join("\n")
        ),
    }
}

/// The region of the published pattern: tasks taken out of the middle of two
/// lines of work, whose other tasks go on.
#[test]
fn steps_in_the_middle_of_other_lines_of_work_are_stopped() {
    holds(
        r#"
workflow claim(id: Text) -> Text {
  parallel {
    call look(what: "photos of {id}") -> pictures: Text
    ask doctor -> exam: Text { show: "The exam of {id}" }
    call pay(id: id) -> blood: Text
    say "medical line over"
  } and {
    for part in ["door", "hood"] {
      ask clerk -> looked: Text { show: "Look at the {part}" }
      say "{part}: {looked ?? "not looked at"}"
    }
  } and {
    wait for signal cancelled where t.id == id timeout 2d -> t
    if t != none { stop exam, blood, looked }
  }
  return "{pictures}, {exam ?? "no exam"}, {blood ?? "no blood"}"
}
test "nothing is taken back" {
  tool look returns "2 photos"
  tool pay returns "ok"
  answer exam with provide "fine" as doctor
  answer looked with provide "scratched" as clerk
  answer looked with provide "bent" as clerk
  run claim(id: "c1") as owner
  later 2d
  expect result == "2 photos, fine, ok"
  expect event branch.stopped 0 times
}
test "it is taken back while the exam waits" {
  tool look returns "2 photos"
  run claim(id: "c1") as owner
  signal cancelled({ id: "c1" })
  expect result == "2 photos, no exam, no blood"
  expect called pay 0 times
  expect event stop.said 1 times
  expect event branch.stopped 4 times
  expect said "hood: not looked at"
}
test "what had ended by then stands as it is" {
  tool look returns "2 photos"
  tool pay returns "ok"
  answer exam with provide "fine" as doctor
  answer looked with provide "scratched" as clerk
  run claim(id: "c1") as owner
  signal cancelled({ id: "c1" })
  expect result == "2 photos, fine, ok"
  expect said "door: scratched"
  expect said "hood: not looked at"
  expect event branch.stopped 1 times
}
"#,
    );
}

/// A workflow under way is walked back, a task is not begun, a branch of a
/// `parallel` of its own ends while the one beside it goes on, and so do the
/// items of a loop, each without the step that was meant.
#[test]
fn a_workflow_a_task_and_a_nested_branch_are_stopped() {
    holds(
        r#"
workflow payment(id: Text) -> Text {
  call pay(id: id) -> paid: Text
  undo { call back(id: id) -> _b: Text }
  ask buyer -> seen: Text { show: "Is the money of {id} there?" }
  return paid
}
workflow order(id: Text, skus: List<Text>) -> Text {
  parallel deal {
    run payment(id: id) -> money
    task letter -> note: Text {
      by: writer
      goal: "Write to the customer of {id}."
      ensure note.contains(id)
    }
    parallel pack { ask clerk -> packed: Text { show: "Pack {id}" } }
    and wrap { ask clerk -> wrapped: Text { show: "Wrap {id}" } }
    say "deal over"
  } and counts {
    all = for s in skus parallel 3 {
      call look(what: s) -> there: Text
      ask clerk -> counted: Text { show: "Count {s}: {there}" }
      yield "{s}={counted ?? "?"}"
    }
  } and watch while deal, counts {
    wait for signal cancelled where c.id == id -> c
    stop money, letter, pack, counted
  }
  return "{money ?? "unpaid"}; {note ?? "no letter"}; {packed ?? "unpacked"}; {wrapped}; {all.join(",")}"
}
test "all of it" {
  tool pay returns "p1"
  tool look returns "3"
  answer seen with provide "yes" as buyer
  task letter returns "Dear customer of o1"
  answer packed with provide "in a box" as clerk
  answer wrapped with provide "in paper" as clerk
  answer counted with provide "three" as clerk
  answer counted with provide "four" as clerk
  run order(id: "o1", skus: ["a", "b"]) as owner
  expect result == "p1; Dear customer of o1; in a box; in paper; a=three,b=four"
  expect event branch.stopped 1 times
}
test "called off while the money is looked for" {
  tool pay returns "p1"
  tool back returns "ok"
  tool look returns "3"
  run order(id: "o1", skus: ["a", "b"]) as owner
  signal cancelled({ id: "o1" })
  answer wrapped with provide "in paper" as clerk
  expect result == "unpaid; no letter; unpacked; in paper; a=?,b=?"
  expect called back 1 times
}
"#,
    );
}

/// Steps that begin at once are lines of work of one step each; a lock is let
/// go of; a loop goes on without the step, and ends by its own rule.
#[test]
fn steps_that_begin_at_once_a_lock_and_a_loop() {
    holds(
        r#"
workflow a() -> Text {
  parallel {
    ask clerk -> x: Text { show: "x?" }
    ask clerk -> y: Text { show: "y?" }
    for i in [1, 2] {
      if i == 2 { stop x }
    }
  }
  return "{x ?? "-"} {y}"
}
test "steps that begin at once" {
  run a() as owner
  answer y with provide "Y" as clerk
  expect result == "- Y"
}
workflow b() -> Text {
  parallel {
    kept = hold desk {
      note room.left = 1
      ask clerk -> held: Text { show: "held?" }
      yield held
    }
    let after_it = kept ?? "let go"
  } and {
    ask clerk -> go_on: Text { show: "stop it?" }
    stop kept
  }
  hold desk { note room.left = 2 }
  return "{after_it} {room.left}"
}
test "a lock is let go of" {
  run b() as owner
  answer go_on with provide "yes" as clerk
  expect result == "let go 2"
}
workflow c() -> Text {
  parallel {
    repeat up to 5 until (done ?? "yes") == "yes" {
      ask clerk -> done: Text { show: "done?" }
    }
    rounds = repeat up to 5 until more == "yes" {
      ask clerk -> more: Text { show: "more?" }
      yield more
    }
  } and {
    ask clerk -> go_on: Text { show: "stop it?" }
    stop done
    ask clerk -> and_now: Text { show: "stop all?" }
    stop rounds
  }
  return "c {rounds == none}"
}
test "a step of a loop, then a loop" {
  run c() as owner
  answer go_on with provide "yes" as clerk
  answer and_now with provide "yes" as clerk
  expect result == "c true"
}
"#,
    );
}

/// Each round of a loop around the `parallel` begins with nothing stopped, and
/// a workflow played in it has its own.
#[test]
fn it_is_over_with_the_parallel_that_holds_both() {
    holds(
        r#"
workflow inner(n: Int) -> Text {
  parallel {
    ask clerk -> x: Text { show: "x{n}?" }
  } and {
    if n == 2 { stop x }
  }
  return x ?? "-"
}
main() -> Text {
  all = for n in [1, 2, 3] {
    parallel {
      run inner(n: n) -> i
      ask clerk -> x: Text { show: "own{n}?" }
    } and {
      if n == 3 { stop x }
    }
    yield "{i}{x ?? "-"}"
  }
  return all.join(" ")
}
test "round by round" {
  run main() as owner
  answer x with provide "a" as clerk
  answer x with provide "b" as clerk
  answer x with provide "c" as clerk
  answer x with provide "d" as clerk
  expect result == "ab -c d-"
}
"#,
    );
}

/// One in a way of a `race`, one in each arm of an `if`, and one that a
/// nested block around the `stop` has a branch of the name of: that is meant.
#[test]
fn in_a_race_in_an_arm_and_the_nearest_of_a_name() {
    holds(
        r#"
workflow a(big: Bool) -> Text {
  parallel {
    got = race {
      ask clerk -> x: Text { show: "x?" }
      yield "way 1: {x ?? "stopped"}"
    } or {
      wait 3d
      yield "way 2"
    }
  } and {
    if big { ask owner -> sum: Text { show: "big sum" }  say "big: {sum ?? "-"}" }
    else { ask buyer -> little: Text { show: "sum" }  say "small: {little ?? "-"}" }
  } and {
    wait 1h
    stop x, sum, little
  }
  return got
}
test "big" {
  run a(big: true) as owner
  later 1h
  expect result == "way 1: stopped"
  expect said "big: -"
}
test "small" {
  run a(big: false) as owner
  later 1h
  expect result == "way 1: stopped"
  expect said "small: -"
}
workflow b() -> Text {
  parallel {
    ask clerk -> news: Text { show: "far" }
  } and {
    parallel news { ask clerk -> near: Text { show: "near" } } and { stop news }
  }
  return "{news} {near ?? "-"}"
}
test "the nearest" {
  run b() as owner
  answer news with provide "far" as clerk
  expect result == "far -"
}
"#,
    );
}

/// A wait may have no end where another branch ends it, in branches with no
/// name too.
#[test]
fn a_wait_with_no_end_is_ended_by_a_stop() {
    holds(
        r#"
main() -> Text {
  parallel {
    wait for signal cancelled -> c
    say "over"
  } and {
    ask clerk -> x: Text { show: "x?" }
    stop c
  }
  return "{c?.id ?? "never cancelled"} {x}"
}
test "it is ended" {
  run main() as owner
  answer x with provide "X" as clerk
  expect result == "never cancelled X"
}
"#,
    );
}

#[test]
fn what_it_cannot_mean_is_said_when_it_is_written() {
    let wf = |body: &str| format!("main() -> Text {{\n{body}\n  return \"a\"\n}}\n");
    let ask = |x: &str| format!("ask clerk -> {x}: Text {{ show: \"?\" }}");
    let (x, y) = (ask("x"), ask("y"));
    for (body, why) in [
        (
            format!("parallel {{ {x}  let l = x.len }} and {{ stop x }}"),
            "`.len` is read of a Text?, which may be none",
        ),
        (
            format!("parallel {{ {x} }} and {{ {y}  stop y }}"),
            "`stop y`: it does not go on beside this step",
        ),
        (
            format!("{x}\n  parallel {{ {y} }} and {{ stop x }}"),
            "`stop x`: it does not go on beside this step: what comes before it in the same line of work has ended",
        ),
        (
            format!("parallel {{ {x} }} and {{ stop ex }}"),
            "nothing that goes on beside this step has that name",
        ),
        (
            "parallel { task go -> text: Text { by: writer  goal: \"x\"  ensure text.len > 2 } } and { stop text }".into(),
            "a task is stopped by its own name: `stop go`",
        ),
        (
            "parallel { wait for signal cancelled -> c } and { wait for signal cancelled -> d  stop c }".into(),
            "a wait for a signal has an end",
        ),
        (
            "parallel { wait for signal cancelled -> c  wait 1h }".into(),
            "a wait for a signal has an end",
        ),
        (
            format!("for i in [1] {{ parallel {{ got = hold desk {{ {x}  if x == \"b\" {{ break }}  yield x }} }} and {{ stop got }} }}"),
            "`break` inside a step that a `stop` elsewhere may end",
        ),
    ] {
        refused(&wf(&body), why);
    }
}

/// What stood beside the step it goes back to is kept, but not where that step
/// had ended something there: what followed was done because of it.
#[test]
fn a_run_goes_back_to_before_the_stop() {
    holds(
        r#"
workflow care(id: Text) -> Text {
  parallel {
    ask doctor -> exam: Text { show: "exam?" }
    ask doctor -> last: Text { show: "last?" }
  } and {
    ask owner -> word: Text { show: "go on?" }
    stop exam
  }
  return "{exam ?? "none"}, {last}"
}
test "ahead of it" {
  run care(id: "o") as owner
  answer word with provide "no" as owner
  answer last with provide "L" as doctor
  expect result == "none, L"
  fork before word
  expect waiting
  answer exam with provide "E" as doctor
  answer last with provide "M" as doctor
  answer word with provide "yes" as owner
  expect result == "E, M"
}
"#,
    );
}

/// `parallel booking { ... }` alone: a stretch of steps with a name, for a
/// `stop` elsewhere to end; a wait with no name among them.
/// An `if` that has a name is a block as any other: `stop e` ends what it is at.
#[test]
fn an_if_is_stopped_by_its_name() {
    holds(
        r##"
use roles { owner, clerk }
tools t {
  url: "https://t.example"
  tool book(id: Text) -> Text acts "Books."
  tool free(id: Text) -> Text acts "Frees."
}
workflow booked(id: Text) -> Text {
  on cancel { notify owner "cancelled {id}" }
  call book(id: id) -> r: Text
  undo { call free(id: id) }
  wait 5d
  return r
}
enum Kind { Letter  Parcel }
workflow ifs(b: Bool) -> Text {
  parallel one {
    e = if b { run booked(id: "a") -> i  yield i } else { ask clerk -> h: Text { label: "h" show: "x" }  yield h }
    say "after {e ?? "none"}"
  } and { wait 1h  stop e }
  return e ?? "none"
}
workflow arms(k: Kind) -> Text {
  parallel one {
    match k {
      Letter => { m = if true { run booked(id: "l") -> i  yield i } else { yield "-" }  say "after {m ?? "none"}" }
      Parcel => { wait 5m  say "after parcel" }
    }
  } and { wait 1h  stop m }
  return "end"
}
workflow chain(n: Int) -> Text {
  parallel one {
    c = if n == 1 { yield "one" } else if n == 2 { run booked(id: "two") -> i  yield i } else { wait 2d  yield "more" }
    say "after {c ?? "none"}"
  } and { wait 1h  stop c }
  return c ?? "none"
}
test "if" { run ifs(b: true) as owner tool book returns "B" tool free returns "F" later 2h expect result == "none" expect said "after none" expect called free(id: "a") 1 times expect notified owner "cancelled a" 1 time }
test "else" { run ifs(b: false) as owner later 2h expect result == "none" expect said "after none" }
test "arm" { run arms(k: Letter) as owner tool book returns "B" tool free returns "F" later 2h expect result == "end" expect said "after none" expect called free(id: "l") 1 times }
test "arm that ended" { run arms(k: Parcel) as owner later 2h expect result == "end" expect said "after parcel" }
test "one" { run chain(n: 1) as owner later 2h expect result == "one" }
test "two" { run chain(n: 2) as owner tool book returns "B" tool free returns "F" later 2h expect result == "none" expect called free(id: "two") 1 times }
test "more" { run chain(n: 3) as owner later 2h expect result == "none" }
"##,
    );
}

#[test]
fn a_stretch_of_steps_has_a_name() {
    holds(
        r##"
tools t {
  url: "http://127.0.0.1:1"
  tool book(id: Text) -> Text once "Books."
  tool free(id: Text) -> Text once "Frees."
}
main(x: Text = "a") -> Text {
  parallel {
    say "one"
    parallel pause { wait 3d }
    say "two"
    parallel booking {
      call book(id: x) -> b: Text
      undo { call free(id: x) }
      wait 2d
      ask owner -> sure: Text { label: "sure?" show: x }
    }
    say "three {sure ?? "-"}"
  } and {
    ask clerk -> go: Text { label: "stop?" show: x }
    if go == "pause" { stop pause }
    if go == "booking" { stop booking }
    if go == "both" { stop pause, booking }
  }
  return sure ?? "none"
}
test "nothing is stopped" { run main() as owner  tool book returns "B"  answer go with provide "no" as clerk  later 3d  later 2d  answer sure with provide "yes" as owner  expect result == "yes"  expect !called free }
test "the wait is cut short" { run main() as owner  tool book returns "B"  answer go with provide "pause" as clerk  expect said "two"  later 2d  answer sure with provide "yes" as owner  expect result == "yes" }
test "the booking is given up" { run main() as owner  tool book returns "B"  tool free returns "F"  later 3d  later 1h  answer go with provide "booking" as clerk  expect said "three -"  expect result == "none"  expect called free 1 times }
test "neither is begun" { run main() as owner  answer go with provide "both" as clerk  expect said "two"  expect said "three -"  expect result == "none"  expect !called book }
test "one that was not begun is left out" { run main() as owner  answer go with provide "booking" as clerk  later 3d  expect said "two"  expect result == "none"  expect !called book }
"##,
    );
    refused(
        "main() -> Text { parallel pause { wait 3d } return \"x\" }",
        "only for a `stop pause` in another line of work to end them, and there is none",
    );
    refused(
        "main() -> Text { parallel pause if 1 == 1 { wait 3d } return \"x\" }",
        "this `parallel` has one branch",
    );
}

/// One way of a `race` ends a step in another way, which goes on without it:
/// who comes in first is still open.
#[test]
fn a_step_in_another_way_of_the_race_is_stopped() {
    holds(
        r#"
workflow care(id: Text) -> Text {
  got = race {
    ask doctor -> exam: Text { show: "The exam" }
    parallel {
      ask clerk -> looked: Text { show: "Looked at" }
    } and {
      call pay(id: id) -> paid: Text
    }
    yield "way 1: {exam ?? "no exam"}, {looked ?? "not looked"}, {paid}"
  } or {
    wait for signal cancelled where c.id == id timeout 3d -> c
    if c != none { stop exam, looked }
    wait 2d
    yield "way 2"
  }
  return got
}
test "it goes on without them" {
  tool pay returns "ok"
  run care(id: "c1") as owner
  signal cancelled({ id: "c1" })
  expect result == "way 1: no exam, not looked, ok"
  expect event stop.said 1 times
  expect event branch.stopped 2 times
}
test "nobody stops them, and the time is over" {
  run care(id: "c1") as owner
  later 6d
  expect result == "way 2"
}
test "what had ended stands" {
  tool pay returns "ok"
  answer exam with provide "fine" as doctor
  run care(id: "c1") as owner
  signal cancelled({ id: "c1" })
  expect result == "way 1: fine, not looked, ok"
}
workflow undone(id: Text) -> Text {
  got = race isolated as _lost {
    ask doctor -> exam: Text { show: "The exam" }
    call pay(id: "after") -> last: Text
    yield "way 1 {last}"
  } or {
    call pay(id: "before") -> first: Text
    undo { call back(id: "before") }
    stop exam
    fail "it is over"
  }
  return got
}
test "the way that stopped it fails, and it stays stopped" {
  tool pay returns "ok"
  tool back returns "ok"
  run undone(id: "c1") as owner
  expect result == "way 1 ok"
  expect called back 1 times
}
"#,
    );
}

/// An item of a loop ends a step in all the others: those that wait, those
/// that begin later; its own has ended, and the items go on.
#[test]
fn a_step_in_the_other_items_of_a_loop_is_stopped() {
    holds(
        r#"
workflow buy(from: List<Text>, wide: Int) -> Text {
  all = for who in from parallel wide {
    ask buyer -> bid: Int { show: "What does {who} ask?" }
    if low(bid ?? 0) { stop bid }
    yield "{who} {bid ?? 0}"
  }
  return all.join(", ")
}
fn low(n: Int) -> Bool = n > 0 && n < 100
test "nobody is low" {
  answer bid with provide 300 as buyer
  answer bid with provide 200 as buyer
  answer bid with provide 400 as buyer
  run buy(from: ["a", "b", "c"], wide: 3) as owner
  expect result == "a 300, b 200, c 400"
}
test "the second is" {
  answer bid with provide 300 as buyer
  answer bid with provide 20 as buyer
  run buy(from: ["a", "b", "c", "d"], wide: 4) as owner
  expect result == "a 300, b 20, c 0, d 0"
  expect event stop.said 1 times
  expect event branch.stopped 2 times
}
test "one at a time: those after it never begin it" {
  answer bid with provide 20 as buyer
  run buy(from: ["a", "b", "c"], wide: 1) as owner
  expect result == "a 20, b 0, c 0"
}
"#,
    );
}

/// Two items stop the same step of each other: neither has it any more.
/// And with `first`, `isolated` and a loop within the loop.
#[test]
fn items_that_stop_each_other() {
    holds(
        r#"
workflow both() -> Text {
  all = for n in [1, 2, 3] parallel 3 {
    rounds = for r in [1, 2] {
      ask clerk -> x: Text { show: "x{n}{r}" }
      stop x
      yield x ?? "-"
    }
    yield rounds.join("")
  }
  return all.join(" ")
}
test "each is stopped by another" {
  run both() as owner
  answer x with provide "a" as clerk
  expect result == "a- -- --"
}
workflow one(n: Int) -> Text {
  all = for i in [0, 1, 2] parallel 3 first n isolated as lost {
    if i == 0 { fail "never" }
    if i == 1 { stop ok  yield "one" }
    for r in [1, 2] { ask clerk -> ok: Text { show: "{i} {r}" }  say "{i}{r} {ok ?? "-"}" }
    if i != 1 { yield "two" }
  }
  return "{all.join(" ")} {lost.len}"
}
test "rounds of a loop in the item" {
  answer ok with provide "a" as clerk
  answer ok with provide "b" as clerk
  run one(n: 2) as owner
  expect result == "one two 1"
  expect said "21 -"
  expect said "22 -"
}
"#,
    );
}

#[test]
fn a_loop_that_trips_has_no_stop_between_its_items() {
    refused(
        r#"main() -> Text {
  for n in [1, 2] parallel 2 isolated as lost trip 2 { ask clerk -> x: Text { show: "?" }  stop x }
  return "a"
}"#,
        "a loop with `trip` counts the items that fail",
    );
}

/// A loop that a `stop` names, and what its `once` begins, are one statement:
/// what is counted comes in as in any other loop, and both end together.
#[test]
fn a_loop_with_a_once_is_named_by_a_stop() {
    holds(
        r#"
workflow round(cut: Bool) -> Text {
  parallel {
    r = for n in [1, 2, 3] parallel 3 { ask clerk -> y: Int { show: "{n}" }  yield y * n } once 2 as early {
      say "early {early.sum} of {early.len}"
      ask owner -> z: Text { show: "What now?" }
      say "after {z}"
    }
    say "loop {r ?? []}"
  } and { ask buyer -> o: Bool { show: "Stop?" }  if o { stop r } }
  return "over"
}
test "nobody stops it" {
  answer y when n == 1 with provide 10 as clerk
  answer y when n == 3 with provide 10 as clerk  later 1h
  answer y when n == 2 with provide 10 as clerk  later 2h
  answer z with provide "go" as owner  later 3h
  answer o with provide false as buyer
  run round(cut: false) as owner
  expect result == "over"
  expect said "early 40 of 2"
  expect said "after go"
  expect said "loop [10,20,30]"
}
test "stopped, the loop and what it had begun" {
  answer y when n == 1 with provide 10 as clerk
  answer y when n == 3 with provide 10 as clerk  later 1h
  answer o with provide true as buyer  later 2h
  run round(cut: true) as owner
  expect result == "over"
  expect said "early 40 of 2"
  expect said "loop []"
}
workflow until_some(first: List<Order>) -> Text {
  parallel {
    r = for o in first and each signal cancelled until once parallel 5 { ask clerk -> y: Text { show: "{o.id}" }  yield y } once 2 as early {
      say "enough: {early.join("")}"
    }
    say "loop {r?.join("") ?? "-"}"
  } and { ask buyer -> x: Bool { show: "Stop?" }  if x { stop r } }
  return "over"
}
test "none is taken once enough are in" {
  answer y when o.id == "a" with provide "A" as clerk
  answer y when o.id == "b" with provide "B" as clerk  later 1h
  signal cancelled({ id: "c" }) later 5h
  answer x with provide false as buyer  later 1h
  run until_some(first: [{ id: "a" }, { id: "b" }]) as owner
  expect result == "over"
  expect said "enough: AB"
  expect said "loop AB"
}
"#,
    );
}

/// What came in from outside is from outside for the `once` too.
#[test]
fn what_a_once_is_given_keeps_its_mark() {
    let src = |stop: &str| {
        format!(
            r#"
tools web {{ url: "http://127.0.0.1:1"  tool read(n: Int) -> Text untrusted reads "Reads a page." }}
main() {{
  parallel {{
    r = for n in [1, 2] parallel 2 {{ call read(n: n) -> t: Text  yield t }} once 1 as early {{ call pay(id: early.join("")) }}
  }} and {{ ask owner -> o: Text {{ show: "?" }}  {stop} }}
}}
"#
        )
    };
    let why = |src: &str| match Program::parse(&format!("{HEAD}{src}")) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    let (plain, named) = (why(&src("say o")), why(&src("stop r")));
    assert!(
        plain.contains("its input `id` is untrusted text"),
        "{plain}"
    );
    let words = |e: &str| e.lines().next().unwrap_or("").to_string();
    assert_eq!(words(&plain), words(&named));
}

/// What a loop took from a queue before its first item goes back with it.
#[test]
fn a_loop_over_a_queue_gives_back_what_it_had_taken() {
    holds(
        r#"
type Job { id: Text }
queue jobs: Job by id
workflow each(how: Text) -> Text {
  for i in ["1", "2", "3"] { add jobs Job { id: i } }
  parallel {
    q = for j in jobs.ready limit 3 { ask clerk -> y: Text { show: "{j.id}" }  close jobs j done  yield j.id }
    say "loop {q ?? []}"
  } and { ask owner -> o: Text { show: "Stop?" }  if how == "stop" { stop q } }
  let f = jobs.figures()
  rest = for j in jobs.ready limit 5 { close jobs j done  yield j.id }
  return "{f.ready} ready, {f.taken} taken: {rest.join(",")}"
}
test "stopped in the second" {
  answer y when j.id == "1" with provide "a" as clerk
  answer o with provide "now" as owner
  run each(how: "stop") as owner
  expect result == "2 ready, 0 taken: 2,3"
  expect said "loop []"
}
"#,
    );
}
