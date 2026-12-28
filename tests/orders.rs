//! `leash test --orders`: every test played with what is side by side in other
//! orders, one switch from one to another at each line. What the test expects
//! holds in all of them, or it is said where it does not.

use leash::orders::Ordered;
use leash::Program;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Each test of the program, played in other orders. None is lost: what one
/// waits for of another is known to the trial.
fn ordered(src: &str) -> Vec<Ordered> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let mut out = vec![];
    p.ordered(&|_| true, &mut |o| {
        let o = o.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        assert_eq!(o.lost, 0, "{}: {o:?}", o.name);
        out.push(o);
    });
    out
}

/// They hold whatever the order; in how many each was played.
fn holds(src: &str) -> Vec<usize> {
    let held = ordered(src).into_iter().map(|o| {
        assert!(o.broken.is_empty(), "{}: {:?}", o.name, o.broken);
        o.played
    });
    held.collect()
}

const ROOMS: &str = r#"
use roles { owner }
notes hotel { rooms: Int = 2 }
lock desk guards hotel
workflow book(who: Text) -> Text {
  hold desk {
    if hotel.rooms == 0 { return "no room for {who}" }
    note hotel.rooms -= 1
  }
  return "{who} has a room"
}
main() -> List<Text> {
  all = for who in ["ana", "bo", "cy"] parallel 3 { run book(who) -> r  yield r }
  return all
}
test "two rooms, three guests" {
  run main() as owner
  expect hotel.rooms == 0
  expect result.filter(r => r.contains("has a room")).len == 2
}
"#;

const LAST: &str = r#"
test "cy is the one without" {
  run main() as owner
  expect result.at(3) == "no room for cy"
}
"#;

/// What a lock keeps holds in every order. Who comes last does not, and the
/// switch that shows it is named.
#[test]
fn what_a_lock_keeps_holds_and_who_is_first_does_not() {
    let all = ordered(&format!("{ROOMS}{LAST}"));
    assert!(all[0].broken.is_empty(), "{:?}", all[0].broken);
    assert_eq!(all[0].played, 1 + all[0].tried + 20);
    assert!(all[0].tried == all[0].single && all[0].tried > 20);
    let broken = &all[1].broken;
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert!(broken[0].more > 0, "{broken:?}");
    let [(after, came)] = &broken[0].switches[..] else {
        panic!("{broken:?}");
    };
    assert_eq!(after, "loop.expanded in main");
    assert_eq!(came, "notes.read in main/book[2]");
    assert!(
        broken[0].failures[0].contains("cy has a room"),
        "{broken:?}"
    );
}

/// What no switch alone does: the last goes first, and the first goes last.
/// It is found all the same, and said with the three that it takes.
#[test]
fn what_takes_several_switches_is_found_and_said_with_no_more() {
    let src = r#"
use roles { owner }
notes line { of: List<Text> = [] }
lock door guards line
workflow comes(who: Text) -> Text {
  hold door { note line.of += who }
  return who
}
main() {
  for who in ["a", "b", "c", "d"] parallel 4 { run comes(who) -> _w }
}
test "in any order but the reverse" {
  run main() as owner
  expect line.of != ["d", "c", "b", "a"]
}
"#;
    let all = ordered(src);
    let broken = &all[0].broken;
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert_eq!(broken[0].switches.len(), 3, "{broken:?}");
}

/// A test with nothing side by side has one order.
#[test]
fn nothing_side_by_side() {
    let src = r#"
use roles { owner }
main() -> Int {
  let all = for n in [1, 2, 3] { yield n * 2 }
  return all.sum
}
test "one after the other" {
  run main() as owner
  expect result == 12
}
"#;
    assert_eq!(holds(src), [0]);
}

