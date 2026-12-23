//! What a task offers only sometimes (SPEC §3 *A tool under a condition*,
//! §4 *A form left out*): `tools: [refund when verified]`, and
//! `without: [Handoff when hops >= 2]`.

use leash::Program;

const DESK: &str = r#"
use roles { owner }
enum Move { Reply(text: Text)  Handoff(to: Desk)  Close }
type Desk = "sales" | "refunds" | "front"
api shop {
  url: "https://shop.example.com"
  tool look(order: Text) -> Text  get "/orders/{order}"  "One order."
  tool policy(topic: Text) -> Text  get "/policy/{topic}"  "What the house says."
}
agent helper { provider: anthropic  model: "claude-haiku-5-5"  key: STUB_KEY }
main(verified: Bool = false, hops: Int = 0, desk: Desk = "front") -> Text {
  agent: helper
  on fail { retry 1 then notify owner "x" then abort }
  task next -> to: Desk {
    goal: "Who should take this?"
    without: ["front" when desk == "front", "refunds"]
    unchecked: ok
  }
  task act -> move: Move {
    goal:    "What next? {to}"
    tools:   [policy, look when verified || attempt > 1]
    without: [Handoff when hops >= 2, Close when !verified]
    ensure move.to_json.len < 400
  }
  return match move { Reply(r) => r  Handoff(h) => "to {h}"  Close => "closed" }
}
"#;

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

fn play(tests: &str) {
    let src = format!("{DESK}\n{tests}");
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

/// A form left out is refused when it is handed in all the same, and the
/// agent hears which are left. A tool whose condition does not hold is not
/// there to call; the condition may read which try this is.
#[test]
fn a_tool_and_a_form_are_there_under_a_condition() {
    play(
        r#"
test "left out" {
  run main(hops: 2) as owner
  task next returns "front" then returns "sales"
  task act returns Handoff(to: "sales") then returns Reply(text: "Hello.")
  expect result == "Hello."
  expect told next "`to` may not be `front` here: it is `sales`"
  expect told act "`move` may not be `Handoff` here: it is `Reply`"
  expect event output.rejected 2 times
}
test "there again" {
  run main(verified: true) as owner
  task next returns "sales"
  task act calls look(order: "7") then returns Close()
  tool look returns "a vase"
  expect result == "closed"
  expect called look 1 times
}
test "with the second try" {
  run main() as owner
  task next returns "sales"
  task act calls look(order: "7") then calls look(order: "7") then returns Reply(text: "A vase.")
  tool look returns "a vase"
  expect result == "A vase."
  expect called look 1 times
  expect told act "called `look`, which this task does not offer now (only when verified || attempt > 1)"
}
"#,
    );
}

/// Every form left out as things stand is an attempt that cannot succeed:
/// it fails before the model is asked, and says why.
#[test]
fn nothing_left_is_said() {
    let src = DESK.replace(
        "without: [Handoff when hops >= 2, Close when !verified]",
        "without: [Handoff when hops >= 2, Close when !verified, Reply when hops > 2]",
    );
    let src = format!(
        r#"{src}
test "nothing left" {{
  run main(hops: 3) as owner
  task next returns "sales"
  expect failed "leaves nothing for `move` to be"
}}"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

#[test]
fn what_cannot_hold_is_refused_by_the_compiler() {
    let two = "without: [Handoff when hops >= 2, Close when !verified]";
    for (from, to, says) in [
        (
            "\"refunds\"]\n",
            "\"refund\"]\n",
            "Desk has no such form (did you mean `refunds`?)",
        ),
        (
            two,
            "without: [Handoff, Close, Reply]",
            "`without` leaves nothing of Move",
        ),
        (
            two,
            "without: [Handoff when hops > 1, Handoff when verified]",
            "names `Handoff` twice",
        ),
        (
            two,
            "without: [Handoff when hops]",
            "`without: [Handoff when hops]`",
        ),
        (two, "without: [Handoff when hop > 1]", "hop"),
        (two, "without: []", "leaves nothing out"),
        (
            two,
            "requires: [look]",
            "`requires: [look]` rests on it every time",
        ),
        (
            "look when verified || attempt > 1",
            "look when \"yes\"",
            "`tools: [look when \"yes\"]`",
        ),
        (
            "move: Move {",
            "move: Text {",
            "what it may not be is an `ensure`",
        ),
    ] {
        assert!(DESK.contains(from), "{from}");
        let why = refused(&DESK.replace(from, to));
        assert!(why.contains(says), "{to}\n{why}\n--- {says}");
    }
    let why = refused(&format!(
        "{DESK}\ntest \"t\" {{ run main() as owner  task next returns \"front\", \"sales\" }}"
    ));
    assert!(why.contains("said with its own `returns`"), "{why}");
}
