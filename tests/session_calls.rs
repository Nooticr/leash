//! `calls` in a `session`: a turn holds beside what was said what its agent's
//! tools answered, and the next turn is told (SPEC §8).

use leash::Program;

const DESK: &str = r#"
use roles { owner }
agent voice { provider: anthropic  model: "claude-haiku-5-5"  key: K }
api house {
  url: "https://house.example"
  tool look(q: Text) -> Text untrusted reads get "/look" "Looks for a thing."
  tool move(what: Text, to: Text) -> Text once by what post "/move" "Moves a thing."
}
session chat by user {
  window 3 turns
  calls
}
workflow talk(user: Text, text: Text) -> Text {
  agent: voice
  on fail { retry 1  notify owner "x"  abort }
  task reply -> answer: Text {
    reads:     [chat(user)]
    remembers: chat(user) { user: text, assistant: answer }
    history:   chat
    goal:      "{text}"
    tools:     [look]
    ensure answer.words >= 1
  }
  return answer
}
"#;

fn parsed(more: &str) -> Result<Program, String> {
    Program::parse(&format!("{DESK}\n{more}\n")).map_err(|e| e.join("\n"))
}

/// What its tests say went wrong, or nothing.
fn played(tests: &str) -> String {
    let p = parsed(tests).unwrap_or_else(|e| panic!("{e}"));
    let all = p.test();
    assert!(!all.is_empty());
    let wrong = all.iter().flat_map(|t| t.failures.clone());
    wrong.collect::<Vec<_>>().join("\n")
}

const FIRST: &str = r#"
  run talk(user: "ana", text: "Where is the lamp?") as owner
  tool look returns "attic, box 7"
  task reply calls look(q: "lamp") then returns "In the attic."
"#;

#[test]
fn the_next_turn_is_told_what_was_looked_up() {
    let e = played(&format!(
        r#"test "two turns" {{ {FIRST}
  run talk(user: "ana", text: "Which box?") as owner
  task reply returns "Box 7."
  expect told reply "What you called then"
  expect told reply "- house.look with"
  expect told reply "attic, box 7"
  expect chat.first.len == 2
  expect chat.first.last.calls == none
}}"#
    ));
    assert_eq!(e, "");
    // Where the session does not say so, it holds what was said alone.
    let plain = DESK.replace("  calls\n}", "}");
    let src = format!(
        "{plain}\ntest \"t\" {{ {FIRST}\n  run talk(user: \"ana\", text: \"Which box?\") as owner\n  task reply returns \"Box 7.\"\n  expect told reply \"box 7\"\n}}"
    );
    let all = Program::parse(&src).unwrap().test();
    assert!(!all[0].failures.is_empty(), "it was told");
}

#[test]
fn a_turn_kept_before_or_given_by_a_test_has_none() {
    let e = played(
        r#"test "given" {
  given chat("ana") = [ChatTurn { user: "Hi", assistant: "Hello" }, ChatTurn { user: "The lamp?", assistant: "Attic.", calls: "- look: attic" }]
  run talk(user: "ana", text: "Which box?") as owner
  task reply returns "Box 7."
  expect told reply "- look: attic"
  expect chat.first.len == 3
}"#,
    );
    assert_eq!(e, "");
}

#[test]
fn only_so_much_of_it_is_kept() {
    let long = "a word ".repeat(300);
    let calls = (0..12)
        .map(|n| format!("calls look(q: \"thing {n}\")"))
        .collect::<Vec<_>>()
        .join(" then ");
    let e = played(&format!(
        r#"test "long" {{
  run talk(user: "ana", text: "All of them?") as owner
  tool look returns "{long}"
  task reply {calls} then returns "All."
  expect (chat.first.last.calls ?? "").len > 4000
  expect (chat.first.last.calls ?? "").len <= 8100
  expect (chat.first.last.calls ?? "").contains("before these are left out")
  expect (chat.first.last.calls ?? "").contains("thing 11")
  expect !(chat.first.last.calls ?? "").contains("thing 0")
}}"#
    ));
    assert_eq!(e, "");
}

#[test]
fn a_step_says_it_itself_or_leaves_it_out() {
    let by_hand = |said: &str| {
        format!(
            r#"workflow by_hand(text: Text) -> Text {{
  agent: voice
  on fail {{ retry 1  notify owner "x"  abort }}
  task reply -> answer: Text {{ goal: "{{text}}"  tools: [look]  ensure answer.words >= 1 }}
  remember chat("ana") {{ user: text  assistant: answer {said} }}
  return answer
}}
test "t" {{ run by_hand(text: "The lamp?") as owner
  tool look returns "attic"
  task reply calls look(q: "lamp") then returns "In the attic."
  expect (chat.first.last.calls ?? "none").contains("{}") }}"#,
            if said.is_empty() { "none" } else { "attic" }
        )
    };
    assert_eq!(played(&by_hand("calls: work(reply).log")), "");
    assert_eq!(played(&by_hand("")), "");
}

#[test]
fn what_is_refused() {
    // A task's is the engine's to write.
    let src = DESK.replace("assistant: answer }", "assistant: answer, calls: text }");
    let e = Program::parse(&src).err().unwrap().join("\n");
    assert!(
        e.contains("a turn of a session is `{ user: ..., assistant: ... }`"),
        "{e}"
    );
    let e = parsed("lessons kept { window 5  calls }").err().unwrap();
    assert!(e.contains("`calls` is for a session"), "{e}");
    // What a service said is no ground for an act.
    let e = parsed(
        r#"workflow act(user: Text) -> Text {
  recall chat(user) -> turns
  call move(what: turns.last?.calls ?? "", to: "attic") -> r: Text
  return r
}"#,
    )
    .err()
    .unwrap();
    assert!(e.contains("untrusted"), "{e}");
}

/// What the program gives a tool by itself is no news for the agent, in what
/// it is told of its earlier calls either.
#[test]
fn an_input_that_the_program_gives_is_not_in_the_conversation() {
    let src = r#"
use roles { owner }

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

api shop {
  url: "https://shop.example"
  tool price(of: Text, customer: Text) -> Text reads get "/prices" "The price of a thing."
}

session chat by person { window 10 turns  calls }

workflow talk(person: Text, text: Text) -> Text {
  agent: clerk
  task reply -> answer: Text {
    reads:     [chat(person)]
    remembers: chat(person) { user: text, assistant: answer }
    history:   chat
    goal:      "{text}"
    tools:     [price(customer: "SECRET-CUSTOMER-7")]
    ensure answer.words <= 80
  }
  return answer
}

workflow words(text: Text) -> Text {
  agent: clerk
  task reply -> answer: Text {
    goal:  "{text}"
    tools: [price(customer: "SECRET-CUSTOMER-7")]
    ensure answer.words <= 80
  }
  let first = work(reply).calls.first
  return "{work(reply).called ?? ""} // {first?.input}"
}

test "the program reads all of it, and what is made to be sent again has none" {
  run words(text: "What is the lamp?") as owner
  tool price returns "40 EUR"
  task reply calls price(of: "lamp") then returns "The lamp is 40 euros."
  expect !result.split(" // ").first.contains("SECRET")
  expect result.split(" // ").last.contains("SECRET-CUSTOMER-7")
}

test "the agent is never told the input the program gives itself" {
  run talk(person: "ana", text: "What is the lamp?") as owner
  tool price returns "40 EUR"
  task reply calls price(of: "lamp") then returns "The lamp is 40 euros."

  run talk(person: "ana", text: "Which was it?") as owner
  task reply returns "The lamp, at 40 euros."
  expect !told reply "SECRET-CUSTOMER-7"
}
"#;
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}