/// What a `race` decides is decided by who comes first: it is played as it is
/// written, and that is said.
#[test]
fn what_is_left_as_written_is_told_apart() {
    let src = r#"
use roles { owner }
main() -> Int {
  let x = race { wait 2h  yield 2 } or { wait 1h  yield 1 }
  let y = try within 1h { yield 1 } on fail { skip }
  return x + (y ?? 0)
}
workflow timed() -> Int {
  let y = try within 1h { yield 1 } on fail { skip }
  return y ?? 0
}
test "a race" { run main() as owner  later 1h  expect result == 2 }
test "a time limit" { run timed() as owner  expect result == 1 }
"#;
    let kept: Vec<(usize, bool)> = ordered(src).iter().map(|o| (o.played, o.kept)).collect();
    assert_eq!(kept, [(0, true), (0, false)]);
}

/// A tool's call counted under a limit is counted before another comes in
/// between: it is one gesture, and the limit is never passed.
#[test]
fn a_limit_is_kept_in_every_order() {
    let src = r#"
use roles { owner }
api shop {
  url: "https://shop.example"
  tool refund(id: Text, cents: Int) -> Text once post "/refund" "Pays back."
}
policy { limit total shop.refund.cents to 1000 }
main() -> Text {
  got = for id in ["a", "b", "c", "d"] parallel 4 isolated as lost {
    call refund(id: id, cents: 400) -> r: Text
    yield r
  }
  return "{got.len} paid, {lost.len} not"
}
test "ten at the most" {
  run main() as owner
  tool refund returns "ok"
  expect result == "2 paid, 2 not"
  expect called refund 2 times
}
"#;
    assert!(holds(src)[0] > 30);
}

/// Side by side within side by side, and one that goes down in itself on a
/// stack of its own: each keeps its place among the others.
#[test]
fn one_within_another() {
    let src = r#"
use roles { owner }
notes tally { n: Int = 0, of: List<Text> = [] }
lock counting guards tally
workflow count(name: Text) -> Text {
  hold counting { note tally.n += 1  note tally.of += name }
  return name
}
workflow cut(name: Text, parts: Int) -> Text {
  depth: 4
  if parts == 1 {
    run count(name) -> only
    return only
  }
  parallel {
    run cut("{name}l", parts / 2) -> l
    run cut("{name}r", parts / 2) -> r
  }
  return l + r
}
main() {
  parallel {
    for x in ["a", "b", "c"] parallel 2 { run count("1{x}") -> _a }
    for x in ["a", "b"] parallel 2 { run count("2{x}") -> _b }
    run cut("3", 4) -> _c
  }
}
test "all nine are counted" {
  run main() as owner
  expect tally.n == 9
  expect tally.of.unique.len == 9
}
"#;
    assert!(holds(src)[0] > 100);
}

/// What one waits for of another: a note, a signal, an answer, a lock that
/// somebody else has for a while.
#[test]
fn one_that_waits_lets_the_others_go_on() {
    let src = r#"
use roles { owner }
notes order { stage: Text = "new" }
lock desk guards order
lock van
signal ready: Text
workflow drives(to: Text) -> Text {
  hold van { say "off to {to}" }
  return to
}
workflow packed() -> Text {
  access { run: [owner] }
  parallel {
    wait until order.stage == "packed" timeout 1d
    let sent = "sent"
  } and {
    hold desk { note order.stage = "picked" }
    hold desk { note order.stage = "packed" }
  }
  return sent
}
workflow heard() -> Text {
  access { run: [owner] }
  parallel { wait for signal ready timeout 1h -> r } and { say "cooking"  emit ready("soup") }
  return r ?? "nothing"
}
workflow asked() -> Int {
  access { run: [owner] }
  parallel {
    ask owner -> a: Text { label: "One?" }
    ask owner -> b: Text { label: "Two?" }
  }
  return a.len + b.len
}
workflow two_ways() -> Text {
  access { run: [owner] }
  parallel { run drives("lyon") -> a  run drives("nice") -> b }
  return "{a}, {b}"
}
test "a note" { run packed() as owner  expect result == "sent" }
test "a signal" { run heard() as owner  expect result == "soup" }
test "two answers" {
  run asked() as owner
  answer a with provide "yes"
  answer b with provide "no"
  expect result == 5
}
test "the van is out" {
  given van held for 10m
  run two_ways() as owner
  later 10m
  expect result == "lyon, nice"
}
"#;
    let played = holds(src);
    assert!(played.iter().all(|n| *n > 5), "{played:?}");
}

/// The first that fails ends the others, and one of them may not have begun:
/// what the test has for it is not asked for then, and that is no mistake.
#[test]
fn a_line_of_the_script_that_nobody_needs_in_that_order() {
    let src = r#"
use roles { owner }
api worker {
  url: "https://worker.example"
  tool process(item: Text) -> Text once post "/process" "Processes one."
}
main() -> List<Text> {
  all = for item in ["a", "b"] parallel 2 { call process(item: item) -> out: Text  yield out }
  return all
}
test "one fails, and so the whole" {
  run main() as owner
  tool process when item == "a" returns "A"
  tool process when item == "b" fails "422 no such item"
  expect failed "no such item"
}
"#;
    assert!(holds(src)[0] > 10);
}

/// A model that is tried again, a call that is, one that fails and is put
/// aside with what it had begun put right.
#[test]
fn failures_beside_one_another() {
    let src = r#"
use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: K }
api trip {
  url: "https://trip.example"
  tool book(what: Text) -> Text once post "/book" "Books."
  tool unbook(what: Text) -> Text once post "/unbook" "Takes it back."
  tool pay(what: Text) -> Text once post "/pay" "Pays."
}
workflow booked(what: Text) -> Text {
  agent: a
  call book(what: what) -> r: Text { on fail { retry 2 backoff 1s } }
  undo { call unbook(what: what) }
  task words -> w: Text {
    goal: "A word on {what}"
    ensure w != "bad"
  }
  call pay(what: what) -> p: Text
  return w
}
main() -> Text {
  got = for w in ["hotel", "flight", "car"] parallel 3 isolated as lost {
    run booked(w) -> h
    yield h
  }
  return "{got.join(" ")}, {lost.len} lost"
}
test "one of three" {
  run main() as owner
  tool book when what == "car" fails "503 busy" then returns "ok"
  tool book returns "ok"
  tool unbook returns "ok"
  tool pay when what == "flight" returns "ok"
  tool pay fails "402 no money"
  task words when what == "flight" returns "bad" then returns "fine"
  task words returns "good"
  expect result == "fine, 2 lost"
  expect called unbook 2 times
  expect !called unbook(what: "flight")
}
"#;
    assert!(holds(src)[0] > 60);
}

fn at(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-orders-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.code(),
        String::from_utf8_lossy(&said).to_string(),
    )
}

/// What the command says, and what it exits with.
#[test]
fn the_command_says_where_it_breaks() {
    let d = at("rooms", &format!("{ROOMS}{LAST}"));
    let (code, said) = leash(&d, &["test"]);
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = leash(&d, &["test", "--orders"]);
    assert_eq!(code, Some(1), "{said}");
    for part in [
        "ok    two rooms, three guests  (",
        "FAIL  cy is the one without  (",
        "        after `loop.expanded in main` came `notes.read in main/book[2]` (and ",
        "main.leash:24: expected result.at(3) ==",
        "2 test(s), 1 failed",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
    let (code, said) = leash(&d, &["test", "--orders", "--filter", "two rooms"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("cy is"), "{said}");
}

/// One that does not hold as written is told apart; what counts something
/// else of the tests is refused beside it.
#[test]
fn what_it_is_not_for() {
    let d = at("fails", &ROOMS.replace("== 0\n", "== 1\n"));
    let (code, said) = leash(&d, &["test", "--orders"]);
    assert_eq!(code, Some(1), "{said}");
    let line = "FAIL  two rooms, three guests  (in the order written)";
    assert!(said.contains(line), "{said}");
    for other in [
        &["--coverage"][..],
        &["--holes", "off"],
        &["--snapshots", "accept"],
        &["--crash"],
    ] {
        let (code, said) = leash(&d, &[&["test", "--orders"], other].concat());
        assert_ne!(code, Some(0), "{other:?}: {said}");
        assert!(
            said.contains("run it by itself") || said.contains("run one, then the other"),
            "{other:?}: {said}"
        );
    }
}

/// Every member of a workspace, each under its name.
#[test]
fn a_workspace_is_played_member_by_member() {
    let d = at("house", "");
    std::fs::remove_file(d.join("main.leash")).unwrap();
    for m in ["north", "south"] {
        std::fs::create_dir_all(d.join(m)).unwrap();
        std::fs::write(d.join(m).join("main.leash"), ROOMS).unwrap();
    }
    std::fs::write(
        d.join("workspace.leash"),
        "workspace house {\n  goal: \"two hotels\"\n  members: [\"north\", \"south\"]\n}\n",
    )
    .unwrap();
    let (code, said) = leash(&d, &["test", "--orders"]);
    assert_eq!(code, Some(0), "{said}");
    for part in [
        "north:",
        "south:",
        " orders)",
        "2 test(s) in 2 member(s), 0 failed",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
}

/// Branches with a name, those that begin after others, and those under an
/// `if`: a parallel is one however it is written.
#[test]
fn branches_that_have_names() {
    let src = r#"
use roles { owner }
notes hotel { rooms: Int = 1, log: List<Text> = [] }
lock desk guards hotel
signal ready: Text
workflow book(who: Text) -> Text {
  free = hold desk { yield hotel.rooms }
  if free == 0 { return "none" }
  hold desk { note hotel.rooms -= 1 }
  return "a room"
}
main() -> List<Text> {
  parallel ana { run book("ana") -> a } and bo { run book("bo") -> b }
  return [a, b]
}
workflow later_on(tidy: Bool) -> Text {
  access { run: [owner] }
  parallel one { hold desk { note hotel.log += "one" } }
  and two { wait for signal ready timeout 1h -> r }
  and three after one { hold desk { note hotel.log += "three" }  emit ready("soup") }
  and four after one, two if tidy { hold desk { note hotel.log += "four" }  let done = "tidy" }
  and five after four { hold desk { note hotel.log += "five" } }
  return done ?? "as it was"
}
workflow within() -> Int {
  access { run: [owner] }
  parallel x {
    parallel p { hold desk { note hotel.rooms += 1 } } and q { hold desk { note hotel.rooms += 1 } }
  } and y after x { hold desk { note hotel.rooms += 1 } }
  and z { hold desk { note hotel.rooms += 1 } }
  left = hold desk { yield hotel.rooms }
  return left
}
workflow stays() -> Text {
  access { run: [owner] }
  parallel x { ask owner -> a: Text { label: "One?" } } and y { say "y" }
  and z after x { say "z" }
  return a
}
"#;
    let tests = [
        (
            r#"test "one room" { run main() as owner  expect hotel.rooms == 0 }"#,
            false,
        ),
        (
            r#"test "in turn" {
  run later_on(tidy: true) as owner
  expect result == "tidy"
  expect hotel.log.len == 4
  expect hotel.log.first == "one"
  expect hotel.log.last == "five"
}
test "one left out" {
  run later_on(tidy: false) as owner
  expect result == "as it was"
  expect hotel.log.len == 3
}
test "one within another" { run within() as owner  expect result == 5 }
test "it waits, and so does the one after it" { run stays() as owner  expect waiting }
test "and goes on" { run stays() as owner  answer a with provide "yes"  expect result == "yes" }"#,
            true,
        ),
        (
            r#"test "who is first is not said" {
  run later_on(tidy: true) as owner
  expect hotel.log == ["one", "three", "four", "five"]
}
test "who is" { run within() as owner  expect result == 5 }"#,
            true,
        ),
    ];
    for (tests, hold) in tests {
        for o in ordered(&format!("{src}{tests}")) {
            assert!(o.played > 3, "{}: {}", o.name, o.played);
            assert_eq!(o.broken.is_empty(), hold, "{}: {:?}", o.name, o.broken);
        }
    }
    // The first that fails ends the others.
    let fails = r#"
use roles { owner }
notes n { a: Int = 0 }
workflow w(good: Bool) -> Int {
  access { run: [owner] }
  parallel x { say "1"  say "2"  if !good { fail "no good" } } and y { say "3"  say "4"  note n.a = 1 } and z after y { say "5" }
  return n.a
}
test "it fails" { run w(good: false) as owner  expect failed "no good" }
"#;
    assert!(holds(fails)[0] > 5);
}
